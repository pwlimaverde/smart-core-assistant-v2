"""`dry_run` de **todas** as tools de escrita, sem lista mantida à mão.

`test_tools_paridade.py` confere caso a caso; aqui vale a regra: uma tool nova
que altera, envia ou apaga já nasce coberta. Os argumentos são sintéticos: se a
validação recusar, tudo bem — o que não pode é o backend receber uma escrita.
"""

from __future__ import annotations

import base64
import inspect
import os
import typing
from typing import Any

import pytest
from mcp.server.mcpserver.exceptions import ToolError

os.environ.setdefault("OTEL_SDK_DISABLED", "true")

from mcp_server.tools import (  # noqa: E402
    atendimento,
    cadastros,
    configuracao,
    configuracao_tenant,
    destrutivas,
    envio,
    equipe_whatsapp,
    exclusao,
    leitura,
    transferencia,
    treinamento_ia,
)
from mcp_server.tools.registry import Categoria  # noqa: E402
from tests.conftest import como  # noqa: E402
from tests.unit.test_guards import montar_ambiente  # noqa: E402
from tests.unit.test_tools_paridade import Respostas  # noqa: E402

MODULOS = (
    leitura,
    configuracao,
    configuracao_tenant,
    cadastros,
    treinamento_ia,
    atendimento,
    equipe_whatsapp,
    transferencia,
    exclusao,
    envio,
    destrutivas,
)

#: Os RPCs do AdminService que só leem começam por um destes verbos.
LEITURA = ("List", "Get", "Obter", "Buscar", "Consultar", "Preview", "Contar")


def _montar() -> tuple[Any, Any, Any, list[str]]:
    servidor, registro, executor, cliente, _ = montar_ambiente()
    cliente.respostas = Respostas()
    enviados: list[str] = []

    async def enviador(url: str, ct: str, dados: bytes) -> None:
        enviados.append(url)

    executor.enviador = enviador
    for modulo in MODULOS:
        modulo.registrar(servidor, registro, executor)
    return servidor, registro, cliente, enviados


def _valor(nome: str, tipo: Any) -> Any:
    """Um valor plausível para o parâmetro, pelo nome e pelo tipo."""
    if nome.endswith("base64"):
        return base64.b64encode(b"%PDF-1.4 teste").decode()
    if nome == "mimetype":
        return "application/pdf"
    while typing.get_origin(tipo) is typing.Annotated:
        tipo = typing.get_args(tipo)[0]
    if typing.get_origin(tipo) is typing.Literal:
        return typing.get_args(tipo)[0]
    opcoes = [t for t in typing.get_args(tipo) if t is not type(None)]
    base = typing.get_origin(tipo)
    if base not in (list, dict) and opcoes:
        return _valor(nome, opcoes[0])
    if base in (list, dict) or tipo in (list, dict):
        return (base or tipo)()
    return {bool: True, int: 1, float: 1.0}.get(tipo, "teste")


def _de_escrita() -> list[str]:
    _, registro, _, _ = _montar()
    return [
        nome
        for nome, r in registro._por_nome.items()  # noqa: SLF001
        if r.categoria is not Categoria.LEITURA
    ]


@pytest.mark.parametrize("nome", _de_escrita())
async def test_dry_run_nao_chega_a_nenhuma_escrita(nome: str) -> None:
    servidor, _, cliente, enviados = _montar()
    fn = servidor.funcoes[nome]
    parametros = inspect.signature(fn).parameters
    assert "dry_run" in parametros, f"{nome} altera dados e não tem `dry_run`"

    tipos = typing.get_type_hints(fn, include_extras=True)
    args = {
        p: _valor(p, tipos.get(p, str))
        for p, d in parametros.items()
        if d.default is d.empty
    }
    with como(["tenant:admin"]):
        try:
            resultado = await fn(**{**args, "dry_run": True})
        except ToolError:
            resultado = None  # validação recusou antes de simular

    # Alguns RPCs simulam no servidor: o pedido leva `dry_run` ligado.
    escritas = [
        metodo
        for metodo, req, _ in cliente.chamadas
        if not metodo.startswith(LEITURA) and not getattr(req, "dry_run", False)
    ]
    assert escritas == [], f"{nome} escreveu em dry_run"
    assert enviados == []
    if isinstance(resultado, dict):
        assert resultado["simulacao"] is True
    elif resultado is not None:
        assert "SIMULAÇÃO" in resultado
