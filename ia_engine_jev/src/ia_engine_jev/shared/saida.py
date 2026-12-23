"""Leitura do texto que a LLM devolveu."""

from __future__ import annotations

from typing import Any


def texto_da_saida(saida: Any) -> str:
    """Texto puro da mensagem.

    `text` junta os blocos: na Responses API (Maritaca) e em alguns modelos do
    Gemini o `content` é uma lista, e o `str()` dela mandaria a estrutura crua ao
    cliente.
    """
    texto = getattr(saida, "text", None)
    if isinstance(texto, str):
        return str(texto)
    conteudo = getattr(saida, "content", saida)
    return conteudo if isinstance(conteudo, str) else str(conteudo)
