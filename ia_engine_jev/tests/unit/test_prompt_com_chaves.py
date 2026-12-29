"""Chaves no texto da empresa não quebram o prompt; o aquecimento não derruba."""

from typing import Any

import pytest
from langchain_core.runnables import RunnableLambda

from ia_engine_jev.domain.models import AnaliseAvaliacao, LlmProviderSpec, RespostaBot
from ia_engine_jev.features.analyse.datasources.analyse_datasource import (
    AnalyseDataSource,
)
from ia_engine_jev.features.analyse.domain.parameters import AnalyseParameters
from ia_engine_jev.features.responder.datasources.responder_datasource import (
    ResponderDataSource,
)
from ia_engine_jev.features.responder.domain.parameters import ResponderParameters
from ia_engine_jev.features.sentimento.datasources.sentimento_datasource import (
    SentimentoDataSource,
)
from ia_engine_jev.features.sentimento.domain.parameters import SentimentoParameters
from ia_engine_jev.llm import aquecimento

SPEC = LlmProviderSpec(provider="groq", model="m", api_key="k")
COM_CHAVES = 'Responda em JSON: {"intent": []} e use {nome}'


class _Modelo:
    def __init__(self, resposta: Any) -> None:
        self.recebido = ""
        self._resposta = resposta

    def with_structured_output(self, _schema: Any) -> Any:
        def responder(prompt: Any) -> Any:
            self.recebido = prompt.to_string()
            return self._resposta

        return RunnableLambda(responder)


@pytest.mark.asyncio
async def test_prompt_da_analise_e_do_sentimento_aceitam_chaves():
    modelo = _Modelo(AnaliseAvaliacao(nota=5, sentimento="positivo"))
    fabrica: Any = lambda _spec: modelo  # noqa: E731
    await AnalyseDataSource(chat_model_factory=fabrica)(
        AnalyseParameters(
            mensagem="oi",
            historico=(),
            valid_intent_types="",
            valid_entity_types=("produto",),
            llm=SPEC,
            prompts={"PROMPT_SYSTEM_ANALISE_PREVIA_MENSAGEM": COM_CHAVES},
        )
    )
    assert COM_CHAVES in modelo.recebido
    await SentimentoDataSource(chat_model_factory=fabrica)(
        SentimentoParameters(
            historico=(("human", "5"),),
            llm=SPEC,
            prompts={"PROMPT_SENTIMENTO_SYSTEM": COM_CHAVES},
        )
    )
    assert COM_CHAVES in modelo.recebido


@pytest.mark.asyncio
async def test_trecho_da_base_com_chaves_nao_perde_a_resposta():
    modelo = _Modelo(RespostaBot(resposta_texto="oi", confianca=0.9))
    fabrica: Any = lambda _spec: modelo  # noqa: E731

    def sem_embedding(_spec: LlmProviderSpec) -> Any:
        raise RuntimeError("fora")

    dados = await ResponderDataSource(
        chat_model_factory=fabrica, embeddings_factory=sem_embedding
    )(
        ResponderParameters(
            mensagem="oi",
            historico=(),
            fluxos_disponiveis=(),
            dados_empresa="",
            persona_bot="",
            bot_agent_name="",
            msg_transferencia="",
            msg_sem_info="",
            dados_treinamento=COM_CHAVES,
            similarity_threshold=0.0,
            llm=SPEC,
            embeddings_provider=SPEC,
        )
    )
    assert dados.resposta.resposta_texto == "oi"
    assert COM_CHAVES in modelo.recebido


def test_aquecimento_constroi_os_clientes_e_tolera_falha(
    monkeypatch: pytest.MonkeyPatch,
):
    aquecimento.aquecer()
    pedidos: list[str] = []

    def falha(spec: LlmProviderSpec) -> Any:
        pedidos.append(spec.provider)
        raise RuntimeError("sdk ausente")

    monkeypatch.setattr(aquecimento, "build_chat_model", falha)
    aquecimento.aquecer()
    assert pedidos == ["maritaca", "google_genai"]
