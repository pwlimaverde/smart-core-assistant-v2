"""União fechada de erros da feature SugerirEscrita."""

from __future__ import annotations

from py_return_success_or_error import ErrorGeneric

from ia_engine.domain.errors import (
    ProviderConfigError,
    ProviderIndisponivelError,
    ProviderSemCreditoError,
)

type SugerirEscritaError = (
    ProviderConfigError
    | ProviderIndisponivelError
    | ProviderSemCreditoError
    | ErrorGeneric
)
