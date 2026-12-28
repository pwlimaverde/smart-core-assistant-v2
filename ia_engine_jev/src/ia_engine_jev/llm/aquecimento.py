"""Carrega os SDKs dos provedores antes da primeira conversa.

A primeira construção de cada cliente importa o SDK e leva alguns segundos. Sem
isto, a primeira busca depois de um deploy passaria do prazo do servidor (3 s) e a
resposta sairia sem a base.
"""

from __future__ import annotations

import time

from loguru import logger

from ia_engine_jev.domain.models import LlmProviderSpec
from ia_engine_jev.llm.embeddings_factory import build_embeddings
from ia_engine_jev.llm.provider_factory import build_chat_model

# Chave e modelo de mentira: só constrói o cliente, nenhuma chamada sai.
_FALSO = "aquecimento"


def aquecer() -> None:
    """Melhor esforço: um SDK que não carrega aqui falha depois, com o motivo."""
    inicio = time.perf_counter()
    for construir, provedor in (
        (build_embeddings, "openai"),
        (build_chat_model, "maritaca"),
        (build_chat_model, "google_genai"),
    ):
        try:
            construir(LlmProviderSpec(provedor, _FALSO, _FALSO))
        except Exception as exc:  # noqa: BLE001 — não impede o motor de subir
            logger.warning(
                "SDK não carregou no aquecimento",
                provider=provedor,
                error_code=type(exc).__name__,
            )
    logger.info(
        "SDKs carregados", duracao_ms=round((time.perf_counter() - inicio) * 1000)
    )
