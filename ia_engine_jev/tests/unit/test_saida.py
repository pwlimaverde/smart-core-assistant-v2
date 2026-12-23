"""Texto da LLM: string simples ou lista de blocos (Responses API)."""

from __future__ import annotations

import pytest
from langchain_core.messages import AIMessage

from ia_engine_jev.shared.saida import texto_da_saida


@pytest.mark.parametrize(
    ("saida", "esperado"),
    [
        (AIMessage("Olá!"), "Olá!"),
        (
            AIMessage(
                [
                    {"type": "reasoning", "summary": []},
                    {"type": "text", "text": "Olá, "},
                    {"type": "text", "text": "Ana!"},
                ]
            ),
            "Olá, Ana!",
        ),
        ("texto cru", "texto cru"),
    ],
)
def test_texto_da_saida(saida: object, esperado: str):
    assert texto_da_saida(saida) == esperado
