"""Constrói um chat model LangChain a partir de `LlmProviderSpec`.

A `api_key` chega por request e é passada direto ao construtor do provedor —
nunca é logada nem persistida.
"""

from __future__ import annotations

from dataclasses import replace
from typing import TYPE_CHECKING, Any

from langchain.chat_models import init_chat_model
from loguru import logger

from ia_engine.domain.models import LlmProviderSpec
from ia_engine.llm.consumo import ContadorDeTokens
from ia_engine.llm.errors import ProviderConfigException
from ia_engine.llm.observador import ContadorDeFalhas
from ia_engine.llm.reserva import (
    PRAZO_DA_RESERVA_S,
    PRAZO_DO_PRINCIPAL_S,
    ChatComReserva,
)
from ia_engine.telemetry import contar_reserva_llm

if TYPE_CHECKING:
    from langchain_core.language_models.chat_models import BaseChatModel


# API compatível com a da OpenAI (docs.maritaca.ai/pt/api/openai-compatibilidade).
_MARITACA_PROVIDER = "maritaca"
_GOOGLE_PROVIDER = "google_genai"
_MARITACA_BASE_URL = "https://chat.maritaca.ai/api"


# Coerção leve dos `extra_params` (string no proto) para tipos usuais.
def _coerce(value: str) -> Any:
    low = value.strip().lower()
    if low in ("true", "false"):
        return low == "true"
    try:
        if "." in value:
            return float(value)
        return int(value)
    except ValueError:
        return value


def _extra_params(spec: LlmProviderSpec) -> dict[str, Any]:
    return {key: _coerce(value) for key, value in spec.extra_params if key}


def spec_interativo(spec: LlmProviderSpec, *, max_tokens: int) -> LlmProviderSpec:
    """Variante para quem espera na tela: uma tentativa, sem raciocínio longo.

    O valor que desliga a repetição muda por SDK: no Google é `1`, porque `0`
    volta ao padrão de 5 tentativas; na OpenAI e na Groq é `0`.
    """
    google = spec.provider == "google_genai"
    extras = [
        ("max_tokens", str(max_tokens)),
        ("max_retries", "1" if google else "0"),
    ]
    if google:
        extras.extend(_raciocinio_minimo(spec.model.lower()))
    return replace(
        spec, temperature=0.0, extra_params=(*spec.extra_params, *extras)
    )


def _raciocinio_minimo(modelo: str) -> tuple[tuple[str, str], ...]:
    """Menor raciocínio aceito por cada geração do Gemini."""
    if "2.5" in modelo:
        # O 2.5 Pro não aceita desligar: o mínimo dele é 128 tokens.
        return (("thinking_budget", "128" if "pro" in modelo else "0"),)
    if any(geracao in modelo for geracao in ("gemini-1", "gemini-2")):
        return ()
    return (("thinking_level", "low" if "pro" in modelo else "minimal"),)


def _kwargs_maritaca(spec: LlmProviderSpec) -> dict[str, Any]:
    """Parâmetros do `ChatOpenAI` para falar com a Maritaca.

    Usa a Responses API: é a que a Maritaca documenta com `max_output_tokens` e
    saída estruturada; em Chat Completions o LangChain manda
    `max_completion_tokens`, que ela não documenta.
    """
    if not spec.api_key.strip():
        # Sem a chave, o SDK usaria a `OPENAI_API_KEY` do ambiente e a
        # entregaria a outro provedor.
        raise ProviderConfigException("chave da Maritaca não cadastrada")
    kwargs: dict[str, Any] = {
        "base_url": _MARITACA_BASE_URL,
        "use_responses_api": True,
    }
    if spec.model.strip().lower().startswith("s5"):
        # O padrão do S5 é o raciocínio máximo: cobrado como saída e demorado
        # demais para quem espera a resposta.
        kwargs["reasoning_effort"] = "none"
    return kwargs


def _uma_tentativa(spec: LlmProviderSpec) -> LlmProviderSpec:
    """Sem repetição dentro do SDK: ela consumiria o prazo do worker.

    O valor que desliga a repetição é `1` no Google, porque `0` volta ao padrão
    dele, e `0` nos demais.
    """
    tentativas = "1" if spec.provider == _GOOGLE_PROVIDER else "0"
    return replace(
        spec,
        reserva=None,
        extra_params=(*spec.extra_params, ("max_retries", tentativas)),
    )


def _com_reserva(spec: LlmProviderSpec, reserva: LlmProviderSpec) -> BaseChatModel:
    """Principal com a reserva pronta para assumir."""
    try:
        segundo = build_chat_model(_uma_tentativa(reserva))
    except ProviderConfigException as exc:
        # Reserva mal configurada não pode derrubar o principal.
        logger.warning(
            "reserva do LLM mal configurada; seguindo sem ela",
            reserva=reserva.provider,
            motivo=str(exc),
        )
        return build_chat_model(replace(spec, reserva=None))
    try:
        primeiro = build_chat_model(_uma_tentativa(spec))
    except ProviderConfigException as exc:
        # Chave ou modelo ausente no principal: a conversa segue na reserva.
        logger.warning(
            "provedor de LLM mal configurado; usando a reserva",
            provider=spec.provider,
            reserva=reserva.provider,
            motivo=str(exc),
        )
        contar_reserva_llm(spec.provider, reserva.provider)
        return segundo
    return ChatComReserva(
        principal=primeiro,
        reserva=segundo,
        nome_principal=spec.provider,
        nome_reserva=reserva.provider,
        prazo_s=spec.prazo_s or PRAZO_DO_PRINCIPAL_S,
        prazo_da_reserva_s=reserva.prazo_s or PRAZO_DA_RESERVA_S,
    )


def build_chat_model(spec: LlmProviderSpec) -> BaseChatModel:
    """Instancia o chat model do provedor informado no request.

    Com `spec.reserva`, devolve um modelo que troca de provedor quando o
    principal falha.

    Raises:
        ProviderConfigException: `provider`/`model` vazios ou falha na
            inicialização (mensagem sanitizada, sem detalhes do provedor).
    """
    if spec.reserva is not None:
        return _com_reserva(spec, spec.reserva)
    provider = (spec.provider or "").strip()
    model = (spec.model or "").strip()
    if not provider:
        raise ProviderConfigException("provider do LLM não informado")
    if not model:
        raise ProviderConfigException("model do LLM não informado")

    kwargs: dict[str, Any] = _extra_params(spec)
    kwargs["temperature"] = spec.temperature
    if spec.api_key:
        kwargs["api_key"] = spec.api_key
    integracao = provider
    if provider == _MARITACA_PROVIDER:
        integracao = "openai"
        kwargs = {**_kwargs_maritaca(spec), **kwargs}
    kwargs["callbacks"] = [
        ContadorDeFalhas(provider),
        ContadorDeTokens(provider, model),
    ]

    try:
        return init_chat_model(model, model_provider=integracao, **kwargs)
    except Exception as exc:
        # Não propaga detalhes do provedor (podem conter fragmentos sensíveis).
        raise ProviderConfigException(
            f"falha ao inicializar chat model provider='{provider}' "
            f"model='{model}'"
        ) from exc
