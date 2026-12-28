"""Prazo do motor para uma RPC inteira.

O servidor Rust desiste em 20 s (`ia_client/src/resilient.rs`). O motor para antes:
assim o erro chega com o motivo, e nenhuma chamada paga continua sem quem a leia.
"""

from __future__ import annotations

import asyncio
import functools
from collections.abc import Awaitable, Callable
from typing import Any

import grpc

PRAZO_DO_RESPONDER_S = 18.0


def com_prazo[**P, R](
    prazo_s: float,
) -> Callable[[Callable[P, Awaitable[R]]], Callable[P, Awaitable[R]]]:
    """Encerra o método do servicer com `DEADLINE_EXCEEDED` ao fim de `prazo_s`."""

    def decorar(metodo: Callable[P, Awaitable[R]]) -> Callable[P, Awaitable[R]]:
        @functools.wraps(metodo)
        async def envolvido(*args: P.args, **kwargs: P.kwargs) -> R:
            try:
                async with asyncio.timeout(prazo_s):
                    return await metodo(*args, **kwargs)
            except TimeoutError:
                contexto: Any = args[2]
                await contexto.abort(
                    grpc.StatusCode.DEADLINE_EXCEEDED, "prazo da resposta esgotado"
                )
                raise  # o `abort` sempre levanta antes

        return envolvido

    return decorar
