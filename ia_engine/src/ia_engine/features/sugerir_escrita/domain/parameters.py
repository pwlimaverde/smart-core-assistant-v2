"""Parâmetros de entrada da feature SugerirEscrita — só dados."""

from __future__ import annotations

from dataclasses import dataclass, field
from functools import cached_property

from py_return_success_or_error import Parameters

from ia_engine.domain.models import LlmProviderSpec
from ia_engine.features.sugerir_escrita.domain.mascara import (
    TextoMascarado,
    mascarar,
)


@dataclass(frozen=True)
class SugerirEscritaParameters(Parameters):
    """Entrada do RPC SugerirEscrita."""

    # Fora do `repr`: é o que o atendente está escrevendo.
    texto: str = field(repr=False)
    llm: LlmProviderSpec
    prompts: dict[str, str] = field(default_factory=dict, repr=False)

    @cached_property
    def mascarado(self) -> TextoMascarado:
        """O texto como ele sai do servidor."""
        return mascarar(self.texto)
