"""Modelos internos da feature Responder."""

from __future__ import annotations

from dataclasses import dataclass

from ia_engine_jev.domain.models import RespostaBot


@dataclass(frozen=True)
class ResponderData:
    """Dado bruto do datasource: structured output + vetores para o score.

    `message_vec` e `response_vec` vêm nulos quando o provedor de embeddings
    falhou: a resposta já existe e o score cai na confiança declarada pela LLM.
    """

    resposta: RespostaBot
    message_vec: tuple[float, ...] | None
    response_vec: tuple[float, ...] | None
    training_vec: tuple[float, ...] | None
