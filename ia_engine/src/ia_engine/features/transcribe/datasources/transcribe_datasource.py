"""Datasource da feature Transcribe: todo o I/O da feature.

Baixa o áudio via URL pré-assinada, delega a transcrição ao `AudioTranscriber`
construído pela fábrica e gera o resumo best-effort com o chat model. Falhas
técnicas propagam como exceção — a tradução para erro de domínio é do
`TranscribeRepository`.
"""

from __future__ import annotations

import asyncio
from collections.abc import Callable

import httpx
from langchain_core.language_models.chat_models import BaseChatModel
from loguru import logger
from py_return_success_or_error import DataSource

from ia_engine.domain.models import LlmProviderSpec
from ia_engine.features.transcribe.domain.models import TranscricaoBruta
from ia_engine.features.transcribe.domain.parameters import (
    TranscribeParameters,
)
from ia_engine.features.transcribe.domain.services import AudioTranscriber
from ia_engine.llm.falha_provedor import status_http
from ia_engine.shared.media import download_media

ChatModelFactory = Callable[[LlmProviderSpec], BaseChatModel]
TranscriberFactory = Callable[[LlmProviderSpec], AudioTranscriber]

_SUMMARY_FALLBACK_LEN = 200
# A transcrição já está pronta quando o resumo começa: modelo lento não pode
# estourar o prazo do worker (60 s) e jogar a transcrição fora.
_PRAZO_DO_RESUMO_S = 15.0


class TranscribeDataSource(
    DataSource[TranscricaoBruta, TranscribeParameters]
):
    """Download + transcrição + resumo (best-effort)."""

    def __init__(
        self,
        *,
        transcriber_factory: TranscriberFactory,
        chat_model_factory: ChatModelFactory,
        http_client: httpx.AsyncClient | None = None,
    ) -> None:
        self._transcriber_factory = transcriber_factory
        self._chat_model_factory = chat_model_factory
        self._http_client = http_client

    async def __call__(
        self, parameters: TranscribeParameters
    ) -> TranscricaoBruta:
        transcriber = self._transcriber_factory(
            parameters.transcription_provider
        )
        audio_bytes = await download_media(
            parameters.url, client=self._http_client
        )
        lang = (parameters.language or "pt").strip() or "pt"

        transcricao = (
            await transcriber(audio_bytes, parameters.mimetype, lang)
        ).strip()
        if not transcricao:
            # Sem texto não há o que resumir; o process decide a falha.
            return TranscricaoBruta(transcricao="", resumo="")

        resumo = await self._resumir(transcricao, parameters.resumo_provider)
        return TranscricaoBruta(transcricao=transcricao, resumo=resumo)

    async def _resumir(self, transcricao: str, provider: LlmProviderSpec) -> str:
        """Resumo best-effort: nem config inválida perde a transcrição."""
        try:
            model = self._chat_model_factory(provider)
        except Exception as exc:  # noqa: BLE001 — resumo nunca quebra o fluxo
            _avisar_resumo_falhou(exc)
            return _fallback_resumo(transcricao)
        return await _summarize(transcricao, model)


def _avisar_resumo_falhou(exc: Exception) -> None:
    # Só o tipo e o status: a mensagem do provedor pode citar a transcrição.
    logger.warning(
        "resumo da transcrição falhou; usando recorte do texto",
        error_code=type(exc).__name__,
        http_status=status_http(exc),
    )


async def _summarize(transcricao: str, model: BaseChatModel) -> str:
    """Resume a transcrição via chat model; degrada para recorte em falha."""
    prompt = (
        "Resuma em português, em 1 a 3 frases, o conteúdo do áudio transcrito "
        "abaixo. Responda apenas com o resumo.\n\n"
        f"Transcrição:\n{transcricao}"
    )
    try:
        response = await asyncio.wait_for(
            model.ainvoke(prompt), timeout=_PRAZO_DO_RESUMO_S
        )
        # `text` junta os blocos: no Gemini o `content` pode vir como lista, e o
        # `str()` dela gravaria a estrutura crua no resumo.
        texto = getattr(response, "text", None)
        if not isinstance(texto, str):
            content = getattr(response, "content", response)
            texto = content if isinstance(content, str) else str(content)
        resumo = texto.strip()
        return resumo or _fallback_resumo(transcricao)
    except Exception as exc:  # noqa: BLE001 — resumo nunca quebra o fluxo principal
        _avisar_resumo_falhou(exc)
        return _fallback_resumo(transcricao)


def _fallback_resumo(text: str) -> str:
    text = text.strip()
    if len(text) <= _SUMMARY_FALLBACK_LEN:
        return text
    return text[: _SUMMARY_FALLBACK_LEN - 3].rstrip() + "..."
