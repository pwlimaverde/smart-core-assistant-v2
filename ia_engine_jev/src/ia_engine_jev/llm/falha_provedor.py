"""Tradução das falhas HTTP dos provedores de IA para erro de domínio.

Cada SDK (openai/groq, google-genai) tem as próprias exceções, e o LangChain
ainda as embrulha. O que todas carregam é o status HTTP — e é ele que diz o que
fazer: credencial recusada pede correção na configuração, cota esgotada pede
nova tentativa.

A mensagem do provedor não entra nos casos traduzidos: pode trazer fragmento da
chave ou do conteúdo enviado.
"""

from __future__ import annotations

from openai import APIConnectionError
from py_return_success_or_error import ErrorGeneric

from ia_engine_jev.domain.errors import ProviderConfigError, ProviderIndisponivelError

# O LangChain embrulha a exceção do SDK; o limite evita laço em causa circular.
_PROFUNDIDADE_MAXIMA = 5


def status_http(exception: BaseException) -> int | None:
    """Status HTTP da exceção ou de uma das causas dela."""
    atual: BaseException | None = exception
    for _ in range(_PROFUNDIDADE_MAXIMA):
        if atual is None:
            return None
        # `status_code` nos SDKs openai/groq; `code` no google-genai.
        for atributo in ("status_code", "code"):
            valor = getattr(atual, atributo, None)
            if isinstance(valor, int) and 400 <= valor <= 599:
                return valor
        atual = atual.__cause__ or atual.__context__
    return None


def traduzir_falha(
    exception: Exception,
) -> ProviderConfigError | ProviderIndisponivelError | ErrorGeneric:
    """Erro de domínio para a exceção que nenhum caso da feature reconheceu."""
    status = status_http(exception)
    if status in (401, 403):
        return ProviderConfigError(
            message=f"credencial recusada pelo provedor de IA (HTTP {status})"
        )
    if status in (408, 429) or (status is not None and status >= 500):
        return ProviderIndisponivelError(
            message=f"provedor de IA indisponível ou sem cota (HTTP {status})"
        )
    if isinstance(exception, APIConnectionError):
        return ProviderIndisponivelError(message="provedor de IA inacessível")
    # O status vai antes dos dois-pontos porque o log do `servicer` só mostra
    # esse trecho: o resto da mensagem pode citar o conteúdo da conversa.
    sufixo = f" (HTTP {status})" if status is not None else ""
    return ErrorGeneric(message=f"{type(exception).__name__}{sufixo}: {exception}")
