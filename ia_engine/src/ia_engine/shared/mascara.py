"""O que não pode mudar nem precisa sair do servidor.

Link, e-mail e número longo (telefone, documento, valor alto) viram marcadores
antes de ir ao provedor e voltam depois. Assim o provedor não vê o telefone nem
o documento, e o modelo não tem como trocar um dígito deles.

Número curto fica à vista: o modelo precisa dele para a concordância ("2
caixas"). A conferência exige que ele volte igual, na mesma ordem.
"""

from __future__ import annotations

import re
from dataclasses import dataclass

# Com menos dígitos que isto é quantidade, hora ou preço baixo.
_MINIMO_DE_DIGITOS = 5

_LINK = (
    r"(?:https?://|www\.)\S*[^\s.,;:!?)\]}'\"]"
    r"|\bwa\.me/\S+"
    # Sem `me`, `app` e afins: "pronto.me avisa" é falta de espaço, não link.
    r"|\b[\w-]+(?:\.[\w-]+)*\.(?:com|net|org|br|gov|edu)\b"
    r"(?:/\S*[^\s.,;:!?)\]}'\"])?"
)
_EMAIL = r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+"
# Dígitos separados por um sinal só: "(11) 99999-8888", "1.234,56",
# "12/12/2026". Vírgula com espaço não junta: "5, 10 e 15 caixas" continua
# visível.
_NUMERO = r"\+?\(?\d(?:(?:[.,:/-]|\)[ -]?| \(?| - )?\d)*"
# Marcador que já estava no texto do atendente também é guardado: sem isto, ele
# se confundiria com os nossos.
_MARCADOR = r"\[REF\d+\]"

_PROTEGIDO = re.compile(
    f"(?P<marcador>{_MARCADOR})|(?P<email>{_EMAIL})|(?P<link>{_LINK})"
    f"|(?P<numero>{_NUMERO})",
    re.IGNORECASE,
)
_INVARIANTE = re.compile(rf"{_MARCADOR}|\d+")


@dataclass(frozen=True)
class TextoMascarado:
    """O texto que sai do servidor e o que cada marcador guarda.

    `originais` fica fora do `repr`: é telefone, documento e endereço.
    """

    texto: str
    originais: tuple[str, ...]

    def __repr__(self) -> str:
        return f"TextoMascarado(marcadores={len(self.originais)})"

    def restaurar(self, texto: str) -> str:
        """Devolve o conteúdo de cada marcador; o que o modelo inventou fica."""

        def trocar(achado: re.Match[str]) -> str:
            indice = int(achado.group()[4:-1]) - 1
            if 0 <= indice < len(self.originais):
                return self.originais[indice]
            return achado.group()

        return re.sub(_MARCADOR, trocar, texto)


def mascarar(texto: str) -> TextoMascarado:
    """Troca link, e-mail e número longo por marcadores numerados."""
    originais: list[str] = []

    def trocar(achado: re.Match[str]) -> str:
        trecho = achado.group()
        if achado.lastgroup == "numero":
            digitos = sum(c.isdigit() for c in trecho)
            if digitos < _MINIMO_DE_DIGITOS:
                return trecho
        originais.append(trecho)
        return f"[REF{len(originais)}]"

    return TextoMascarado(_PROTEGIDO.sub(trocar, texto), tuple(originais))


def invariantes(texto: str) -> list[str]:
    """Marcadores e números, na ordem em que aparecem.

    A ordem conta: "2 caixas por 50" e "50 caixas por 2" têm os mesmos números.
    """
    return _INVARIANTE.findall(texto)
