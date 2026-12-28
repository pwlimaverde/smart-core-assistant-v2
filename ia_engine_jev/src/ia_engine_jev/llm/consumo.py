"""Conta o que cada chamada paga consumiu: tokens de texto e de embedding.

O contador de chat fica preso ao modelo na fábrica, então vale para toda feature e
para os dois lados da reserva, sem que ninguém precise lembrar de contar.
"""

from __future__ import annotations

from collections.abc import Sequence
from typing import Any

from langchain_core.callbacks import AsyncCallbackHandler
from langchain_core.outputs import LLMResult

from ia_engine_jev.domain.models import LlmProviderSpec
from ia_engine_jev.telemetry import registrar_tokens

# O SDK de embeddings não devolve o consumo. Em português um token tem de 3 a 4
# letras: dividir por 3 erra para mais, que é o lado seguro de um alerta de custo.
_LETRAS_POR_TOKEN = 3


class ContadorDeTokens(AsyncCallbackHandler):
    """Registra os tokens informados pelo provedor ao fim de cada chamada."""

    def __init__(self, provedor: str, modelo: str) -> None:
        self._provedor = provedor
        self._modelo = modelo

    async def on_chat_model_start(self, *_args: Any, **_kwargs: Any) -> None:
        # Sem isto o LangChain transforma as mensagens em texto para o
        # `on_llm_start`, e uma mídia em base64 tem dezenas de MB.
        return None

    async def on_llm_end(self, response: LLMResult, **_kwargs: Any) -> None:
        for geracao in (g for grupo in response.generations for g in grupo):
            mensagem = getattr(geracao, "message", None)
            uso = getattr(mensagem, "usage_metadata", None) or {}
            registrar_tokens(
                self._provedor,
                self._modelo,
                int(uso.get("input_tokens", 0)),
                int(uso.get("output_tokens", 0)),
            )


def registrar_embedding(spec: LlmProviderSpec, textos: Sequence[str]) -> None:
    """Tokens estimados de uma chamada de embedding que deu certo."""
    letras = sum(len(t) for t in textos)
    registrar_tokens(spec.provider, spec.model, -(-letras // _LETRAS_POR_TOKEN), 0)
