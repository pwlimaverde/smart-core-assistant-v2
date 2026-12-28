"""Tradução das falhas HTTP dos provedores de IA para erro de domínio.

Cada SDK (openai/groq, google-genai) tem as próprias exceções, e o LangChain
ainda as embrulha. O que todas carregam é o status HTTP — e é ele que diz o que
fazer: credencial recusada pede correção na configuração, cota por minuto pede
nova tentativa e conta sem crédito não adianta repetir.

A mensagem do provedor não entra nos casos traduzidos: pode trazer fragmento da
chave ou do conteúdo enviado.
"""

from __future__ import annotations

from collections.abc import Iterator
from contextlib import contextmanager

from openai import APIConnectionError
from py_return_success_or_error import ErrorGeneric

from ia_engine_jev.domain.errors import (
    ProviderConfigError,
    ProviderIndisponivelError,
    ProviderSemCreditoError,
)
from ia_engine_jev.telemetry import contar_falha_provedor

# O LangChain embrulha a exceção do SDK; o limite evita laço em causa circular.
_PROFUNDIDADE_MAXIMA = 5

# O 402 é o caso comum (Google), mas há quem responda 429 com um destes textos no
# corpo: OpenAI sem saldo e Google com o crédito pré-pago ou o teto do mês no fim.
_MARCAS_DE_SEM_CREDITO = (
    "insufficient_quota",
    "prepayment credits",
    "spending cap",
    "spend cap",
)

# O Google responde 400, e não 401, quando a chave é inválida ou venceu.
_MARCAS_DE_CHAVE_RECUSADA = ("api_key_invalid", "api key not valid", "api key expired")


def _cadeia(exception: BaseException) -> Iterator[BaseException]:
    atual: BaseException | None = exception
    for _ in range(_PROFUNDIDADE_MAXIMA):
        if atual is None:
            return
        yield atual
        atual = atual.__cause__ or atual.__context__


def status_http(exception: BaseException) -> int | None:
    """Status HTTP da exceção ou de uma das causas dela."""
    for atual in _cadeia(exception):
        # `status_code` nos SDKs openai/groq; `code` no google-genai.
        for atributo in ("status_code", "code"):
            valor = getattr(atual, atributo, None)
            if isinstance(valor, int) and 400 <= valor <= 599:
                return valor
    return None


def _cita(exception: BaseException, marcas: tuple[str, ...]) -> bool:
    return any(
        marca in str(atual).lower()
        for atual in _cadeia(exception)
        for marca in marcas
    )


def _sem_credito(exception: BaseException, status: int | None) -> bool:
    if status == 402:
        return True
    return status == 429 and _cita(exception, _MARCAS_DE_SEM_CREDITO)


def _credencial_recusada(exception: BaseException, status: int | None) -> bool:
    if status in (401, 403):
        return True
    return status == 400 and _cita(exception, _MARCAS_DE_CHAVE_RECUSADA)


def motivo_da_falha(exception: BaseException) -> str:
    """Motivo da falha com cardinalidade fechada, para métrica e decisão."""
    status = status_http(exception)
    if _sem_credito(exception, status):
        return "sem_credito"
    if _credencial_recusada(exception, status):
        return "credencial"
    if status == 429:
        return "cota"
    if status == 408 or isinstance(exception, TimeoutError):
        return "tempo_esgotado"
    if (status is not None and status >= 500) or isinstance(
        exception, APIConnectionError
    ):
        return "indisponivel"
    return "outro"


@contextmanager
def contando_falhas(provedor: str) -> Iterator[None]:
    """Conta a falha da chamada ao provedor e deixa a exceção seguir."""
    try:
        yield
    except Exception as exc:
        contar_falha_provedor(provedor, motivo_da_falha(exc))
        raise


def traduzir_falha(
    exception: Exception,
) -> (
    ProviderConfigError
    | ProviderIndisponivelError
    | ProviderSemCreditoError
    | ErrorGeneric
):
    """Erro de domínio para a exceção que nenhum caso da feature reconheceu."""
    status = status_http(exception)
    if _sem_credito(exception, status):
        return ProviderSemCreditoError(
            message=f"conta do provedor de IA sem crédito (HTTP {status})"
        )
    if _credencial_recusada(exception, status):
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
