"""RPC SugerirEscrita de ponta a ponta, com o servidor gRPC real e LLM falso."""

from __future__ import annotations

import json
from collections.abc import AsyncIterator, Callable
from contextlib import asynccontextmanager
from typing import Any

import grpc
import httpx
import pytest
from loguru import logger

from ia_engine.contracts import ai_engine_pb2 as pb
from ia_engine.contracts import ai_engine_pb2_grpc as pbg
from ia_engine.domain.models import LlmProviderSpec
from ia_engine.llm.provider_factory import build_chat_model
from ia_engine.servicer import IaEngineServicer
from tests.conftest import FakeConfigCache, runtime_config
from tests.unit.test_sugerir_escrita import FakeLlm

SEGREDO = "o orçamento do hospital ficou pronto"


@asynccontextmanager
async def _stub(llm: Any, **config: str) -> AsyncIterator[pbg.IaEngineServiceStub]:
    servicer = IaEngineServicer(
        chat_model_factory=llm,
        config_cache=FakeConfigCache(  # type: ignore[arg-type]
            runtime_config(
                **{"sugestao_escrita_model": "gemini-3.5-flash-lite", **config}
            )
        ),
    )
    server = grpc.aio.server()
    pbg.add_IaEngineServiceServicer_to_server(servicer, server)
    porta = server.add_insecure_port("127.0.0.1:0")
    await server.start()
    try:
        async with grpc.aio.insecure_channel(f"127.0.0.1:{porta}") as canal:
            yield pbg.IaEngineServiceStub(canal)
    finally:
        await server.stop(None)


@pytest.fixture
def log() -> Any:
    linhas: list[str] = []
    ident = logger.add(lambda m: linhas.append(f"{m}{m.record['extra']}"))
    yield linhas
    logger.remove(ident)


def _pedido(texto: str = SEGREDO) -> pb.SugerirEscritaIaRequest:
    return pb.SugerirEscritaIaRequest(tenant_id="t1", texto=texto)


async def test_sugestao_volta_com_tokens_e_usa_o_modelo_proprio(
    log: list[str],
) -> None:
    llm = FakeLlm(lambda t: t.replace("o orçamento", "O orçamento") + ".")
    async with _stub(llm) as stub:
        resposta = await stub.SugerirEscrita(_pedido())

    assert resposta.sugestao == "O orçamento do hospital ficou pronto."
    assert resposta.mudou
    assert not resposta.descartada
    assert (resposta.tokens_entrada, resposta.tokens_saida) == (300, 20)
    assert llm.specs[0].model == "gemini-3.5-flash-lite"
    assert any("SugerirEscrita" in linha for linha in log)
    assert not any("hospital" in linha for linha in log)


def _falhar(_texto: str) -> Any:
    raise ValueError(f"eco do provedor: {SEGREDO}")


@pytest.mark.parametrize(
    ("resposta", "texto", "codigo"),
    [
        (_falhar, SEGREDO, grpc.StatusCode.INTERNAL),
        (lambda t: t, "   ", grpc.StatusCode.INVALID_ARGUMENT),
    ],
)
async def test_falha_nao_vaza_o_texto(
    log: list[str],
    resposta: Callable[[str], Any],
    texto: str,
    codigo: grpc.StatusCode,
) -> None:
    async with _stub(FakeLlm(resposta)) as stub:
        with pytest.raises(grpc.aio.AioRpcError) as erro:
            await stub.SugerirEscrita(_pedido(texto))

    assert erro.value.code() == codigo
    assert "hospital" not in str(erro.value.details())
    assert not any("hospital" in linha for linha in log)


async def test_maritaca_com_o_cliente_real_e_a_rede_simulada(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Confere endereço, chave e corpo que sairiam para a Maritaca."""
    pedidos: list[httpx.Request] = []

    def responder(pedido: httpx.Request) -> httpx.Response:
        pedidos.append(pedido)
        return httpx.Response(
            200,
            json={
                "id": "resp_1",
                "object": "response",
                "created_at": 0,
                "status": "completed",
                "model": "S5-br-sp",
                "parallel_tool_calls": True,
                "tool_choice": "auto",
                "tools": [],
                "output": [
                    {
                        "type": "message",
                        "id": "msg_1",
                        "role": "assistant",
                        "status": "completed",
                        "content": [
                            {
                                "type": "output_text",
                                "annotations": [],
                                "text": json.dumps(
                                    {"texto": "O orçamento do hospital ficou pronto."}
                                ),
                            }
                        ],
                    }
                ],
                "usage": {
                    "input_tokens": 300,
                    "output_tokens": 20,
                    "total_tokens": 320,
                    "input_tokens_details": {"cached_tokens": 0},
                    "output_tokens_details": {"reasoning_tokens": 0},
                },
            },
        )

    def fabrica(spec: LlmProviderSpec) -> Any:
        modelo: Any = build_chat_model(spec)
        monkeypatch.setattr(
            modelo.root_async_client,
            "_client",
            httpx.AsyncClient(transport=httpx.MockTransport(responder)),
        )
        return modelo

    config = {
        "sugestao_escrita_llm_class": "ChatMaritaca",
        "sugestao_escrita_model": "S5-br-sp",
    }
    async with _stub(fabrica, **config, maritaca_api_key="chave-falsa") as stub:
        resposta = await stub.SugerirEscrita(_pedido())

    assert resposta.sugestao == "O orçamento do hospital ficou pronto."
    assert (resposta.tokens_entrada, resposta.tokens_saida) == (300, 20)
    (pedido,) = pedidos
    assert str(pedido.url) == "https://chat.maritaca.ai/api/responses"
    assert pedido.headers["authorization"] == "Bearer chave-falsa"
    corpo = json.loads(pedido.content)
    assert corpo["model"] == "S5-br-sp"
    assert corpo["reasoning"] == {"effort": "none"}
    assert corpo["text"]["format"]["type"] == "json_schema"
    assert corpo["max_output_tokens"] > 0

    # Sem a chave: falha antes da rede, e a sugestão apenas não aparece.
    async with _stub(fabrica, **config) as stub:
        with pytest.raises(grpc.aio.AioRpcError):
            await stub.SugerirEscrita(_pedido())
    assert len(pedidos) == 1
