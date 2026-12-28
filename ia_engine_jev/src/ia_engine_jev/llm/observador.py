"""Observador das chamadas de chat: conta as que o provedor recusou.

Fica preso ao modelo na fábrica, então vale para toda feature e para os dois
lados da reserva sem que ninguém precise lembrar de contar.
"""

from __future__ import annotations

from typing import Any

from langchain_core.callbacks import AsyncCallbackHandler

from ia_engine_jev.llm.falha_provedor import motivo_da_falha
from ia_engine_jev.telemetry import contar_falha_provedor


class ContadorDeFalhas(AsyncCallbackHandler):
    """Conta cada chamada que terminou em erro no provedor."""

    def __init__(self, provedor: str) -> None:
        self._provedor = provedor

    async def on_chat_model_start(self, *_args: Any, **_kwargs: Any) -> None:
        # Sem isto o LangChain transforma as mensagens em texto para o
        # `on_llm_start`, e uma mídia em base64 tem dezenas de MB.
        return None

    async def on_llm_error(self, error: BaseException, **_kwargs: Any) -> None:
        contar_falha_provedor(self._provedor, motivo_da_falha(error))
