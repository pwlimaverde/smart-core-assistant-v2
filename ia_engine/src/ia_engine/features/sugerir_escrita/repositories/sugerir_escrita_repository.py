"""Repositório da feature SugerirEscrita: exceção técnica → erro de domínio."""

from __future__ import annotations

from py_return_success_or_error import ErrorGeneric, RepositoryBase

from ia_engine.domain.errors import ProviderConfigError, ProviderIndisponivelError
from ia_engine.features.sugerir_escrita.domain.errors import SugerirEscritaError
from ia_engine.features.sugerir_escrita.domain.models import RespostaDoLlm
from ia_engine.features.sugerir_escrita.domain.parameters import (
    SugerirEscritaParameters,
)
from ia_engine.llm.errors import ProviderConfigException
from ia_engine.llm.falha_provedor import traduzir_falha


class SugerirEscritaRepository(
    RepositoryBase[RespostaDoLlm, SugerirEscritaParameters, SugerirEscritaError]
):
    """Traduz as falhas técnicas do datasource para a união fechada."""

    def map_error(
        self, exception: Exception, parameters: SugerirEscritaParameters
    ) -> SugerirEscritaError:
        match exception:
            case ProviderConfigException():
                return ProviderConfigError(message=str(exception))
            case TimeoutError():
                return ProviderIndisponivelError(
                    message="provedor de IA não respondeu a tempo"
                )
        erro = traduzir_falha(exception)
        if isinstance(erro, ErrorGeneric):
            # Só o tipo e o status: o resto pode ecoar o texto do atendente.
            return ErrorGeneric(message=erro.message.split(":", 1)[0])
        return erro
