"""O que o provedor recebe no resumo de áudio, no sentimento e no score."""

from typing import Any

import pytest
from langchain_core.runnables import RunnableLambda

from ia_engine_jev.domain.models import AnaliseAvaliacao, LlmProviderSpec
from ia_engine_jev.features.sentimento.datasources.sentimento_datasource import (
    SentimentoDataSource,
)
from ia_engine_jev.features.sentimento.domain.parameters import SentimentoParameters
from ia_engine_jev.features.transcribe.datasources.transcribe_datasource import (
    _summarize,
)
from ia_engine_jev.shared.mascara import mascarar

SPEC = LlmProviderSpec(provider="groq", model="m", api_key="k")
FALA = "Sou 529.982.247-25, zap (85) 90000-0000, e-mail ana@exemplo.com"
PESSOAIS = ("529.982", "90000", "ana@")


@pytest.mark.asyncio
async def test_resumo_nao_envia_dado_pessoal_e_o_devolve_ao_texto():
    recebidos: list[str] = []

    class _Modelo:
        async def ainvoke(self, prompt: str) -> Any:
            recebidos.append(prompt)
            return "Cliente deixou o contato [REF2]."

    resumo = await _summarize(FALA, _Modelo())  # type: ignore[arg-type]
    assert resumo == "Cliente deixou o contato (85) 90000-0000."
    assert not any(p in recebidos[0] for p in PESSOAIS)


@pytest.mark.asyncio
async def test_sentimento_nao_envia_dado_pessoal_e_o_devolve_ao_feedback():
    recebidos: list[str] = []

    class _Modelo:
        def with_structured_output(self, _schema: Any) -> Any:
            def responder(prompt: Any) -> AnaliseAvaliacao:
                recebidos.append(prompt.to_string())
                return AnaliseAvaliacao(
                    nota=5, sentimento="positivo", feedback="ótimo, ligue [REF2]"
                )

            return RunnableLambda(responder)

    datasource = SentimentoDataSource(
        chat_model_factory=lambda _spec: _Modelo()  # type: ignore[arg-type,return-value]
    )
    analise = await datasource(
        SentimentoParameters(historico=(("human", FALA),), llm=SPEC)
    )
    assert analise.feedback == "ótimo, ligue (85) 90000-0000"
    assert not any(p in recebidos[0] for p in PESSOAIS)


def test_marcador_inventado_pelo_modelo_nao_quebra():
    assert mascarar("oi").restaurar("veja [REF9] e [REF0]") == "veja [REF9] e [REF0]"
