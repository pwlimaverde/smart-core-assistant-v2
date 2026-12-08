"""Guardrails de produção (gancho PreToolUse do Claude Code).

Plano 41, fase E2 (`doc_dev/planejamento/41-plano-roteamento-skills-ferramentas-externas.md`).
Não roteia nada: só nega, de forma determinística, as ações que o dono reservou
para si ou proibiu, inclusive quando a sessão roda sem humano (retomada da
continuidade com `bypassPermissions`).

Nega:
- criar, apagar ou enviar a tag de produção `vX.Y.Z` (sem sufixo): `git tag`,
  `git push` da tag, `git push --tags/--follow-tags`, `gh release create`,
  `gh api` em `refs/tags/vX.Y.Z`;
- disparar `deploy-prod`, `rollback-prod` ou `deploy-infra` em qualquer forma:
  `gh workflow run` (arquivo, caminho, nome de exibição ou ID numérico) e
  `POST …/actions/workflows/<alvo>/dispatches` por `gh api`, `curl`, `wget` ou
  interpretador (python, node…); ID numérico não classificável também é negado;
- aprovar (ou rejeitar) `pending_deployments` do environment `prod` por `gh api`,
  `curl`, `wget` ou interpretador, com ou sem o campo `state`, sempre que houver
  escrita (POST/PUT/PATCH ou corpo);
- `git push --force` (ou `+refspec`, `--delete`) em `main` ou `dev`, ou com
  destino implícito;
- `docker compose … down -v` e `docker volume rm|prune` da prod;
- `DROP DATABASE` e `dropdb` contra a prod.
  "Da prod" vale quando o projeto ou o caminho de prod aparece em QUALQUER parte
  do comando (`COMPOSE_PROJECT_NAME=…`, `export`, `cd` encadeado, `--env-file`),
  no diretório de trabalho da ferramenta (`cwd`) ou no ambiente do gancho;
- `sync exportContext|exportAgents` do dotcontext sem `skipSkills: true`.

Permite push comum, tags `-beta.N` e `-rc.N` e `docker system prune`.

Contrato: stdin com o JSON do Claude Code (`tool_name`, `tool_input`); stdout
com `hookSpecificOutput.permissionDecision = "deny"` e o motivo, ou nada.
Falha aberta: qualquer erro interno deixa a ferramenta seguir (as regras acima
são avaliadas antes e não dependem de rede). Cada negação vai
para `.claude/roteador/guardrails.jsonl`, com o comando mascarado.
"""

from __future__ import annotations

import json
import os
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
# Nomes de exibição (`name:` dos YAMLs), comparados em minúsculas.
NOMES_PROTEGIDOS = ("deploy → prod", "rollback → prod", "deploy → infra", "deploy → infra compartilhada")
# IDs dos workflows protegidos no GitHub (`gh api repos/…/actions/workflows`), só
# para a mensagem: qualquer ID numérico é negado, conhecido ou não.
IDS_PROTEGIDOS = {"290948487": "deploy-prod", "426913371": "rollback-prod", "426913367": "deploy-infra"}
RE_DISPATCH = re.compile(r"actions/workflows/([^/\s'\"?#]+)/dispatches", re.I)
# Aprovação pela REST (`pending_deployments`) ou pela GraphQL (`approveDeployments`/`rejectDeployments`).
RE_PENDING = re.compile(r"pending_deployments|approveDeployments|rejectDeployments", re.I)
# Interpretadores que podem fazer a chamada HTTP por conta própria.
RE_INTERPRETADOR = re.compile(r"^(?:python[\d.]*|node|nodejs|deno|bun|ruby|perl|php|pwsh|powershell)$")
CLIENTES_HTTPIE = {"http", "https", "xh", "xhs", "httpie"}
# Indícios de escrita no código de um interpretador (requests.post, method: 'POST', data=…).
RE_ESCRITA_SCRIPT = re.compile(r"\b(?:post|put|patch)\b|approved|rejected|data\s*=|body\s*[:=]", re.I)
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


def _classificar_workflow(alvo: str) -> str | None:
    """Motivo se o alvo (arquivo, caminho, nome de exibição ou ID) é protegido."""
    limpo = alvo.strip()
    nome = Path(limpo).name.lower().removesuffix(".yml").removesuffix(".yaml")
    if nome in WORKFLOWS_PROTEGIDOS or limpo.lower() in NOMES_PROTEGIDOS:
        return f"disparar `{alvo}` aciona prod/infra compartilhada; só o dono dispara (com aprovação)"
    if limpo.isdigit():
        if limpo in IDS_PROTEGIDOS:
            return f"o workflow {limpo} é o `{IDS_PROTEGIDOS[limpo]}` (prod/infra compartilhada); só o dono dispara"
        return (f"workflow pelo ID numérico {limpo} não pode ser classificado sem rede (pode ser deploy-prod, "
                "rollback-prod ou deploy-infra); dispare pelo nome do arquivo, ex.: `deploy-dev.yml`")
    return None


def _primeiro_posicional(args: list[str], com_valor: set[str]) -> str | None:
    i = 0
    while i < len(args):
        a = args[i]
        if a in com_valor:
            i += 2
        elif a.startswith("-"):
            i += 1
        else:
            return a
    return None


def _metodo(args: list[str], curtas: tuple[str, ...], longas: tuple[str, ...]) -> str | None:
    """Método HTTP explícito: `-X POST`, `-XPOST`, `--request POST`, `--method=POST`."""
    for i, a in enumerate(args):
        if a in curtas + longas:
            return args[i + 1] if i + 1 < len(args) else None
        for opcao in longas:
            if a.startswith(opcao + "="):
                return a.split("=", 1)[1]
        for opcao in curtas:
            if a.startswith(opcao) and len(a) > len(opcao):
                return a[len(opcao):]
    return None


def _gh_api_escrita(args: list[str]) -> bool:
    """`gh api` com corpo (`-f/-F/--input` fazem POST) ou método diferente de GET."""
    corpo = any(a in ("-f", "-F", "--field", "--raw-field", "--input") or a.startswith(("-f", "-F", "--field=",
                "--raw-field=", "--input=")) for a in args)
    metodo = _metodo(args, ("-X",), ("--method",))
    return corpo or bool(metodo and metodo.upper() not in ("GET", "HEAD"))


def _curl_escrita(args: list[str]) -> bool:
    longas = ("--data", "--data-raw", "--data-binary", "--data-urlencode", "--data-ascii", "--json",
              "--form", "--form-string", "--upload-file")
    for a in args:
        if a.startswith("--"):
            if a.split("=", 1)[0] in longas:
                return True
        elif re.match(r"^-[A-Za-z]+", a):
            # Agrupadas (`-sSd`, `-sSX`): -d, -F e -T levam corpo.
            letras = re.match(r"^-([A-Za-z]+)", a).group(1)
            if set(letras.split("X")[0]) & {"d", "F", "T"}:
                return True
    metodo = _metodo(args, ("-X",), ("--request",))
    if metodo is None:
        for i, a in enumerate(args):
            m = re.match(r"^-[a-zA-WYZ]*X(.*)$", a)
            if m and not a.startswith("--"):
                metodo = m.group(1) or (args[i + 1] if i + 1 < len(args) else None)
                break
    return bool(metodo and metodo.upper() not in ("GET", "HEAD"))


def _wget_escrita(args: list[str]) -> bool:
    if any(a.split("=", 1)[0] in ("--post-data", "--post-file", "--body-data", "--body-file") for a in args):
        return True
    metodo = _metodo(args, (), ("--method",))
    return bool(metodo and metodo.upper() not in ("GET", "HEAD"))


def _chamada_http(tokens: list[str]) -> tuple[bool, bool]:
    """(faz chamada HTTP, com escrita) para um comando simples."""
    programa = Path(tokens[0]).name
    args = tokens[1:]
    if programa == "gh":
        if args[:1] == ["api"]:
            return True, _gh_api_escrita(args[1:])
        return False, False
    if programa == "curl":
        return True, _curl_escrita(args)
    if programa == "wget":
        return True, _wget_escrita(args)
    if programa in CLIENTES_HTTPIE:
        return True, True
    if RE_INTERPRETADOR.match(programa):
        return True, bool(RE_ESCRITA_SCRIPT.search(" ".join(args)))
    return False, False


def _regra_api_github(segmentos: list[list[str]], comando: str) -> str | None:
    """Dispatch de workflow protegido e aprovação de deploy pendente pela API REST.

    Olha o comando inteiro (a URL pode estar numa variável de outro segmento), mas
    só nega se algum segmento é cliente HTTP: `git commit -m` ou `grep` que citam a
    rota não são execução.
    """
    chamadas = [_chamada_http(t) for t in segmentos if t]
    if not any(http for http, _ in chamadas):
        return None
    for alvo in RE_DISPATCH.findall(comando):
        motivo = _classificar_workflow(alvo)
        if motivo:
            return f"dispatch pela API: {motivo}"
    if RE_PENDING.search(comando) and any(escrita for _, escrita in chamadas):
        return "aprovar ou rejeitar deploy pendente (environment prod) é exclusivo do dono"
    return None


def _regra_gh(args: list[str]) -> str | None:
    if args[:2] == ["workflow", "run"]:
        alvo = _primeiro_posicional(args[2:], {"-r", "--ref", "-f", "--raw-field", "-F", "--field", "-R", "--repo"})
        motivo = _classificar_workflow(alvo) if alvo else None
        if motivo:
            return f"`gh workflow run {alvo}`: {motivo}"
    if args[:2] == ["release", "create"] and len(args) > 2 and RE_TAG_PROD.match(args[2]):
        return "`gh release create vX.Y.Z` cria a tag de produção; é exclusivo do dono"
    if args[:1] == ["api"]:
        texto = " ".join(args)
        escrita = _gh_api_escrita(args[1:])
        if RE_TAG_PROD_TEXTO.search(texto) or (
            "git/refs" in texto and re.search(r"ref=refs/tags/v\d+\.\d+\.\d+(?![\w.-])", texto)
        ):
            if escrita:
                return "criar/alterar a tag de produção vX.Y.Z pela API é exclusivo do dono"
    return None


def _regra_docker(tokens: list[str], segmento: str, prod_contexto: bool = False) -> str | None:
    prod = prod_contexto or bool(RE_PROD.search(segmento))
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


def _regra_banco(segmentos: list[list[str]], comando_inteiro: str, prod_contexto: bool = False) -> str | None:
    """`dropdb` ou `DROP DATABASE` enviado a um cliente Postgres, com a prod no comando.

    Só conta quando há `psql`/`dropdb` no comando: texto de commit ou de grep que
    cite "DROP DATABASE" não é execução.
    """
    if not (prod_contexto or RE_PROD.search(comando_inteiro)):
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


def _prod_no_ambiente(cwd: str | None) -> bool:
    """A prod é o alvo implícito: `cwd` da ferramenta ou variáveis do compose no ambiente."""
    if cwd and RE_PROD.search(cwd):
        return True
    return any(RE_PROD.search(os.environ.get(v) or "") for v in ("COMPOSE_PROJECT_NAME", "COMPOSE_FILE"))


def analisar_bash(comando: str, profundidade: int = 0, cwd: str | None = None,
                  prod_externo: bool = False) -> str | None:
    """Motivo da negação, ou None.

    `prod_externo` carrega para o comando aninhado (`bash -c`, `ssh`) o fato de a prod
    já ter aparecido fora dele (ex.: `cd /opt/smartcore/prod && bash -c '…'`).
    """
    if not comando or profundidade > 3:
        return None
    segmentos = [_sem_prefixos(t) for t in _segmentos(comando)]
    # Projeto/caminho de prod em QUALQUER parte do comando (inclusive `VAR=…` que
    # `_sem_prefixos` tira e `cd` encadeado), no cwd ou herdado do comando externo.
    prod_contexto = prod_externo or bool(RE_PROD.search(comando)) or (profundidade == 0 and _prod_no_ambiente(cwd))
    motivo = _regra_banco([t for t in segmentos if t], comando, prod_contexto)
    motivo = motivo or _regra_api_github(segmentos, comando)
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
            motivo = _regra_docker([programa] + tokens[1:], segmento, prod_contexto)
        motivo = motivo or _regra_dotcontext_cli(tokens, segmento)
        if motivo:
            return motivo
        interno = _aninhado(programa, tokens[1:])
        if interno:
            motivo = analisar_bash(interno, profundidade + 1, prod_externo=prod_contexto)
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
        # Ferramentas de Actions do MCP que disparam (run_workflow, actions_run_trigger…) com
        # alvo protegido ou numérico. Leituras (list_workflow_runs, get_workflow_run) passam.
        if re.search(r"run_workflow|run_trigger|dispatch", nome) or entrada.get("method") == "run_workflow":
            for chave in ("workflow_id", "workflow", "workflow_file"):
                valor = entrada.get(chave)
                motivo = _classificar_workflow(str(valor)) if valor is not None else None
                if motivo:
                    return motivo
        if RE_PENDING.search(texto):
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
        cwd = entrada.get("cwd")
        return analisar_bash(str(dados.get("command") or ""), cwd=cwd if isinstance(cwd, str) else None)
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
