"""Constrói um chat model LangChain a partir de `LlmProviderSpec`.

A `api_key` chega por request e é passada direto ao construtor do provedor —
nunca é logada nem persistida.
"""

from __future__ import annotations

from dataclasses import replace
from typing import TYPE_CHECKING, Any

from langchain.chat_models import init_chat_model

from ia_engine.domain.models import LlmProviderSpec
from ia_engine.llm.errors import ProviderConfigException

if TYPE_CHECKING:
    from langchain_core.language_models.chat_models import BaseChatModel


# API compatível com a da OpenAI (docs.maritaca.ai/pt/api/openai-compatibilidade).
_MARITACA_PROVIDER = "maritaca"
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


def build_chat_model(spec: LlmProviderSpec) -> BaseChatModel:
    """Instancia o chat model do provedor informado no request.

    Raises:
        ProviderConfigException: `provider`/`model` vazios ou falha na
            inicialização (mensagem sanitizada, sem detalhes do provedor).
    """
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

    try:
        return init_chat_model(model, model_provider=integracao, **kwargs)
    except Exception as exc:
        # Não propaga detalhes do provedor (podem conter fragmentos sensíveis).
        raise ProviderConfigException(
            f"falha ao inicializar chat model provider='{provider}' "
            f"model='{model}'"
        ) from exc
