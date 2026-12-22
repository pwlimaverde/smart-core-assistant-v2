"""Usecase da feature SugerirEscrita: confere a resposta antes de mostrá-la.

Um valor ou horário trocado é pior que não sugerir. Por isso a conferência é
por código, e qualquer dúvida descarta a sugestão.
"""

from __future__ import annotations

from dataclasses import replace

from py_return_success_or_error import (
    ErrorGeneric,
    ReturnSuccessOrError,
    UsecaseBaseCallData,
)

from ia_engine.features.sugerir_escrita.domain.errors import SugerirEscritaError
from ia_engine.features.sugerir_escrita.domain.mascara import invariantes
from ia_engine.features.sugerir_escrita.domain.models import (
    RespostaDoLlm,
    Sugestao,
)
from ia_engine.features.sugerir_escrita.domain.parameters import (
    SugerirEscritaParameters,
)

# Texto curto muda muito em proporção ("blz" vira "Beleza."): a folga em
# caracteres evita descartar uma correção boa.
_FOLGA_DE_CARACTERES = 40
DELIMITADORES = ("<texto>", "</texto>")


class SugerirEscritaUsecase(
    UsecaseBaseCallData[
        Sugestao, RespostaDoLlm, SugerirEscritaParameters, SugerirEscritaError
    ]
):
    """FETCH (LLM) → PROCESS (conferência e volta dos marcadores)."""

    def process(
        self, data: RespostaDoLlm, parameters: SugerirEscritaParameters
    ) -> ReturnSuccessOrError[Sugestao, SugerirEscritaError]:
        return self.ok(
            replace(
                conferir(data.texto, parameters),
                tokens_entrada=data.tokens_entrada,
                tokens_saida=data.tokens_saida,
            )
        )

    def on_unexpected(self, exception: Exception) -> SugerirEscritaError:
        # Só o tipo: a mensagem da exceção pode ecoar o texto do atendente.
        return ErrorGeneric(message=type(exception).__name__)


def conferir(resposta: str | None, parameters: SugerirEscritaParameters) -> Sugestao:
    """Decide se a resposta do modelo pode ser mostrada."""
    if resposta is None:
        return Sugestao("formato")
    novo = resposta.strip()
    if not novo:
        return Sugestao("vazia")
    enviado = parameters.mascarado.texto.strip()
    if any(d in novo and d not in enviado for d in DELIMITADORES):
        return Sugestao("formato")
    if invariantes(novo) != invariantes(enviado):
        return Sugestao("numeros")
    minimo = min(len(enviado) // 2, len(enviado) - _FOLGA_DE_CARACTERES)
    maximo = max(len(enviado) * 2, len(enviado) + _FOLGA_DE_CARACTERES)
    if not minimo <= len(novo) <= maximo:
        return Sugestao("tamanho")
    if novo == enviado:
        return Sugestao("sem_mudanca")
    return Sugestao("sugerida", texto=parameters.mascarado.restaurar(novo))
