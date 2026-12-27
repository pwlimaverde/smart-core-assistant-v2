"""Testes do datasource da feature Responder (`responder_datasource.py`).

Cobre a montagem do prompt (`_formatar_campos`, funções puras) e os dois
ramos de conversão do output do LLM (`RespostaBot` bruto vs. `dict`), além
do tipo inesperado que vira `LlmOutputInesperadoException` — mock só na
fronteira externa (o chat model / embeddings, nunca a lógica de domínio).
"""

from __future__ import annotations

from typing import Any

import pytest
from langchain_core.runnables import Runnable, RunnableLambda

from ia_engine.domain.models import LlmProviderSpec, RespostaBot
from ia_engine.features.responder.datasources.responder_datasource import (
    _BLOCO_DOCUMENTO,
    _BLOCO_ENDERECO,
    ResponderDataSource,
    _formatar_campos,
)
from ia_engine.features.responder.domain.parameters import (
    CampoColetado,
    CampoPendente,
    ResponderParameters,
)
from ia_engine.llm.errors import (
    LlmOutputInesperadoException,
    ProviderConfigException,
)

SPEC = LlmProviderSpec(provider="openai", model="gpt-4o-mini")


# ------------------------------------------------------- _formatar_campos
def test_formatar_campos_vazio_retorna_string_vazia():
    assert _formatar_campos((), ()) == ""


def test_formatar_campos_coletados_usa_nome_ou_slug():
    coletados = (CampoColetado(slug="email", nome="", valor="a@b.com"),)
    texto = _formatar_campos(coletados, ())
    assert "CAMPOS COLETADOS" in texto
    assert "**email**: a@b.com" in texto


def test_formatar_campos_pendentes_com_hint():
    pendentes = (
        CampoPendente(
            slug="tel",
            nome="Telefone",
            descricao="número de contato",
            hint="DDD+número",
        ),
    )
    texto = _formatar_campos((), pendentes)
    assert "CAMPOS PENDENTES" in texto
    assert "**Telefone**: número de contato [DDD+número]" in texto
    assert "colete esses dados" in texto


def test_prompt_pede_frase_que_sustente_o_valor():
    # V3: a frase tem de trazer o valor (o dia da data, a opção da lista), não
    # um trecho qualquer. O servidor descarta o resto; o prompt avisa a LLM.
    texto = _formatar_campos(
        (), (CampoPendente(slug="prazo", nome="Prazo", descricao="", hint=""),)
    )
    assert "tem de trazer o próprio valor" in texto
    assert "Em data, o dia como o cliente disse" in texto
    assert "em lista, o nome da opção que ele citou" in texto


def test_formatar_campos_pendentes_sem_hint_nao_anexa_colchetes():
    pendentes = (
        CampoPendente(slug="nome", nome="", descricao="nome completo", hint=""),
    )
    texto = _formatar_campos((), pendentes)
    assert "**nome**: nome completo" in texto
    assert "[" not in texto


# ------------------------------------------------------------- datasource
class _StructuredOutputChat:
    """Fake mínimo: só implementa `with_structured_output`."""

    def __init__(self, value: Any) -> None:
        self._value = value

    def with_structured_output(
        self, _schema: Any, **_kwargs: Any
    ) -> Runnable[Any, Any]:
        return RunnableLambda(lambda _input: self._value)


class _FakeEmbeddings:
    async def aembed_query(self, text: str) -> list[float]:
        return [float(len(text)), 0.5]


def _params(**overrides: Any) -> ResponderParameters:
    base = dict(
        mensagem="Olá",
        historico=(),
        fluxos_disponiveis=(),
        dados_empresa="Empresa X",
        dados_treinamento="",
        similarity_threshold=0.5,
        llm=SPEC,
        embeddings_provider=SPEC,
    )
    base.update(overrides)
    return ResponderParameters(**base)  # type: ignore[arg-type]


@pytest.mark.asyncio
async def test_datasource_aceita_dict_bruto_do_llm():
    datasource = ResponderDataSource(
        chat_model_factory=lambda _spec: _StructuredOutputChat(
            {"resposta_texto": "Oi!", "acao_transferencia": None, "confianca": 0.6}
        ),
        embeddings_factory=lambda _spec: _FakeEmbeddings(),
    )
    data = await datasource(_params())
    assert isinstance(data.resposta, RespostaBot)
    assert data.resposta.resposta_texto == "Oi!"


@pytest.mark.asyncio
async def test_datasource_tipo_inesperado_leva_a_llm_output_inesperado_exception():
    datasource = ResponderDataSource(
        chat_model_factory=lambda _spec: _StructuredOutputChat(42),
        embeddings_factory=lambda _spec: _FakeEmbeddings(),
    )
    with pytest.raises(LlmOutputInesperadoException):
        await datasource(_params())


@pytest.mark.asyncio
async def test_datasource_calcula_vetor_de_treinamento_quando_presente():
    """Com `dados_treinamento` preenchido, o vetor de treinamento é
    calculado (embedding extra) — cobre o ramo positivo do `if`."""
    datasource = ResponderDataSource(
        chat_model_factory=lambda _spec: _StructuredOutputChat(
            RespostaBot(resposta_texto="Ok", acao_transferencia=None, confianca=0.8)
        ),
        embeddings_factory=lambda _spec: _FakeEmbeddings(),
    )
    data = await datasource(_params(dados_treinamento="Horário: 8h-18h"))
    assert data.training_vec is not None


def test_bloco_de_endereco_lista_os_slugs_do_cliente():
    for slug in (
        "cliente.logradouro",
        "cliente.numero",
        "cliente.complemento",
        "cliente.bairro",
        "cliente.cidade",
        "cliente.uf",
    ):
        assert slug in _BLOCO_ENDERECO
    assert "CEP" in _BLOCO_ENDERECO  # o CEP fica de fora deste bloco


def test_bloco_de_documento_nao_devolve_cpf_com_digitos_errados():
    assert "11 ou 14 dígitos" in _BLOCO_DOCUMENTO
    assert "não o devolva" in _BLOCO_DOCUMENTO
    # C0 (plano 44): o CNPJ alfanumérico não pode ser recusado pela IA.
    assert "LETRAS" in _BLOCO_DOCUMENTO


def test_campo_extraido_sem_frase_de_origem_fica_vazio_por_padrao():
    # V3: a frase do cliente é o que autoriza a gravação. Sem ela o campo
    # chega vazio, e o servidor descarta.
    from ia_engine.domain.models import CampoExtraidoItem

    campo = CampoExtraidoItem(slug="cliente.cidade", valor="Recife")
    assert campo.frase_origem == ""


class _EmbeddingsForaDoAr:
    async def aembed_query(self, _text: str) -> list[float]:
        raise RuntimeError("provedor fora do ar")


@pytest.mark.asyncio
@pytest.mark.parametrize("falha_na", ["fabrica", "chamada"])
async def test_falha_do_embedding_nao_perde_a_resposta(falha_na: str):
    def fabrica(_spec: LlmProviderSpec) -> Any:
        if falha_na == "fabrica":
            raise ProviderConfigException("model de embeddings não informado")
        return _EmbeddingsForaDoAr()

    datasource = ResponderDataSource(
        chat_model_factory=lambda _spec: _StructuredOutputChat(
            {"resposta_texto": "Oi!", "acao_transferencia": None, "confianca": 0.6}
        ),
        embeddings_factory=fabrica,
    )
    data = await datasource(_params(dados_treinamento="base"))
    assert data.resposta.resposta_texto == "Oi!"
    assert (data.message_vec, data.response_vec, data.training_vec) == (None,) * 3
