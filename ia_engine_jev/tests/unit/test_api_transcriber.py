"""Testes do transcritor real via API (`services/api_transcriber.py`).

Nenhum teste toca rede: o cliente `AsyncOpenAI` é substituído por um fake
duck-typado via `client_factory`. Cobre o caminho feliz (Groq), o fallback
(Groq falha → OpenAI), a degradação graciosa (ambos falham → "") e a
montagem das tentativas por `build_transcriber` (incl. chave em `SecretStr`
redigida no repr).
"""

from __future__ import annotations

import asyncio
from typing import Any

import pytest
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage
from langchain_core.outputs import ChatResult
from pydantic import SecretStr

from ia_engine_jev.config.models import RuntimeConfig
from ia_engine_jev.domain.models import LlmProviderSpec
from ia_engine_jev.features.transcribe.services.api_transcriber import (
    _GROQ_BASE_URL,
    ApiTranscriber,
    TranscriberAttempt,
    _audio_filename,
    _default_client_factory,
    build_transcriber,
)
from ia_engine_jev.llm.errors import ProviderConfigException


# ------------------------------------------------------------- fake client
class _FakeResult:
    def __init__(self, text: str) -> None:
        self.text = text


class _FakeTranscriptions:
    def __init__(self, recorder: _Recorder, base_url: str | None) -> None:
        self._recorder = recorder
        self._base_url = base_url

    async def create(self, **kwargs: Any) -> _FakeResult:
        self._recorder.calls.append((self._base_url, kwargs))
        action = self._recorder.script[self._base_url]
        if isinstance(action, Exception):
            raise action
        return _FakeResult(action)


class _FakeAudio:
    def __init__(self, transcriptions: _FakeTranscriptions) -> None:
        self.transcriptions = transcriptions


class _FakeClient:
    def __init__(self, recorder: _Recorder, base_url: str | None) -> None:
        self.audio = _FakeAudio(_FakeTranscriptions(recorder, base_url))


class _Recorder:
    """Roteia comportamento por `base_url` e registra as chamadas/keys."""

    def __init__(self, script: dict[str | None, str | Exception]) -> None:
        self.script = script
        self.calls: list[tuple[str | None, dict[str, Any]]] = []
        self.keys: list[str] = []

    def factory(self, api_key: str, base_url: str | None) -> _FakeClient:
        self.keys.append(api_key)
        return _FakeClient(self, base_url)


def _attempts() -> list[TranscriberAttempt]:
    return [
        TranscriberAttempt(
            provider="groq",
            model="whisper-large-v3-turbo",
            api_key=SecretStr("gsk-test"),
            base_url=_GROQ_BASE_URL,
        ),
        TranscriberAttempt(
            provider="openai",
            model="gpt-4o-mini-transcribe",
            api_key=SecretStr("sk-test"),
            base_url=None,
        ),
    ]


# ------------------------------------------------------------------ ApiTranscriber
@pytest.mark.asyncio
async def test_sucesso_via_groq_nao_chama_fallback():
    rec = _Recorder({_GROQ_BASE_URL: "olá do groq", None: "não deveria"})
    transcriber = ApiTranscriber(_attempts(), client_factory=rec.factory)

    texto = await transcriber(b"audio", "audio/ogg", "pt")

    assert texto == "olá do groq"
    assert [base for base, _ in rec.calls] == [_GROQ_BASE_URL]  # só Groq
    assert rec.keys == ["gsk-test"]


@pytest.mark.asyncio
async def test_groq_falha_faz_fallback_para_openai():
    rec = _Recorder({_GROQ_BASE_URL: RuntimeError("groq 503"), None: "olá da openai"})
    transcriber = ApiTranscriber(_attempts(), client_factory=rec.factory)

    texto = await transcriber(b"audio", "audio/ogg", "pt")

    assert texto == "olá da openai"
    assert [base for base, _ in rec.calls] == [_GROQ_BASE_URL, None]


@pytest.mark.asyncio
async def test_todos_os_provedores_falham_propaga_a_ultima_falha():
    """Provedor que recusou não é "áudio sem fala": devolver "" escondeu por
    três dias uma chave da Groq recusada (dev, 2026-12-16 a 19)."""
    rec = _Recorder(
        {_GROQ_BASE_URL: RuntimeError("groq"), None: RuntimeError("openai")}
    )
    transcriber = ApiTranscriber(_attempts(), client_factory=rec.factory)

    with pytest.raises(RuntimeError, match="openai"):
        await transcriber(b"audio", "audio/ogg", "pt")

    assert len(rec.calls) == 2  # tentou os dois antes de falhar


@pytest.mark.asyncio
async def test_um_provedor_sem_fala_e_outro_fora_do_ar_e_audio_vazio():
    rec = _Recorder({_GROQ_BASE_URL: "   ", None: RuntimeError("openai")})
    transcriber = ApiTranscriber(_attempts(), client_factory=rec.factory)

    assert await transcriber(b"audio", "audio/ogg", "pt") == ""


@pytest.mark.asyncio
async def test_resultado_vazio_do_provedor_tenta_o_proximo():
    rec = _Recorder({_GROQ_BASE_URL: "   ", None: "openai salvou"})
    transcriber = ApiTranscriber(_attempts(), client_factory=rec.factory)

    texto = await transcriber(b"audio", "audio/ogg", "pt")

    assert texto == "openai salvou"


@pytest.mark.asyncio
async def test_sem_chave_configurada_e_erro_de_configuracao():
    rec = _Recorder({})
    transcriber = ApiTranscriber([], client_factory=rec.factory)

    with pytest.raises(ProviderConfigException):
        await transcriber(b"audio", "audio/ogg", "pt")

    assert rec.calls == []


@pytest.mark.asyncio
async def test_passa_filename_e_content_type_corretos():
    rec = _Recorder({_GROQ_BASE_URL: "ok", None: "x"})
    transcriber = ApiTranscriber(_attempts(), client_factory=rec.factory)

    await transcriber(b"audio-bytes", "audio/ogg", "pt")

    _, kwargs = rec.calls[0]
    filename, data, content_type = kwargs["file"]
    assert filename == "audio.ogg"
    assert data == b"audio-bytes"
    assert content_type == "audio/ogg"
    assert kwargs["language"] == "pt"
    assert kwargs["model"] == "whisper-large-v3-turbo"


# --------------------------------------------------------------- helpers puros
@pytest.mark.parametrize(
    ("mimetype", "esperado"),
    [
        ("audio/ogg", "audio.ogg"),
        ("audio/mpeg", "audio.mp3"),
        ("audio/mp4", "audio.m4a"),
        ("audio/wav", "audio.wav"),
        ("audio/desconhecido", "audio.ogg"),
        ("", "audio.ogg"),
    ],
)
def test_audio_filename(mimetype: str, esperado: str):
    assert _audio_filename(mimetype) == esperado


# ----------------------------------------------------------- build_transcriber
def test_build_transcriber_groq_primary_unico_attempt():
    spec = LlmProviderSpec(provider="groq", model="", api_key="gsk-x")
    transcriber = build_transcriber(spec)
    attempts = transcriber._attempts  # type: ignore[attr-defined]
    assert len(attempts) == 1
    assert attempts[0].provider == "groq"
    assert attempts[0].base_url == _GROQ_BASE_URL
    assert attempts[0].model == "whisper-large-v3-turbo"  # default aplicado


@pytest.mark.parametrize("provider", ["", "google_genai", "desconhecido"])
def test_build_transcriber_so_envia_a_chave_ao_provedor_dela(provider: str):
    spec = LlmProviderSpec(provider=provider, model="", api_key="chave-falsa")
    assert build_transcriber(spec)._attempts == ()  # type: ignore[attr-defined]


def test_build_transcriber_arma_fallback_openai_via_extra_params():
    spec = LlmProviderSpec(
        provider="groq",
        model="whisper-large-v3-turbo",
        api_key="gsk-x",
        extra_params=(
            ("openai_fallback_api_key", "sk-fallback"),
            ("openai_fallback_model", "gpt-4o-transcribe"),
        ),
    )
    attempts = build_transcriber(spec)._attempts  # type: ignore[attr-defined]
    assert [a.provider for a in attempts] == ["groq", "openai"]
    assert attempts[1].model == "gpt-4o-transcribe"


def test_build_transcriber_openai_primary_sem_fallback_duplicado():
    spec = LlmProviderSpec(
        provider="openai",
        model="gpt-4o-mini-transcribe",
        api_key="sk-x",
        extra_params=(("openai_fallback_api_key", "sk-ignorado"),),
    )
    attempts = build_transcriber(spec)._attempts  # type: ignore[attr-defined]
    assert [a.provider for a in attempts] == ["openai"]  # não duplica openai


def test_build_transcriber_sem_api_key_sem_tentativas():
    spec = LlmProviderSpec(provider="groq", model="", api_key="")
    attempts = build_transcriber(spec)._attempts  # type: ignore[attr-defined]
    assert attempts == ()


def test_default_client_factory_constroi_async_openai_com_base_url():
    """A fábrica real constrói o `AsyncOpenAI` (sem rede na construção); o
    `base_url` do Groq é repassado. Chave fictícia, nenhuma chamada emitida."""
    client = _default_client_factory("gsk-x", _GROQ_BASE_URL)
    assert str(client.base_url).startswith("https://api.groq.com")


def test_api_key_redigida_no_repr_do_attempt():
    attempt = TranscriberAttempt(
        provider="groq",
        model="m",
        api_key=SecretStr("gsk-super-secreta"),
        base_url=_GROQ_BASE_URL,
    )
    assert "gsk-super-secreta" not in repr(attempt)


# ------------------------------------------------ da config publicada ao motor
def _config(**campos: str) -> RuntimeConfig:
    return RuntimeConfig.model_validate(
        {
            "tenant_id": "11111111-1111-1111-1111-111111111111",
            "transcription_provider": "groq",
            "transcription_model": "whisper-large-v3-turbo",
            "groq_api_key": "gsk-x",
            "openai_api_key": "sk-dos-embeddings",
            **campos,
        }
    )


@pytest.mark.asyncio
async def test_reserva_cadastrada_assume_quando_a_groq_falha():
    config = _config(openai_fallback_api_key="sk-reserva")
    tentativas = build_transcriber(config.spec_transcription())._attempts  # type: ignore[attr-defined]
    rec = _Recorder(
        {_GROQ_BASE_URL: RuntimeError("groq 503"), None: "olá da openai"}
    )

    texto = await ApiTranscriber(tentativas, client_factory=rec.factory)(
        b"audio", "audio/ogg", "pt"
    )

    assert texto == "olá da openai"
    assert rec.keys == ["gsk-x", "sk-reserva"]


def test_sem_reserva_a_chave_dos_embeddings_nao_vira_reserva():
    """Reaproveitá-la ligaria uma cobrança que ninguém pediu."""
    spec = _config().spec_transcription()

    tentativas = build_transcriber(spec)._attempts  # type: ignore[attr-defined]

    assert spec.extra_params == ()
    assert [t.provider for t in tentativas] == ["groq"]


def test_chave_de_reserva_fora_do_repr():
    config = _config(openai_fallback_api_key="sk-reserva")

    assert "sk-reserva" not in repr(config)
    assert "sk-reserva" not in repr(config.spec_transcription())


def test_maritaca_nao_transcreve_e_a_chave_dela_nao_vai_a_groq():
    spec = LlmProviderSpec(provider="maritaca", model="S5", api_key="chave-falsa")
    assert build_transcriber(spec)._attempts == ()


# --------------------------------------------------------- reserva no Google
_COM_GOOGLE = {
    "google_api_key": "goog-x",
    "transcricao_reserva_provider": "google",
    "transcricao_reserva_model": "gemini-2.5-flash-lite",
}


class _ChatGoogle:
    """Fábrica de chat falsa: guarda a especificação e as mensagens."""

    def __init__(self, texto: str) -> None:
        self.texto = texto
        self.specs: list[LlmProviderSpec] = []
        self.mensagens: list[Any] = []

    def __call__(self, spec: LlmProviderSpec) -> Any:
        self.specs.append(spec)
        mensagens = self.mensagens

        class _Chat(GenericFakeChatModel):
            async def _agenerate(
                self, messages: Any, *args: Any, **kwargs: Any
            ) -> ChatResult:
                mensagens.extend(messages)
                return self._generate(messages)

        return _Chat(messages=iter([AIMessage(self.texto)]))


def _transcritor(
    google: _ChatGoogle, rec: _Recorder, **campos: str
) -> ApiTranscriber:
    spec = _config(**{**_COM_GOOGLE, **campos}).spec_transcription()
    return ApiTranscriber(
        build_transcriber(spec)._attempts,
        client_factory=rec.factory,
        chat_factory=google,
    )


@pytest.mark.asyncio
async def test_groq_fora_do_ar_transcreve_no_google():
    google = _ChatGoogle(" bom dia ")
    rec = _Recorder({_GROQ_BASE_URL: RuntimeError("groq 503")})

    texto = await _transcritor(google, rec)(b"audio", "audio/ogg; codecs=opus", "pt")

    assert texto == "bom dia"
    assert [(s.provider, s.model, s.api_key) for s in google.specs] == [
        ("google_genai", "gemini-2.5-flash-lite", "goog-x")
    ]
    midia = google.mensagens[0].content[1]
    assert midia == {"type": "media", "mime_type": "audio/ogg", "data": "YXVkaW8="}


@pytest.mark.asyncio
async def test_google_sem_fala_e_audio_vazio():
    rec = _Recorder({_GROQ_BASE_URL: RuntimeError("groq 503")})
    transcritor = _transcritor(_ChatGoogle("SEM_FALA."), rec)
    assert await transcritor(b"audio", "audio/ogg", "pt") == ""


@pytest.mark.asyncio
async def test_silencio_reconhecido_pela_groq_nao_vai_ao_google():
    google = _ChatGoogle("fala inventada")
    transcritor = _transcritor(google, _Recorder({_GROQ_BASE_URL: "  "}))
    assert await transcritor(b"audio", "audio/ogg", "pt") == ""
    assert google.specs == []


@pytest.mark.asyncio
async def test_groq_lenta_cede_a_vez_ao_google():
    class _Lento:
        class audio:  # noqa: N801 — forma do SDK
            class transcriptions:  # noqa: N801
                @staticmethod
                async def create(**_kwargs: Any) -> Any:
                    await asyncio.sleep(5)

    tentativas = build_transcriber(_config(**_COM_GOOGLE).spec_transcription())
    transcritor = ApiTranscriber(
        tentativas._attempts,
        client_factory=lambda *_: _Lento(),
        chat_factory=_ChatGoogle("oi"),
        prazo_com_reserva_s=0.05,
    )
    assert await transcritor(b"audio", "audio/ogg", "pt") == "oi"


def test_reserva_do_google_vem_antes_da_openai_e_se_desliga_vazia():
    def provedores(**campos: str) -> list[str]:
        spec = _config(**{**_COM_GOOGLE, **campos}).spec_transcription()
        return [t.provider for t in build_transcriber(spec)._attempts]

    assert provedores() == ["groq", "google_genai"]
    assert provedores(openai_fallback_api_key="sk-r") == [
        "groq",
        "google_genai",
        "openai",
    ]
    assert provedores(transcricao_reserva_provider="") == ["groq"]
    assert provedores(google_api_key="") == ["groq"]
