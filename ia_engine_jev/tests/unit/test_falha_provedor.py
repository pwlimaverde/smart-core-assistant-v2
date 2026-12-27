"""Tradução das falhas HTTP dos provedores de IA."""

from __future__ import annotations

import httpx
import pytest
from openai import APIConnectionError
from py_return_success_or_error import ErrorGeneric

from ia_engine_jev import telemetry
from ia_engine_jev.domain.errors import (
    ProviderConfigError,
    ProviderIndisponivelError,
    ProviderSemCreditoError,
)
from ia_engine_jev.llm.falha_provedor import (
    contando_falhas,
    motivo_da_falha,
    status_http,
    traduzir_falha,
)
from ia_engine_jev.servicer import _mensagem_para_log


class _FalhaOpenAi(Exception):
    def __init__(self, status_code: int, texto: str = "detalhe do provedor") -> None:
        super().__init__(texto)
        self.status_code = status_code


class _FalhaGoogle(Exception):
    def __init__(self, code: int) -> None:
        super().__init__("detalhe do provedor")
        self.code = code


@pytest.mark.parametrize("status", [401, 403])
def test_credencial_recusada_vira_erro_de_configuracao(status: int):
    erro = traduzir_falha(_FalhaOpenAi(status))
    assert isinstance(erro, ProviderConfigError)
    assert "detalhe do provedor" not in erro.message


@pytest.mark.parametrize("status", [408, 429, 500, 503])
def test_cota_e_indisponibilidade_sao_transitorias(status: int):
    erro = traduzir_falha(_FalhaGoogle(status))
    assert isinstance(erro, ProviderIndisponivelError)
    assert "detalhe do provedor" not in erro.message


def test_status_vem_da_causa_quando_o_langchain_embrulha():
    try:
        try:
            raise _FalhaGoogle(429)
        except _FalhaGoogle as causa:
            raise RuntimeError("Error calling model") from causa
    except RuntimeError as exc:
        assert status_http(exc) == 429
        assert isinstance(traduzir_falha(exc), ProviderIndisponivelError)


def test_provedor_inacessivel_e_transitorio():
    exc = APIConnectionError(request=httpx.Request("POST", "https://ia.example"))
    assert isinstance(traduzir_falha(exc), ProviderIndisponivelError)


def test_erro_inesperado_vai_ao_log_sem_a_mensagem_original():
    erro = traduzir_falha(ValueError("resposta: meu CPF é 000"))
    assert isinstance(erro, ErrorGeneric)
    assert _mensagem_para_log(erro) == "ValueError"


def test_status_http_nao_traduzido_continua_no_log():
    erro = traduzir_falha(_FalhaOpenAi(400))
    assert isinstance(erro, ErrorGeneric)
    assert _mensagem_para_log(erro) == "_FalhaOpenAi (HTTP 400)"


@pytest.mark.parametrize(
    "exc",
    [
        _FalhaGoogle(402),
        _FalhaOpenAi(429, "Error code: 429 - {'code': 'insufficient_quota'}"),
        _FalhaOpenAi(429, "Your prepayment credits are depleted"),
        _FalhaOpenAi(429, "Project has exceeded its monthly spending cap."),
    ],
)
def test_conta_sem_credito_nao_e_transitoria(exc: Exception):
    erro = traduzir_falha(exc)
    assert isinstance(erro, ProviderSemCreditoError)
    assert "HTTP" in erro.message
    assert "prepayment" not in erro.message
    assert motivo_da_falha(exc) == "sem_credito"


@pytest.mark.parametrize(
    ("exc", "motivo"),
    [
        (_FalhaOpenAi(401), "credencial"),
        (_FalhaOpenAi(403), "credencial"),
        (_FalhaOpenAi(429), "cota"),
        (_FalhaOpenAi(503), "indisponivel"),
        (_FalhaOpenAi(400), "outro"),
        (TimeoutError(), "tempo_esgotado"),
        (ValueError("x"), "outro"),
    ],
)
def test_motivo_da_falha_tem_vocabulario_fechado(exc: Exception, motivo: str):
    assert motivo_da_falha(exc) == motivo


class _Contador:
    def __init__(self) -> None:
        self.rotulos: list[dict[str, str]] = []

    def add(self, _valor: int, rotulos: dict[str, str]) -> None:
        self.rotulos.append(rotulos)


@pytest.fixture
def contador(monkeypatch: pytest.MonkeyPatch) -> _Contador:
    c = _Contador()
    monkeypatch.setattr(telemetry, "_falhas_do_provedor", c)
    return c


def test_contando_falhas_conta_e_deixa_a_excecao_seguir(contador: _Contador):
    with pytest.raises(_FalhaOpenAi), contando_falhas("OpenAI "):
        raise _FalhaOpenAi(401)
    assert contador.rotulos == [
        {"rpc": "desconhecido", "provedor": "openai", "motivo": "credencial"}
    ]


def test_provedor_fora_da_lista_nao_cria_serie_nova(contador: _Contador):
    telemetry.contar_falha_provedor("texto-livre-da-tela", "cota")
    assert contador.rotulos[0]["provedor"] == "outro"


def test_chave_invalida_no_google_vem_como_400():
    """Medido na API: 400 `INVALID_ARGUMENT` com `API_KEY_INVALID`."""
    exc = _FalhaOpenAi(400, "400 INVALID_ARGUMENT. API key not valid.")
    assert motivo_da_falha(exc) == "credencial"
    assert isinstance(traduzir_falha(exc), ProviderConfigError)
