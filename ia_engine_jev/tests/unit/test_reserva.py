"""Reserva do provedor de texto (`llm/reserva.py`)."""

from __future__ import annotations

import asyncio
from dataclasses import replace
from typing import Any

import pytest
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage
from langchain_core.outputs import ChatGeneration, ChatResult
from langchain_core.runnables import Runnable, RunnableLambda

from ia_engine_jev import telemetry
from ia_engine_jev.domain.models import LlmProviderSpec
from ia_engine_jev.llm.errors import ProviderConfigException
from ia_engine_jev.llm.observador import ContadorDeFalhas
from ia_engine_jev.llm.provider_factory import build_chat_model
from ia_engine_jev.llm.reserva import ChatComReserva

MARITACA = LlmProviderSpec("maritaca", "S5-br-sp", "chave-falsa")
GEMINI = LlmProviderSpec("google_genai", "gemini-2.5-flash-lite", "chave-falsa")


class _Chat(GenericFakeChatModel):
    """Responde `texto`; com `erro`, falha; com `atraso`, demora."""

    texto: str = ""
    erro: Any = None
    atraso: float = 0.0
    chamadas: int = 0

    async def _agir(self) -> str:
        self.chamadas += 1
        await asyncio.sleep(self.atraso)
        if self.erro is not None:
            raise self.erro
        return self.texto

    async def _agenerate(self, *_args: Any, **_kwargs: Any) -> ChatResult:
        mensagem = AIMessage(await self._agir())
        return ChatResult(generations=[ChatGeneration(message=mensagem)])

    def with_structured_output(  # type: ignore[override]
        self, _schema: Any, **_kwargs: Any
    ) -> Runnable[Any, Any]:
        async def chamar(_entrada: Any) -> Any:
            return {"texto": await self._agir()}

        return RunnableLambda(chamar)


def _chat(**campos: Any) -> _Chat:
    return _Chat(messages=iter(()), **campos)


def _par(principal: _Chat, reserva: _Chat) -> ChatComReserva:
    return ChatComReserva(
        principal=principal,
        reserva=reserva,
        nome_principal="maritaca",
        nome_reserva="google_genai",
        prazo_s=0.05,
    )


async def test_principal_responde_e_a_reserva_nao_e_chamada():
    principal, reserva = _chat(texto="principal"), _chat(texto="reserva")
    saida = await _par(principal, reserva).ainvoke("oi")
    assert saida.content == "principal"
    assert reserva.chamadas == 0


@pytest.mark.parametrize(
    "falha", [{"erro": RuntimeError("fora do ar")}, {"atraso": 5.0}]
)
async def test_falha_ou_demora_do_principal_aciona_a_reserva(falha: dict[str, Any]):
    principal, reserva = _chat(**falha), _chat(texto="reserva")
    chat = _par(principal, reserva)
    assert (await chat.ainvoke("oi")).content == "reserva"
    assert await chat.with_structured_output(dict).ainvoke("oi") == {"texto": "reserva"}
    assert (principal.chamadas, reserva.chamadas) == (2, 2)


async def test_saida_estruturada_do_principal_dispensa_a_reserva():
    reserva = _chat(texto="reserva")
    chat = _par(_chat(texto="principal"), reserva)
    assert await chat.with_structured_output(dict).ainvoke("oi") == {
        "texto": "principal"
    }
    assert reserva.chamadas == 0


async def test_a_reserva_tambem_tem_prazo():
    chat = _par(_chat(erro=RuntimeError("a")), _chat(texto="tarde", atraso=5))
    chat.prazo_da_reserva_s = 0.02
    with pytest.raises(TimeoutError):
        await chat.ainvoke("oi")
    with pytest.raises(TimeoutError):
        await chat.with_structured_output(dict).ainvoke("oi")


async def test_as_duas_falhando_sobe_o_erro_da_reserva():
    chat = _par(_chat(erro=RuntimeError("a")), _chat(erro=ValueError("b")))
    with pytest.raises(ValueError, match="b"):
        await chat.ainvoke("oi")


def test_so_a_chamada_assincrona_existe():
    with pytest.raises(NotImplementedError):
        _par(_chat(), _chat()).invoke("oi")


def test_fabrica_monta_o_par_sem_repeticao_nos_sdks():
    chat = build_chat_model(replace(MARITACA, reserva=GEMINI))
    assert isinstance(chat, ChatComReserva)
    assert (chat.nome_principal, chat.nome_reserva) == ("maritaca", "google_genai")
    assert chat.principal.max_retries == 0  # type: ignore[attr-defined]
    assert chat.reserva.max_retries == 1  # type: ignore[attr-defined]


def test_principal_sem_chave_cai_na_reserva():
    chat = build_chat_model(LlmProviderSpec("maritaca", "S5-br-sp", "", reserva=GEMINI))
    assert type(chat).__name__ == "ChatGoogleGenerativeAI"


def test_reserva_mal_configurada_nao_derruba_o_principal():
    quebrada = LlmProviderSpec("nao-existe", "x", "chave-falsa")
    chat = build_chat_model(
        LlmProviderSpec("maritaca", "S5-br-sp", "chave-falsa", reserva=quebrada)
    )
    assert type(chat).__name__ == "ChatOpenAI"
    with pytest.raises(ProviderConfigException):
        build_chat_model(LlmProviderSpec("maritaca", "", "", reserva=quebrada))


# ------------------------------------------------- contador de falhas
class _SemCredito(Exception):
    status_code = 402


class _Contador:
    def __init__(self) -> None:
        self.vistos: list[tuple[str, str]] = []

    def add(self, _valor: int, rotulos: dict[str, str]) -> None:
        self.vistos.append((rotulos["provedor"], rotulos["motivo"]))


async def test_falha_coberta_pela_reserva_tambem_e_contada(
    monkeypatch: pytest.MonkeyPatch,
):
    contador = _Contador()
    monkeypatch.setattr(telemetry, "_falhas_do_provedor", contador)
    principal = _chat(erro=_SemCredito(), callbacks=[ContadorDeFalhas("maritaca")])
    reserva = _chat(texto="ok", callbacks=[ContadorDeFalhas("google_genai")])
    assert (await _par(principal, reserva).ainvoke("oi")).content == "ok"
    assert contador.vistos == [("maritaca", "sem_credito")]


async def test_principal_lento_conta_como_tempo_esgotado(
    monkeypatch: pytest.MonkeyPatch,
):
    contador = _Contador()
    monkeypatch.setattr(telemetry, "_falhas_do_provedor", contador)
    principal = _chat(atraso=5.0, callbacks=[ContadorDeFalhas("maritaca")])
    await _par(principal, _chat(texto="ok")).ainvoke("oi")
    assert contador.vistos == [("maritaca", "tempo_esgotado")]


def test_fabrica_prende_o_contador_ao_modelo():
    chat = build_chat_model(GEMINI)
    assert isinstance(chat.callbacks, list)
    assert isinstance(chat.callbacks[0], ContadorDeFalhas)


# --------------------------------------- outro modelo da mesma conta (visão)
class _Falha(Exception):
    def __init__(self, status_code: int) -> None:
        super().__init__("x")
        self.status_code = status_code


@pytest.mark.parametrize("status", [401, 402, 403])
@pytest.mark.parametrize("estruturado", [True, False])
async def test_conta_recusada_nao_gasta_a_reserva_do_mesmo_provedor(
    status: int, estruturado: bool
):
    reserva = _chat(texto="reserva")
    par = _par(_chat(erro=_Falha(status)), reserva)
    par.nome_principal = par.nome_reserva = "google_genai"
    alvo: Any = par.with_structured_output(dict) if estruturado else par
    with pytest.raises(_Falha):
        await alvo.ainvoke("oi")
    assert reserva.chamadas == 0


@pytest.mark.parametrize("status", [429, 503])
async def test_modelo_fora_do_ar_usa_outro_modelo_da_mesma_conta(status: int):
    par = _par(_chat(erro=_Falha(status)), _chat(texto="reserva"))
    par.nome_principal = par.nome_reserva = "google_genai"
    saida = await par.with_structured_output(dict).ainvoke("oi")
    assert saida == {"texto": "reserva"}


async def test_sem_credito_no_principal_usa_a_reserva_de_outra_conta():
    par = _par(_chat(erro=_Falha(402)), _chat(texto="reserva"))
    assert (await par.ainvoke("oi")).content == "reserva"


def test_prazo_da_especificacao_chega_a_reserva():
    chat = build_chat_model(
        replace(
            GEMINI,
            reserva=replace(GEMINI, model="gemini-3.5-flash-lite", prazo_s=20.0),
            prazo_s=25.0,
        )
    )
    assert isinstance(chat, ChatComReserva)
    assert (chat.prazo_s, chat.prazo_da_reserva_s) == (25.0, 20.0)


@pytest.mark.parametrize("estruturado", [True, False])
async def test_reserva_lenta_tambem_tem_teto(estruturado: bool):
    par = _par(_chat(erro=_Falha(503)), _chat(atraso=5.0))
    par.prazo_da_reserva_s = 0.05
    alvo: Any = par.with_structured_output(dict) if estruturado else par
    with pytest.raises(TimeoutError):
        await alvo.ainvoke("oi")
