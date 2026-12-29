#!/usr/bin/env python3
"""Falha se algum log do servidor receber telefone, valor, link, token ou QR.

Cobre as macros do `tracing` (e os atributos `#[instrument]`) no Rust e as
chamadas de `logger` nos três serviços Python. Olha o que é *passado* ao log, não
o texto fixo da mensagem. Tamanho (`x.len()`), id (`contato_id`) e valor mascarado
(`mascarar_*`) podem.

Uso: python3 infra/ci/logs-sem-dado-pessoal.py            # varre o repositório
     python3 infra/ci/logs-sem-dado-pessoal.py --teste    # testa o próprio verificador
"""

from __future__ import annotations

import ast
import re
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
PYTHON = ("ia_engine/src", "ia_engine_jev/src", "mcp_server/src")

PROIBIDOS = {
    "telefone", "telefones", "phone", "phones", "phone_number", "numero", "numeros",
    "celular", "whatsapp", "jid", "lid", "conteudo", "texto", "mensagem_texto",
    "transcricao", "prompt", "pergunta", "resposta", "email", "cpf", "cnpj",
    "token", "access_token", "refresh_token", "instance_token", "api_key", "apikey",
    "senha", "password", "segredo", "secret", "authorization",
    "url", "link", "url_midia", "url_upload", "url_download", "url_assinada", "media_url",
    "webhook", "qr", "qr_code", "qrcode", "payload", "body", "corpo", "raw", "valor",
}

# (arquivo, nome): por que o valor não é dado pessoal nem segredo.
PERMITIDOS = {
    ("server/apps/data_whatsapp/src/main.rs", "texto"): "nome do estado da conexão",
    ("server/apps/control_plane/src/releases.rs", "valor"): "versão publicada do app",
}

MACRO = re.compile(
    r"\b(?:trace|debug|info|warn|error)(?:_span)?!\s*\(|#\[(?:tracing::)?instrument\b\s*(\()?"
)
TEXTO = re.compile(r'"(?:\\.|[^"\\])*"', re.S)
NOME = re.compile(r"[A-Za-z_]\w*")


def _parenteses(fonte: str, inicio: int) -> str:
    """O conteúdo do parêntese aberto logo antes de `inicio`."""
    nivel, i, em_texto = 1, inicio, False
    while i < len(fonte) and nivel:
        c = fonte[i]
        if em_texto:
            if c == "\\":
                i += 1
            elif c == '"':
                em_texto = False
        elif c == '"':
            em_texto = True
        elif c == "(":
            nivel += 1
        elif c == ")":
            nivel -= 1
        i += 1
    return fonte[inicio : i - 1]


def _sem_o_que_pode(corpo: str) -> str:
    corpo = re.sub(r"//[^\n]*", "", corpo)
    corpo = re.sub(r"\bskip\s*\([^)]*\)", "", corpo)
    corpo = re.sub(r"\bmascarar_\w+\s*\([^()]*\)", "", corpo)
    corpo = re.sub(r"[\w.()]+\.(?:len|count|is_empty|is_some|is_none)\s*\(\)", "", corpo)
    # `resposta.ato` é um campo da resposta; o nome do campo decide.
    corpo = re.sub(r"\bresposta\s*\.", "", corpo)
    # `nome =` é o rótulo do campo; `x.nome` com nome proibido continua valendo.
    return re.sub(r"\b[\w.]+\s*=(?!=)", "", corpo)


def achados_rust(fonte: str) -> list[tuple[int, str]]:
    fonte = fonte.split("#[cfg(test)]\nmod ")[0]
    saida: list[tuple[int, str]] = []
    for m in MACRO.finditer(fonte):
        linha = fonte.count("\n", 0, m.start()) + 1
        atributo = m.group(0).startswith("#[")
        corpo = _parenteses(fonte, m.end()) if m.group(0).endswith("(") else ""
        fim = m.end() + len(corpo)
        # Nome interpolado na própria mensagem: "falha em {telefone}".
        inline = " ".join(re.findall(r"\{([A-Za-z_]\w*)", " ".join(TEXTO.findall(corpo))))
        nomes = set(NOME.findall(_sem_o_que_pode(TEXTO.sub("", corpo)) + " " + inline))
        if atributo and "skip_all" not in corpo:
            # Sem `skip_all`, o tracing grava sozinho cada argumento da função.
            pulados = {n for s in re.findall(r"skip\s*\(([^)]*)\)", corpo) for n in NOME.findall(s)}
            abre = re.compile(r"\bfn\s+\w+[^(]*\(").search(fonte, fim)
            if abre:
                args = _parenteses(fonte, abre.end())
                nomes |= set(re.findall(r"(\w+)\s*:(?!:)", args)) - pulados
        # Campo curto do tracing (`%telefone`, `?payload`) já entrou em `nomes`.
        saida += [(linha, n) for n in sorted(nomes) if n.lower() in PROIBIDOS]
    return saida


def achados_python(fonte: str) -> list[tuple[int, str]]:
    saida: list[tuple[int, str]] = []

    def nomes(no: ast.AST) -> set[str]:
        if isinstance(no, ast.Call):
            alvo = no.func
            f = alvo.id if isinstance(alvo, ast.Name) else getattr(alvo, "attr", "")
            if f in {"len", "bool", "type"} or f.startswith("mascarar"):
                return set()
        proprio = set()
        if isinstance(no, ast.Name):
            proprio = {no.id}
        elif isinstance(no, ast.Attribute):
            if isinstance(no.value, ast.Name) and no.value.id == "resposta":
                return {no.attr}
            proprio = {no.attr}
        return proprio.union(*(nomes(f) for f in ast.iter_child_nodes(no)))

    niveis = {"trace", "debug", "info", "success", "warning", "error", "critical", "exception", "bind"}
    for no in ast.walk(ast.parse(fonte)):
        if not (isinstance(no, ast.Call) and isinstance(no.func, ast.Attribute)):
            continue
        base = no.func.value
        while isinstance(base, (ast.Call, ast.Attribute)):
            base = base.func if isinstance(base, ast.Call) else base.value
        if no.func.attr not in niveis or not (isinstance(base, ast.Name) and base.id in {"logger", "log", "logging"}):
            continue
        achou: set[str] = set()
        for arg in [*no.args, *(k.value for k in no.keywords)]:
            achou |= nomes(arg)
        saida += [(no.lineno, n) for n in sorted(achou) if n.lower() in PROIBIDOS]
    return saida


def varrer() -> int:
    problemas = 0
    arquivos = [
        *(RAIZ / "server").glob("apps/*/src/**/*.rs"),
        *(RAIZ / "server").glob("crates/*/src/**/*.rs"),
    ]
    python = [p for pasta in PYTHON for p in (RAIZ / pasta).rglob("*.py")]
    if len(arquivos) < 50 or len(python) < 30:
        print("::error::a varredura achou arquivos de menos; caminho mudou?")
        return 1
    for p in sorted([*arquivos, *python]):
        rel = p.relative_to(RAIZ).as_posix()
        fonte = p.read_text(encoding="utf-8")
        achados = achados_rust(fonte) if p.suffix == ".rs" else achados_python(fonte)
        for linha, nome in achados:
            if (rel, nome) in PERMITIDOS:
                continue
            problemas += 1
            print(f"::error file={rel},line={linha}::`{nome}` vai para o log; mascare, use só o tamanho ou retire")
    print(f"{len(arquivos)} arquivos Rust e {len(python)} Python conferidos, {problemas} problema(s)")
    return 1 if problemas else 0


def testar() -> int:
    casos_rust = {
        'tracing::info!("chegou de {}", telefone);': ["telefone"],
        'info!("chegou de {telefone}");': ["telefone"],
        "warn!(numero = %contato.telefone, \"x\");": ["telefone"],
        'error!(?payload, "falhou");': ["payload"],
        "debug!(link = %url_assinada, \"x\");": ["url_assinada"],
        "#[tracing::instrument(skip(self))]\nasync fn f(&self, qr_code: &str) {}": ["qr_code"],
        "#[instrument]\nfn f(token: &str) {}": ["token"],
        # O que pode.
        'info!(tamanho = conteudo.len(), "gravado");': [],
        'warn!(login = %mascarar_login(email), "recusado");': [],
        'info!(caracteres = req.get_ref().texto.chars().count(), "x");': [],
        'info!(ato = resposta.ato.as_str(), "x");': [],
        'info!(r = %resposta, "x");': ["resposta"],
        'info!(contato_id, "telefone atualizado");': [],
        "#[instrument(skip(self, token), err)]\nfn f(&self, token: &str, id: i32) {}": [],
        "#[instrument(skip_all, fields(id = id))]\nfn f(telefone: &str, id: i32) {}": [],
    }
    casos_python = {
        'logger.info("de {}", telefone)': ["telefone"],
        'logger.bind(url=req.url_midia).warning("x")': ["url_midia"],
        'logger.error(f"falhou {token}")': ["token"],
        'logger.info("{}", resposta.status_code)': [],
        'logger.info("{}", resposta.texto)': ["texto"],
        'logger.info("ok {}", len(texto))': [],
        'logger.warning("falhou", error_code=type(exc).__name__)': [],
        'saida.info(telefone)': [],
    }
    falhas = 0
    for casos, funcao in ((casos_rust, achados_rust), (casos_python, achados_python)):
        for fonte, esperado in casos.items():
            obtido = [n for _, n in funcao(fonte)]
            if obtido != esperado:
                falhas += 1
                print(f"FALHOU {fonte!r}: {obtido} != {esperado}")
    print("verificador ok" if not falhas else f"{falhas} caso(s) falharam")
    return 1 if falhas else 0


if __name__ == "__main__":
    sys.exit(testar() if "--teste" in sys.argv else varrer())
