"""Modelos da feature SugerirEscrita."""

from __future__ import annotations

from dataclasses import dataclass, field

from pydantic import BaseModel, Field


class TextoSugerido(BaseModel):
    """Schema da resposta estruturada do LLM."""

    texto: str = Field(description="O texto corrigido, sem comentários nem aspas.")


@dataclass(frozen=True)
class RespostaDoLlm:
    """O que o datasource devolve: texto ainda sem conferência e o consumo.

    `texto` é `None` quando o modelo respondeu fora do formato pedido.
    """

    texto: str | None = field(repr=False)
    tokens_entrada: int = 0
    tokens_saida: int = 0


@dataclass(frozen=True)
class Sugestao:
    """Resultado conferido.

    `resultado` vai para o trace: `sugerida`, `sem_mudanca`, `vazia`, `numeros`,
    `tamanho` ou `formato` — os quatro últimos são motivos de descarte.
    """

    resultado: str
    texto: str = field(default="", repr=False)
    tokens_entrada: int = 0
    tokens_saida: int = 0

    @property
    def mudou(self) -> bool:
        return self.resultado == "sugerida"

    @property
    def descartada(self) -> bool:
        return self.resultado not in ("sugerida", "sem_mudanca")
