"""União fechada de erros da feature Sentimento."""

from __future__ import annotations

from py_return_success_or_error import ErrorGeneric

from ia_engine_jev.domain.errors import (
    LlmRespostaInvalidaError,
    ProviderConfigError,
    ProviderIndisponivelError,
    ProviderSemCreditoError,
)

type SentimentoError = (
    ProviderConfigError
    | ProviderIndisponivelError
    | ProviderSemCreditoError
    | LlmRespostaInvalidaError
    | ErrorGeneric
)
