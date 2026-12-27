"""Transcritor real via API (SDK `openai`, `base_url` intercambiável).

Estratégia de fallback encadeada: primary Groq `whisper-large-v3-turbo`
(único com suporte nativo a ogg/opus do WhatsApp), fallback OpenAI
`gpt-4o-mini-transcribe`. Texto vazio só quando um provedor respondeu e não
achou fala (o `process` do usecase decide). Se nenhum respondeu, a última
exceção sobe para o repositório traduzir: devolver "" ali fazia chave recusada
aparecer no log como "transcrição vazia".

Segurança/observabilidade:
- `api_key` sempre em `SecretStr` (repr redigido); nunca logada.
- Áudio bruto e texto transcrito NUNCA em log, em nenhum nível.
- Span `ia.transcribe` por tentativa, com atributos provedor/modelo/duração e
  `error_code` na falha — retry/fallback fica visível no trace.
"""

from __future__ import annotations

import time
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from typing import Any, Protocol

from loguru import logger
from openai import AsyncOpenAI
from opentelemetry import trace
from opentelemetry.trace import StatusCode
from pydantic import SecretStr

from ia_engine_jev.domain.models import LlmProviderSpec
from ia_engine_jev.llm.errors import ProviderConfigException
from ia_engine_jev.llm.falha_provedor import status_http
from ia_engine_jev.shared.duracao_audio import segundos_do_audio
from ia_engine_jev.telemetry import registrar_audio

_tracer = trace.get_tracer("ia_engine_jev")

_GROQ_BASE_URL = "https://api.groq.com/openai/v1"
_DEFAULT_GROQ_MODEL = "whisper-large-v3-turbo"
_DEFAULT_OPENAI_MODEL = "gpt-4o-mini-transcribe"
_GROQ_PROVIDER = "groq"
# A Groq cobra ao menos 10 s por chamada (console.groq.com/docs/speech-to-text).
_MINIMO_COBRADO_GROQ_S = 10.0
_OPENAI_PROVIDER = "openai"

# Chaves opcionais em `extra_params` para armar o fallback OpenAI por tenant
# (resolvidas pelo worker; sem mudança de proto). Ausentes => sem fallback.
_FALLBACK_KEY_PARAM = "openai_fallback_api_key"
_FALLBACK_MODEL_PARAM = "openai_fallback_model"

_MIME_EXT = {
    "audio/ogg": "ogg",
    "audio/opus": "ogg",
    "audio/mpeg": "mp3",
    "audio/mp3": "mp3",
    "audio/mp4": "m4a",
    "audio/m4a": "m4a",
    "audio/x-m4a": "m4a",
    "audio/wav": "wav",
    "audio/x-wav": "wav",
    "audio/webm": "webm",
    "audio/flac": "flac",
}


class AsyncTranscriptionClient(Protocol):
    """Forma mínima do cliente usada aqui (duck-typing p/ testes sem rede)."""

    @property
    def audio(self) -> Any: ...


ClientFactory = Callable[[str, str | None], AsyncTranscriptionClient]


def _default_client_factory(
    api_key: str, base_url: str | None
) -> AsyncTranscriptionClient:
    return AsyncOpenAI(api_key=api_key, base_url=base_url)


@dataclass(frozen=True)
class TranscriberAttempt:
    """Uma tentativa de transcrição contra um provedor específico."""

    provider: str  # rótulo p/ observabilidade: "groq" | "openai"
    model: str
    api_key: SecretStr
    base_url: str | None = None


def _audio_filename(mimetype: str) -> str:
    ext = _MIME_EXT.get((mimetype or "").strip().lower(), "ogg")
    return f"audio.{ext}"


class ApiTranscriber:
    """Transcritor com fallback encadeado; levanta só se todos falharem."""

    def __init__(
        self,
        attempts: Sequence[TranscriberAttempt],
        *,
        client_factory: ClientFactory = _default_client_factory,
    ) -> None:
        self._attempts = tuple(attempts)
        self._client_factory = client_factory

    async def __call__(self, audio_bytes: bytes, mimetype: str, language: str) -> str:
        filename = _audio_filename(mimetype)
        content_type = (mimetype or "audio/ogg").strip() or "audio/ogg"
        if not self._attempts:
            raise ProviderConfigException(
                "transcrição sem chave de API do provedor configurada"
            )
        ultima_falha: Exception | None = None
        houve_resposta = False
        for attempt in self._attempts:
            try:
                text = await self._try(
                    attempt, audio_bytes, filename, content_type, language
                )
            except Exception as exc:  # noqa: BLE001 — tenta o próximo provedor
                ultima_falha = exc
                continue
            if text:
                return text
            houve_resposta = True
        if ultima_falha is not None and not houve_resposta:
            raise ultima_falha
        return ""

    async def _try(
        self,
        attempt: TranscriberAttempt,
        audio_bytes: bytes,
        filename: str,
        content_type: str,
        language: str,
    ) -> str:
        start = time.perf_counter()
        with _tracer.start_as_current_span(
            "ia.transcribe", record_exception=False, set_status_on_exception=False
        ) as span:
            span.set_attribute("ia.transcribe.provider", attempt.provider)
            span.set_attribute("ia.transcribe.model", attempt.model)
            try:
                client = self._client_factory(
                    attempt.api_key.get_secret_value(), attempt.base_url
                )
                result = await client.audio.transcriptions.create(
                    model=attempt.model,
                    file=(filename, audio_bytes, content_type),
                    language=language,
                )
                text = (getattr(result, "text", "") or "").strip()
                segundos = segundos_do_audio(audio_bytes)
                if attempt.provider == _GROQ_PROVIDER:
                    segundos = max(segundos, _MINIMO_COBRADO_GROQ_S)
                registrar_audio(attempt.provider, attempt.model, segundos)
                span.set_attribute(
                    "ia.transcribe.duration_ms",
                    (time.perf_counter() - start) * 1000,
                )
                if not text:
                    span.set_attribute("ia.transcribe.error_code", "empty_result")
                return text
            except Exception as exc:
                span.set_attribute(
                    "ia.transcribe.duration_ms",
                    (time.perf_counter() - start) * 1000,
                )
                # Só o tipo da exceção (nunca a mensagem: pode conter fragmento
                # de chave/detalhe do provedor).
                erro = type(exc).__name__
                span.set_attribute("ia.transcribe.error_code", erro)
                span.set_status(StatusCode.ERROR)
                logger.warning(
                    "provedor de transcrição falhou",
                    provider=attempt.provider,
                    model=attempt.model,
                    error_code=erro,
                    http_status=status_http(exc),
                )
                raise


def _extra(spec: LlmProviderSpec) -> dict[str, str]:
    return {key: value for key, value in spec.extra_params if key}


def build_transcriber(spec: LlmProviderSpec) -> ApiTranscriber:
    """Monta o `ApiTranscriber` a partir da config resolvida por tenant.

    Primary = provedor do `spec` (Groq por padrão, único com ogg/opus nativo).
    Fallback OpenAI só é armado se `extra_params[openai_fallback_api_key]`
    vier preenchido (resolvido pelo worker por tenant). Sem chave alguma, o
    transcritor não tem tentativas e falha como erro de configuração.
    """
    provider = spec.provider.strip().lower()
    extra = _extra(spec)
    attempts: list[TranscriberAttempt] = []

    if spec.api_key:
        if provider == _OPENAI_PROVIDER:
            attempts.append(
                TranscriberAttempt(
                    provider=_OPENAI_PROVIDER,
                    model=(spec.model or _DEFAULT_OPENAI_MODEL),
                    api_key=SecretStr(spec.api_key),
                    base_url=None,
                )
            )
        elif provider == _GROQ_PROVIDER:
            # Só ela: a chave de outro provedor não pode ser enviada à Groq.
            attempts.append(
                TranscriberAttempt(
                    provider=_GROQ_PROVIDER,
                    model=(spec.model or _DEFAULT_GROQ_MODEL),
                    api_key=SecretStr(spec.api_key),
                    base_url=_GROQ_BASE_URL,
                )
            )

    fallback_key = extra.get(_FALLBACK_KEY_PARAM)
    if fallback_key and provider != _OPENAI_PROVIDER:
        attempts.append(
            TranscriberAttempt(
                provider=_OPENAI_PROVIDER,
                model=extra.get(_FALLBACK_MODEL_PARAM) or _DEFAULT_OPENAI_MODEL,
                api_key=SecretStr(fallback_key),
                base_url=None,
            )
        )

    return ApiTranscriber(attempts)
