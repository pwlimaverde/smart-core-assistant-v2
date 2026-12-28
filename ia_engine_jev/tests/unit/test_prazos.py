"""Prazos internos do motor: cada um termina antes do prazo de quem o espera."""

import asyncio
from typing import Any

import grpc
import pytest

from ia_engine_jev.llm.reserva import PRAZO_DA_RESERVA_S, PRAZO_DO_PRINCIPAL_S
from ia_engine_jev.prazos import PRAZO_DO_RESPONDER_S, com_prazo


class _Abortado(Exception):
    pass


class _Contexto:
    codigo: grpc.StatusCode | None = None

    async def abort(self, codigo: grpc.StatusCode, _detalhe: str) -> None:
        self.codigo = codigo
        raise _Abortado


class _Servico:
    cancelada = False

    @com_prazo(0.02)
    async def rpc(self, demora: float, _contexto: Any) -> str:
        try:
            await asyncio.sleep(demora)
        except asyncio.CancelledError:
            self.cancelada = True
            raise
        return "ok"


@pytest.mark.asyncio
async def test_prazo_esgotado_cancela_a_chamada_e_vira_deadline():
    servico, contexto = _Servico(), _Contexto()
    assert await servico.rpc(0, contexto) == "ok"
    with pytest.raises(_Abortado):
        await servico.rpc(5, contexto)
    assert contexto.codigo is grpc.StatusCode.DEADLINE_EXCEEDED
    assert servico.cancelada


def test_principal_e_reserva_cabem_na_resposta():
    # 3 s é o teto dos vetores do score, a última etapa da resposta.
    assert PRAZO_DO_PRINCIPAL_S + PRAZO_DA_RESERVA_S + 3 < PRAZO_DO_RESPONDER_S
