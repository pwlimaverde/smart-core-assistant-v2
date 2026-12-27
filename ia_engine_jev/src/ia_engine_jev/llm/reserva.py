"""Reserva automática do provedor de chat.

O principal tem um prazo curto e uma tentativa; se falhar, a mesma conversa vai
ao provedor de reserva. A reserva é um `BaseChatModel` como outro qualquer, então
nenhuma feature precisa saber que ela existe.
"""

from __future__ import annotations

import asyncio
from typing import Any

from langchain_core.callbacks import (
    AsyncCallbackManagerForLLMRun,
    CallbackManagerForLLMRun,
)
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import BaseMessage
from langchain_core.outputs import ChatGeneration, ChatResult
from langchain_core.runnables import Runnable, RunnableLambda
from loguru import logger

from ia_engine_jev.llm.falha_provedor import motivo_da_falha, status_http
from ia_engine_jev.telemetry import contar_falha_provedor, contar_reserva_llm

# O worker espera 8 s pela resposta inteira: o principal precisa desistir com
# tempo de a reserva responder.
PRAZO_DO_PRINCIPAL_S = 4.0


class ChatComReserva(BaseChatModel):
    """Chama `principal`; se falhar, `reserva` (ver `_mesma_conta_recusada`)."""

    principal: BaseChatModel
    reserva: BaseChatModel
    nome_principal: str
    nome_reserva: str
    prazo_s: float = PRAZO_DO_PRINCIPAL_S
    # `None` = quem chama limita. Na mídia há teto: passar da espera do worker faria
    # ele repetir, e pagar, a chamada inteira.
    prazo_da_reserva_s: float | None = None

    @property
    def _llm_type(self) -> str:
        return "chat_com_reserva"

    def _generate(
        self,
        messages: list[BaseMessage],
        stop: list[str] | None = None,
        run_manager: CallbackManagerForLLMRun | None = None,
        **kwargs: Any,
    ) -> ChatResult:
        raise NotImplementedError("o motor só usa a chamada assíncrona")

    async def _agenerate(
        self,
        messages: list[BaseMessage],
        stop: list[str] | None = None,
        run_manager: AsyncCallbackManagerForLLMRun | None = None,
        **kwargs: Any,
    ) -> ChatResult:
        prazo = asyncio.timeout(self.prazo_s)
        try:
            async with prazo:
                mensagem = await self.principal.ainvoke(messages, stop=stop, **kwargs)
        except Exception as exc:  # noqa: BLE001 — a reserva responde
            if self._mesma_conta_recusada(exc):
                raise
            self._avisar(exc, estourou=prazo.expired())
            async with asyncio.timeout(self.prazo_da_reserva_s):
                mensagem = await self.reserva.ainvoke(messages, stop=stop, **kwargs)
        return ChatResult(generations=[ChatGeneration(message=mensagem)])

    def with_structured_output(
        self, schema: Any, *, include_raw: bool = False, **kwargs: Any
    ) -> Runnable[Any, Any]:
        """Cada provedor monta o schema do jeito dele; saída fora do schema
        também aciona a reserva."""
        principal = self.principal.with_structured_output(
            schema, include_raw=include_raw, **kwargs
        )
        reserva = self.reserva.with_structured_output(
            schema, include_raw=include_raw, **kwargs
        )

        async def chamar(entrada: Any) -> Any:
            prazo = asyncio.timeout(self.prazo_s)
            try:
                async with prazo:
                    return await principal.ainvoke(entrada)
            except Exception as exc:  # noqa: BLE001 — a reserva responde
                if self._mesma_conta_recusada(exc):
                    raise
                self._avisar(exc, estourou=prazo.expired())
                async with asyncio.timeout(self.prazo_da_reserva_s):
                    return await reserva.ainvoke(entrada)

        return RunnableLambda(chamar)

    def _mesma_conta_recusada(self, exc: Exception) -> bool:
        """Sem crédito ou com a chave recusada, outro modelo da mesma conta
        falharia igual."""
        return self.nome_principal == self.nome_reserva and motivo_da_falha(exc) in (
            "sem_credito",
            "credencial",
        )

    def _avisar(self, exc: Exception, *, estourou: bool) -> None:
        # Só o tipo e o status: a mensagem do provedor pode citar a conversa.
        erro = type(exc).__name__
        if estourou:
            # O nosso prazo cancela a chamada, e o cancelamento não passa pelo
            # observador do modelo.
            contar_falha_provedor(self.nome_principal, "tempo_esgotado")
        contar_reserva_llm(self.nome_principal, self.nome_reserva)
        logger.warning(
            "provedor de LLM falhou; usando a reserva",
            provider=self.nome_principal,
            reserva=self.nome_reserva,
            error_code=erro,
            http_status=status_http(exc),
        )
