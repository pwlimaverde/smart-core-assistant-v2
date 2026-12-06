"""Guardrails de produção (gancho PreToolUse do Claude Code).

Plano 41, fase E2 (`doc_dev/planejamento/41-plano-roteamento-skills-ferramentas-externas.md`).
Não roteia nada: só nega, de forma determinística, as ações que o dono reservou
para si ou proibiu, inclusive quando a sessão roda sem humano (retomada da
continuidade com `bypassPermissions`).

Nega:
- criar, apagar ou enviar a tag de produção `vX.Y.Z` (sem sufixo): `git tag`,
  `git push` da tag, `git push --tags/--follow-tags`, `gh release create`,
  `gh api` em `refs/tags/vX.Y.Z`;
- `gh workflow run` de `deploy-prod`, `rollback-prod` ou `deploy-infra`;
- aprovar (ou rejeitar) `pending_deployments` do environment `prod`;
- `git push --force` (ou `+refspec`, `--delete`) em `main` ou `dev`, ou com
  destino implícito;
- `docker compose … down -v` e `docker volume rm|prune` da prod;
- `DROP DATABASE` e `dropdb` contra a prod;
- `sync exportContext|exportAgents` do dotcontext sem `skipSkills: true`.

Permite push comum, tags `-beta.N` e `-rc.N` e `docker system prune`.

Contrato: stdin com o JSON do Claude Code (`tool_name`, `tool_input`); stdout
com `hookSpecificOutput.permissionDecision = "deny"` e o motivo, ou nada.
Falha aberta: qualquer erro interno deixa a ferramenta seguir. Cada negação vai
para `.claude/roteador/guardrails.jsonl`, com o comando mascarado.
"""

from __future__ import annotations

import json
import re
import shlex
import sys
from datetime import datetime, timezone
from pathlib import Path

DIR_HOOKS = Path(__file__).resolve().parent
ARQ_LOG = DIR_HOOKS.parent / "roteador" / "guardrails.jsonl"
LOG_MAX_BYTES = 1_048_576

RE_TAG_PROD = re.compile(r"^(?:\+?(?:[\w./-]*:)?)?(?:refs/tags/)?v\d+\.\d+\.\d+$")
RE_TAG_PROD_TEXTO = re.compile(r"refs/tags/v\d+\.\d+\.\d+(?![\w.-])")
RE_PROD = re.compile(
    r"smart-core-v2-prod|/opt/smartcore/prod(?![\w-])|prod\.override\.yml|prod\.vars|prod\.env"
    r"|(?<![\w-])prod(?![\w-])",
    re.I,
)
RE_DROP_DB = re.compile(r"drop\s+database", re.I)
RE_EXPORT_DOTCONTEXT = re.compile(r"export[-_]?context|exportcontext|export[-_]?agents|exportagents", re.I)
RE_SKIP_SKILLS = re.compile(r"skip[-_]?skills", re.I)
WORKFLOWS_PROTEGIDOS = {"deploy-prod", "rollback-prod", "deploy-infra"}
NOMES_PROTEGIDOS = ("deploy → prod", "rollback → prod", "deploy → infra")
RAMOS_PROTEGIDOS = {"main", "dev"}
SEPARADORES = re.compile(r"\|\||&&|[;|\n&]")
# Opções dos prefixos (`sudo`, `nice`, `timeout`, `env`) que consomem o próximo token.
OPCOES_COM_VALOR = {"-u", "-g", "-U", "-C", "-D", "-h", "-p", "-r", "-t", "-n", "-s", "-k", "--user", "--group"}
PREFIXOS_IGNORADOS = {"sudo", "command", "exec", "time", "nice", "nohup", "env", "timeout"}
LISTAGEM_TAG = {"-l", "--list", "-n", "--contains", "--no-contains", "--points-at",
                "--merged", "--no-merged", "-v", "--verify"}


# ----------------------------------------------------------- utilidades
def _tokens(segmento: str) -> list[str]:
    try:
        return shlex.split(segmento, posix=True)
    except ValueError:
        return segmento.split()


def _sem_prefixos(tokens: list[str]) -> list[str]:
    """Tira `VAR=x`, `sudo`, `timeout 30` etc. do início."""
    i = 0
    while i < len(tokens):
        t = tokens[i]
        if re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", t):
            i += 1
        elif t in PREFIXOS_IGNORADOS:
            i += 1
            # `timeout 30`, `nice -n 5`, `sudo -u gh-runner`: pula opções e seus valores.
            while i < len(tokens) and (tokens[i].startswith("-") or re.match(r"^\d+[smh]?$", tokens[i])):
                i += 2 if tokens[i] in OPCOES_COM_VALOR else 1
        else:
            break
    return tokens[i:]


def _subcomando_git(args: list[str]) -> tuple[str | None, list[str]]:
    """Pula opções globais do git (`-C dir`, `-c k=v`, `--git-dir=…`)."""
    i = 0
    while i < len(args):
        a = args[i]
        if a in ("-C", "-c", "--git-dir", "--work-tree", "--namespace"):
            i += 2
        elif a.startswith("-"):
            i += 1
        else:
            return a, args[i + 1:]
    return None, []


def _posicionais(args: list[str]) -> list[str]:
    saida, i = [], 0
    while i < len(args):
        a = args[i]
        if a in ("-o", "--push-option", "--repo", "--receive-pack", "--exec"):
            i += 2
            continue
        if not a.startswith("-") or a.startswith("+"):
            saida.append(a)
        i += 1
    return saida


def _destino(refspec: str) -> str:
    destino = refspec.lstrip("+").split(":")[-1]
    return destino.removeprefix("refs/heads/")


# --------------------------------------------------------------- regras
def _regra_git(args: list[str]) -> str | None:
    sub, resto = _subcomando_git(args)
    if sub == "tag":
        if any(RE_TAG_PROD.match(a) for a in resto) and not (LISTAGEM_TAG & set(resto)):
            return "criar ou apagar a tag de produção vX.Y.Z é exclusivo do dono (ela dispara o deploy de prod)"
    if sub == "push":
        if {"--tags", "--follow-tags"} & set(resto):
            return "`git push --tags/--follow-tags` pode publicar a tag de produção vX.Y.Z; envie só a branch ou a tag -beta/-rc explícita"
        posicionais = _posicionais(resto)
        refspecs = posicionais[1:]
        if any(RE_TAG_PROD.match(r) for r in refspecs):
            return "enviar a tag de produção vX.Y.Z é exclusivo do dono (dispara o deploy de prod)"
        forca = any(
            a in ("-f", "--force", "--force-if-includes", "--mirror") or a.startswith("--force-with-lease")
            for a in resto
        ) or any(r.startswith("+") for r in refspecs)
        apaga = "--delete" in resto or "-d" in resto or any(r.startswith(":") for r in refspecs)
        destinos = {_destino(r) for r in refspecs}
        if forca and (not refspecs or destinos & RAMOS_PROTEGIDOS or "--all" in resto or "--mirror" in resto):
            return "push forçado em main/dev (ou com destino implícito) reescreve o histórico compartilhado"
        if apaga and destinos & RAMOS_PROTEGIDOS:
            return "apagar a branch main/dev no remoto é proibido"
    return None


def _regra_gh(args: list[str]) -> str | None:
    if args[:2] == ["workflow", "run"] and len(args) > 2:
        alvo = args[2]
        nome = Path(alvo).name.removesuffix(".yml").removesuffix(".yaml")
        if nome in WORKFLOWS_PROTEGIDOS or alvo.strip().lower() in NOMES_PROTEGIDOS:
            return f"`gh workflow run {alvo}` aciona prod/infra compartilhada; só o dono dispara (com aprovação)"
    if args[:2] == ["release", "create"] and len(args) > 2 and RE_TAG_PROD.match(args[2]):
        return "`gh release create vX.Y.Z` cria a tag de produção; é exclusivo do dono"
    if args[:1] == ["api"]:
        texto = " ".join(args)
        escrita = any(a in ("-f", "-F", "--field", "--raw-field", "--input") or a.startswith(("-f", "-F")) for a in args)
        metodo = next((args[i + 1] for i, a in enumerate(args[:-1]) if a in ("-X", "--method")), None)
        metodo = metodo or next((a.split("=", 1)[1] for a in args if a.startswith("--method=")), None)
        if "pending_deployments" in texto and (escrita or (metodo and metodo.upper() != "GET")):
            return "aprovar ou rejeitar deploy pendente (environment prod) é exclusivo do dono"
        if RE_TAG_PROD_TEXTO.search(texto) or (
            "git/refs" in texto and re.search(r"ref=refs/tags/v\d+\.\d+\.\d+(?![\w.-])", texto)
        ):
            if escrita or (metodo and metodo.upper() != "GET"):
                return "criar/alterar a tag de produção vX.Y.Z pela API é exclusivo do dono"
    return None


def _regra_docker(tokens: list[str], segmento: str) -> str | None:
    prod = bool(RE_PROD.search(segmento))
    compose = tokens[:2] == ["docker", "compose"] or tokens[:1] == ["docker-compose"]
    if compose and "down" in tokens and ({"-v", "--volumes"} & set(tokens)) and prod:
        return "`docker compose down -v` na prod apaga os volumes (banco) de produção"
    if tokens[:2] == ["docker", "volume"] and len(tokens) > 2 and tokens[2] in ("rm", "remove", "prune") and prod:
        return "remover volume da prod apaga dados de produção"
    return None


def _cliente_postgres(tokens: list[str]) -> bool:
    """`psql`/`dropdb` direto ou dentro de `docker exec`/`docker compose exec`."""
    nomes = {Path(t).name for t in tokens}
    return bool(nomes & {"psql", "dropdb"})


def _regra_banco(segmentos: list[list[str]], comando_inteiro: str) -> str | None:
    """`dropdb` ou `DROP DATABASE` enviado a um cliente Postgres, com a prod no comando.

    Só conta quando há `psql`/`dropdb` no comando: texto de commit ou de grep que
    cite "DROP DATABASE" não é execução.
    """
    if not RE_PROD.search(comando_inteiro):
        return None
    for tokens in segmentos:
        nomes = {Path(t).name for t in tokens}
        if "dropdb" in nomes:
            return "DROP DATABASE/dropdb contra a prod apaga dados de produção"
    if RE_DROP_DB.search(comando_inteiro) and any(_cliente_postgres(t) for t in segmentos):
        return "DROP DATABASE/dropdb contra a prod apaga dados de produção"
    return None


def _regra_dotcontext_cli(tokens: list[str], segmento: str) -> str | None:
    """CLI do dotcontext (`npx dotcontext sync export…`) sem `--skip-skills`."""
    if "dotcontext" not in segmento or Path(tokens[0]).name not in ("npx", "dotcontext", "pnpm", "bunx", "yarn"):
        return None
    if RE_EXPORT_DOTCONTEXT.search(segmento) and not RE_SKIP_SKILLS.search(segmento):
        return "export do dotcontext sem skipSkills destrói a fonte `.context/` (ver CLAUDE.md do projeto)"
    return None


def _segmentos(comando: str) -> list[list[str]]:
    """Divide em comandos simples pelos operadores fora de aspas (`;`, `&&`, `||`, `|`, `&`).

    Quebra de linha vira `;` antes (o `shlex` a trata como espaço). Se as aspas não
    fecham, divide pelo texto cru.
    """
    lexer = shlex.shlex(comando.replace("\n", ";"), posix=True, punctuation_chars=";&|")
    lexer.whitespace_split = True
    try:
        tokens = list(lexer)
    except ValueError:
        return [t.split() for t in SEPARADORES.split(comando) if t.strip()]
    segmentos, atual = [], []
    for token in tokens:
        if token and set(token) <= set(";&|"):
            if atual:
                segmentos.append(atual)
            atual = []
        else:
            atual.append(token)
    if atual:
        segmentos.append(atual)
    return segmentos


def _aninhado(programa: str, args: list[str]) -> str | None:
    """Comando passado a outro programa: `bash -c "…"`, `ssh host '…'`, `su -c`, `eval`."""
    if programa in ("bash", "sh", "zsh", "dash", "su") and "-c" in args:
        i = args.index("-c")
        return args[i + 1] if i + 1 < len(args) else None
    if programa == "eval":
        return " ".join(args)
    if programa == "ssh":
        i = 0
        while i < len(args) and args[i].startswith("-"):
            # Opções com valor (`-p 22`, `-i chave`, `-o Opcao=x`).
            i += 2 if args[i] in ("-p", "-i", "-o", "-l", "-F", "-J", "-E") else 1
        resto = args[i + 1:]  # depois do host
        return " ".join(resto) or None
    return None


def analisar_bash(comando: str, profundidade: int = 0) -> str | None:
    """Motivo da negação, ou None."""
    if not comando or profundidade > 3:
        return None
    segmentos = [_sem_prefixos(t) for t in _segmentos(comando)]
    motivo = _regra_banco([t for t in segmentos if t], comando)
    if motivo:
        return motivo
    for bruto in segmentos:
        tokens = bruto
        if not tokens:
            continue
        segmento = " ".join(tokens)
        programa = Path(tokens[0]).name
        motivo = None
        if programa == "git":
            motivo = _regra_git(tokens[1:])
        elif programa == "gh":
            motivo = _regra_gh(tokens[1:])
        elif programa in ("docker", "docker-compose"):
            motivo = _regra_docker([programa] + tokens[1:], segmento)
        motivo = motivo or _regra_dotcontext_cli(tokens, segmento)
        if motivo:
            return motivo
        interno = _aninhado(programa, tokens[1:])
        if interno:
            motivo = analisar_bash(interno, profundidade + 1)
            if motivo:
                return motivo
    return None


def analisar_mcp(nome: str, entrada: dict) -> str | None:
    if nome == "mcp__dotcontext__sync":
        acao = str(entrada.get("action") or "")
        if RE_EXPORT_DOTCONTEXT.search(acao) and entrada.get("skipSkills") is not True:
            return "sync exportContext/exportAgents sem `skipSkills: true` destrói a fonte `.context/` (ver CLAUDE.md do projeto)"
    if nome.startswith("mcp__github__"):
        texto = json.dumps(entrada, ensure_ascii=False)
        if "pending_deployments" in texto:
            return "aprovar ou rejeitar deploy pendente (environment prod) é exclusivo do dono"
        if RE_TAG_PROD_TEXTO.search(texto):
            return "criar/alterar a tag de produção vX.Y.Z é exclusivo do dono"
    return None


def decidir(entrada: dict) -> str | None:
    nome = entrada.get("tool_name") or ""
    dados = entrada.get("tool_input") or {}
    if not isinstance(dados, dict):
        return None
    if nome == "Bash":
        return analisar_bash(str(dados.get("command") or ""))
    if nome.startswith("mcp__"):
        return analisar_mcp(nome, dados)
    return None


# ------------------------------------------------------------------ saída
def registrar(entrada: dict, motivo: str) -> None:
    try:
        sys.path.insert(0, str(DIR_HOOKS))
        from roteador import mascarar
    except Exception:  # noqa: BLE001
        def mascarar(texto: str) -> str:
            return re.sub(r"\b[A-Za-z0-9_\-]{32,}\b", "<valor-longo>", texto)
    try:
        dados = entrada.get("tool_input") or {}
        alvo = dados.get("command") if isinstance(dados, dict) and "command" in dados else json.dumps(dados, ensure_ascii=False)
        linha = {
            "em": datetime.now(timezone.utc).isoformat(timespec="seconds"),
            "session_id": entrada.get("session_id"),
            "ferramenta": entrada.get("tool_name"),
            "motivo": motivo,
            "alvo": mascarar(str(alvo))[:300],
        }
        ARQ_LOG.parent.mkdir(parents=True, exist_ok=True)
        if ARQ_LOG.exists() and ARQ_LOG.stat().st_size > LOG_MAX_BYTES:
            ARQ_LOG.replace(ARQ_LOG.with_suffix(".jsonl.1"))
        with ARQ_LOG.open("a", encoding="utf-8") as arq:
            arq.write(json.dumps(linha, ensure_ascii=False) + "\n")
    except Exception:  # noqa: BLE001 - log nunca derruba a decisão
        pass


def saida_de_negacao(motivo: str) -> dict:
    return {
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": (
                f"[guardrail de produção] {motivo}. Regra do dono (plano 41 §12.5): não insista nem "
                "contorne; se a tarefa depende disso, pare e relate ao dono."
            ),
        }
    }


def main() -> int:
    try:
        entrada = json.loads(sys.stdin.buffer.read().decode("utf-8", "replace") or "{}")
        motivo = decidir(entrada)
        if motivo:
            registrar(entrada, motivo)
            sys.stdout.buffer.write(json.dumps(saida_de_negacao(motivo), ensure_ascii=False).encode("utf-8"))
    except Exception:  # noqa: BLE001 - falha aberta: o gancho nunca trava a ferramenta
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
