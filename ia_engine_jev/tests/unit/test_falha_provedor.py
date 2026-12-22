"""Tradução das falhas HTTP dos provedores de IA."""

from __future__ import annotations

import httpx
import pytest
from openai import APIConnectionError
from py_return_success_or_error import ErrorGeneric

from ia_engine_jev.domain.errors import ProviderConfigError, ProviderIndisponivelError
from ia_engine_jev.llm.falha_provedor import status_http, traduzir_falha
from ia_engine_jev.servicer import _mensagem_para_log


class _FalhaOpenAi(Exception):
    def __init__(self, status_code: int) -> None:
        super().__init__("detalhe do provedor")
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
