"""Medição do consumo: tokens de chat e de embedding e segundos de áudio."""

from types import SimpleNamespace
from typing import Any

import pytest
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage

from ia_engine_jev import telemetry
from ia_engine_jev.domain.models import LlmProviderSpec
from ia_engine_jev.llm.consumo import ContadorDeTokens, registrar_embedding
from ia_engine_jev.llm.provider_factory import build_chat_model
from ia_engine_jev.shared.duracao_audio import segundos_do_audio


class _Contador:
    def __init__(self) -> None:
        self.chamadas: list[tuple[float, dict[str, str]]] = []

    def add(self, valor: float, rotulos: dict[str, str]) -> None:
        self.chamadas.append((valor, rotulos))


@pytest.fixture
def tokens(monkeypatch: pytest.MonkeyPatch) -> _Contador:
    contador = _Contador()
    monkeypatch.setattr(telemetry, "_metricas", SimpleNamespace(tokens=contador))
    return contador


def _rotulos(direcao: str, modelo: str = "m", provedor: str = "groq") -> dict[str, str]:
    return {
        "rpc": "fora_de_rpc",
        "provedor": provedor,
        "modelo": modelo,
        "direcao": direcao,
    }


@pytest.mark.asyncio
async def test_chat_conta_tokens_por_provedor_e_direcao(tokens: _Contador):
    resposta = AIMessage(
        "oi",
        usage_metadata={"input_tokens": 30, "output_tokens": 4, "total_tokens": 34},
    )
    chat = GenericFakeChatModel(
        messages=iter([resposta]), callbacks=[ContadorDeTokens("groq", "m")]
    )
    await chat.ainvoke("oi")
    assert tokens.chamadas == [(30, _rotulos("entrada")), (4, _rotulos("saida"))]


def test_todo_chat_da_fabrica_leva_o_contador():
    chat: Any = build_chat_model(LlmProviderSpec("groq", "m", "chave-falsa"))
    assert any(isinstance(c, ContadorDeTokens) for c in chat.callbacks)


def test_embedding_estima_para_mais(tokens: _Contador):
    registrar_embedding(LlmProviderSpec("openai", "emb", "k"), ["abcd", "abc"])
    assert tokens.chamadas == [(3, _rotulos("entrada", "emb", "openai"))]


def _pagina(amostras: int) -> bytes:
    return b"OggS\x00\x00" + amostras.to_bytes(8, "little") + b"\x00" * 14


def test_duracao_vem_do_ogg_ou_e_estimada():
    ogg = _pagina(0) + b"OpusHead" + b"\x01" * 50 + _pagina(48_000 * 7)
    assert segundos_do_audio(ogg) == 7
    assert segundos_do_audio(b"\x01" * 4_000) == 2
    # Página final sem relógio: estima pelo tamanho.
    quebrado = _pagina(0) + b"OpusHead" + _pagina(2**64 - 1)
    assert segundos_do_audio(quebrado) == len(quebrado) / 2_000
