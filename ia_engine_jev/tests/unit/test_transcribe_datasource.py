"""Testes do datasource da feature Transcribe (`transcribe_datasource.py`).

Cobre o resumo best-effort (`_summarize`/`_fallback_resumo`, funções puras)
e o caminho de transcrição vazia (não chama o resumidor) — mock só na
fronteira externa (o `AudioTranscriber`/chat model e o download de mídia,
nunca a lógica de domínio).
"""

from __future__ import annotations

from typing import Any

import pytest
from langchain_core.messages import AIMessage

from ia_engine_jev.domain.models import LlmProviderSpec
from ia_engine_jev.features.transcribe.datasources.transcribe_datasource import (
    TranscribeDataSource,
    _fallback_resumo,
    _summarize,
)
from ia_engine_jev.features.transcribe.domain.parameters import TranscribeParameters

SPEC = LlmProviderSpec(provider="openai", model="gpt-4o-mini")


# ------------------------------------------------------------ _fallback_resumo
def test_fallback_resumo_texto_curto_mantido_integral():
    assert _fallback_resumo("  áudio curto  ") == "áudio curto"


def test_fallback_resumo_texto_longo_e_truncado_com_reticencias():
    texto = "x" * 250
    resumo = _fallback_resumo(texto)
    assert resumo.endswith("...")
    assert len(resumo) == 200


# ------------------------------------------------------------------ _summarize
class _RaisingModel:
    async def ainvoke(self, _prompt: str) -> Any:
        raise RuntimeError("provedor indisponível")


class _OkModel:
    def __init__(self, content: str) -> None:
        self._content = content

    async def ainvoke(self, _prompt: str) -> Any:
        class _Resp:
            content = self._content

        return _Resp()


@pytest.mark.asyncio
async def test_summarize_com_falha_do_modelo_degrada_para_fallback():
    """Resumo nunca quebra o fluxo principal: falha do chat model vira o
    recorte determinístico da transcrição."""
    resumo = await _summarize("transcrição bem longa " * 20, _RaisingModel())
    assert resumo == _fallback_resumo("transcrição bem longa " * 20)


@pytest.mark.asyncio
async def test_summarize_com_sucesso_usa_conteudo_do_modelo():
    resumo = await _summarize("olá mundo", _OkModel("resumo gerado"))
    assert resumo == "resumo gerado"


@pytest.mark.asyncio
async def test_summarize_junta_os_blocos_de_texto_do_modelo():
    """O Gemini devolve `content` em blocos; o resumo é só o texto deles."""

    class _Blocos:
        async def ainvoke(self, _prompt: str) -> AIMessage:
            return AIMessage(content=[{"type": "text", "text": "resumo em blocos"}])

    assert await _summarize("olá", _Blocos()) == "resumo em blocos"


@pytest.mark.asyncio
async def test_summarize_resposta_vazia_degrada_para_fallback():
    resumo = await _summarize("texto original", _OkModel("   "))
    assert resumo == _fallback_resumo("texto original")


# --------------------------------------------------------------- datasource
class _FakeTranscriberVazio:
    async def __call__(
        self, _audio_bytes: bytes, _mimetype: str, _language: str
    ) -> str:
        return "   "


class _FakeTranscriberComTexto:
    async def __call__(
        self, _audio_bytes: bytes, _mimetype: str, _language: str
    ) -> str:
        return "conteúdo transcrito"


@pytest.mark.asyncio
async def test_datasource_transcricao_vazia_nao_chama_resumidor(
    monkeypatch: pytest.MonkeyPatch,
):
    async def _fake_download(_url: str, **_kwargs: Any) -> bytes:
        return b"audio-bytes"

    monkeypatch.setattr(
        "ia_engine_jev.features.transcribe.datasources.transcribe_datasource"
        ".download_media",
        _fake_download,
    )
    chamado = False

    def _chat_model_factory(_spec: LlmProviderSpec) -> _OkModel:
        nonlocal chamado
        chamado = True
        return _OkModel("não deveria ser usado")

    datasource = TranscribeDataSource(
        transcriber_factory=lambda _spec: _FakeTranscriberVazio(),
        chat_model_factory=_chat_model_factory,
    )
    resultado = await datasource(
        TranscribeParameters(
            url="https://r2.example/audio.ogg",
            mimetype="audio/ogg",
            language="pt",
            transcription_provider=SPEC,
            resumo_provider=SPEC,
        )
    )
    assert resultado.transcricao == ""
    assert resultado.resumo == ""
    assert chamado is False


@pytest.mark.asyncio
async def test_datasource_com_transcricao_gera_resumo(
    monkeypatch: pytest.MonkeyPatch,
):
    async def _fake_download(_url: str, **_kwargs: Any) -> bytes:
        return b"audio-bytes"

    monkeypatch.setattr(
        "ia_engine_jev.features.transcribe.datasources.transcribe_datasource"
        ".download_media",
        _fake_download,
    )
    datasource = TranscribeDataSource(
        transcriber_factory=lambda _spec: _FakeTranscriberComTexto(),
        chat_model_factory=lambda _spec: _OkModel("resumo curto"),
    )
    resultado = await datasource(
        TranscribeParameters(
            url="https://r2.example/audio.ogg",
            mimetype="audio/ogg",
            language="",
            transcription_provider=SPEC,
            resumo_provider=SPEC,
        )
    )
    assert resultado.transcricao == "conteúdo transcrito"
    assert resultado.resumo == "resumo curto"


@pytest.mark.asyncio
async def test_resumo_usa_o_modelo_de_chat_e_nao_o_de_transcricao(
    monkeypatch: pytest.MonkeyPatch,
):
    """O Whisper não gera texto: pedir o resumo a ele falhava em toda chamada e
    o "resumo" era sempre o recorte da transcrição."""

    async def _fake_download(_url: str, **_kwargs: Any) -> bytes:
        return b"audio-bytes"

    monkeypatch.setattr(
        "ia_engine_jev.features.transcribe.datasources.transcribe_datasource"
        ".download_media",
        _fake_download,
    )
    pedidos: list[LlmProviderSpec] = []

    def _chat_model_factory(spec: LlmProviderSpec) -> _OkModel:
        pedidos.append(spec)
        return _OkModel("resumo curto")

    chat = LlmProviderSpec(provider="google_genai", model="modelo-de-chat")
    whisper = LlmProviderSpec(provider="groq", model="whisper-large-v3-turbo")
    datasource = TranscribeDataSource(
        transcriber_factory=lambda _spec: _FakeTranscriberComTexto(),
        chat_model_factory=_chat_model_factory,
    )
    await datasource(
        TranscribeParameters(
            url="https://r2.example/audio.ogg",
            mimetype="audio/ogg",
            language="pt",
            transcription_provider=whisper,
            resumo_provider=chat,
        )
    )
    assert pedidos == [chat]


@pytest.mark.asyncio
async def test_modelo_de_resumo_invalido_nao_perde_a_transcricao(
    monkeypatch: pytest.MonkeyPatch,
):
    async def _fake_download(_url: str, **_kwargs: Any) -> bytes:
        return b"audio-bytes"

    monkeypatch.setattr(
        "ia_engine_jev.features.transcribe.datasources.transcribe_datasource"
        ".download_media",
        _fake_download,
    )

    def _chat_model_factory(_spec: LlmProviderSpec) -> _OkModel:
        raise RuntimeError("model do LLM não informado")

    datasource = TranscribeDataSource(
        transcriber_factory=lambda _spec: _FakeTranscriberComTexto(),
        chat_model_factory=_chat_model_factory,
    )
    resultado = await datasource(
        TranscribeParameters(
            url="https://r2.example/audio.ogg",
            mimetype="audio/ogg",
            language="pt",
            transcription_provider=SPEC,
            resumo_provider=SPEC,
        )
    )
    assert resultado.transcricao == "conteúdo transcrito"
    assert resultado.resumo == "conteúdo transcrito"


@pytest.mark.asyncio
@pytest.mark.parametrize(
    ("prompts", "esperado"),
    [
        ({"PROMPT_TRANSCRIBE_RESUMO": "Liste só os pedidos."}, "Liste só os pedidos."),
        ({"PROMPT_TRANSCRIBE_RESUMO": "  "}, "Resuma em português"),
        ({}, "Resuma em português"),
    ],
)
async def test_resumo_usa_o_prompt_da_empresa(
    monkeypatch: pytest.MonkeyPatch, prompts: dict[str, str], esperado: str
):
    async def _fake_download(_url: str, **_kwargs: Any) -> bytes:
        return b"audio-bytes"

    monkeypatch.setattr(
        "ia_engine_jev.features.transcribe.datasources.transcribe_datasource"
        ".download_media",
        _fake_download,
    )
    recebidos: list[str] = []

    class _Modelo:
        async def ainvoke(self, prompt: str) -> Any:
            recebidos.append(prompt)
            return "resumo"

    datasource = TranscribeDataSource(
        transcriber_factory=lambda _spec: _FakeTranscriberComTexto(),
        chat_model_factory=lambda _spec: _Modelo(),
    )
    resultado = await datasource(
        TranscribeParameters(
            url="https://r2.example/audio.ogg",
            mimetype="audio/ogg",
            language="pt",
            transcription_provider=SPEC,
            resumo_provider=SPEC,
            prompts=prompts,
        )
    )
    assert recebidos[0].startswith(esperado)
    assert f"<transcricao>\n{resultado.transcricao}\n</transcricao>" in recebidos[0]
