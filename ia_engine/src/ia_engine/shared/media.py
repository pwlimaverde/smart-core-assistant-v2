"""Download de mídia a partir de URL pré-assinada (R2).

Nunca aceitamos binário inline — a mídia sempre chega por `MediaRef.url`.

Camada técnica ("burra"): falha lançando `MediaDownloadException`, que os
repositórios das features de mídia traduzem para o caso de domínio
`MediaDownloadError` via `map_error`.
"""

from __future__ import annotations

import asyncio

import httpx

_DOWNLOAD_TIMEOUT_SECONDS = 15.0
_MAX_MEDIA_SIZE_BYTES = 25 * 1024 * 1024  # 25MB


class MediaDownloadException(Exception):
    """Falha técnica no download da mídia (URL vazia, HTTP != 2xx, tamanho).

    `tipo` e `status` descrevem a causa. A URL pré-assinada nunca entra: quem a
    lê no log baixa a mídia do cliente enquanto a assinatura valer.
    """

    def __init__(
        self, mensagem: str, *, tipo: str = "", status: int | None = None
    ) -> None:
        super().__init__(mensagem)
        self.tipo = tipo
        self.status = status


def _falha_http(
    exc: httpx.HTTPError | httpx.InvalidURL | TimeoutError,
) -> MediaDownloadException:
    """Só o tipo e o status: o texto do httpx traz a URL inteira."""
    tipo = type(exc).__name__
    resposta = exc.response if isinstance(exc, httpx.HTTPStatusError) else None
    # Resposta ausente só em dublê de teste; o httpx sempre a preenche.
    status = getattr(resposta, "status_code", None)
    sufixo = f" (HTTP {status})" if status is not None else ""
    return MediaDownloadException(
        f"falha ao baixar mídia: {tipo}{sufixo}", tipo=tipo, status=status
    )


async def download_media(
    url: str,
    *,
    timeout: float = _DOWNLOAD_TIMEOUT_SECONDS,
    max_size: int = _MAX_MEDIA_SIZE_BYTES,
    client: httpx.AsyncClient | None = None,
) -> bytes:
    """Baixa a mídia da URL pré-assinada.

    Raises:
        MediaDownloadException: URL vazia, resposta vazia, HTTP != 2xx, ou
            mídia acima do limite de tamanho.
    """
    if not url:
        raise MediaDownloadException("URL da mídia não informada")

    owns_client = client is None
    http = client or httpx.AsyncClient(timeout=timeout, follow_redirects=True)
    falha: MediaDownloadException | None = None
    content = b""
    try:
        # O `timeout` do httpx vale por leitura: um servidor que pinga bytes o
        # renovaria para sempre. Este é o teto do download inteiro.
        async with asyncio.timeout(timeout):
            response = await http.get(url)
        response.raise_for_status()
        content = response.content
    except (httpx.HTTPError, httpx.InvalidURL, TimeoutError) as exc:
        falha = _falha_http(exc)
    finally:
        if owns_client:
            await http.aclose()
    if falha is not None:
        # Fora do `except`: assim nem o `__context__` guarda a exceção do httpx,
        # que carrega a requisição com a URL.
        raise falha from None

    if not content:
        raise MediaDownloadException("download de mídia retornou conteúdo vazio")
    if len(content) > max_size:
        raise MediaDownloadException(
            f"mídia excede o limite de {max_size // (1024 * 1024)}MB"
        )
    return content
