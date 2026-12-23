"""Estado da execução ponta a ponta de cada tarefa (pedido → merge na dev → relatório).

Plano 41, seção 12 (`doc_dev/planejamento/41-plano-roteamento-skills-ferramentas-externas.md`).
A continuidade (`continuidade.py`) reabre a *conversa* depois de um limite de uso;
este arquivo guarda o estado da *tarefa*, para a sessão que retoma continuar do
último passo concluído sem refazer push, merge ou espera de deploy.

Um JSON por tarefa em `.claude/roteador/execucao/<slug>.json` (pasta ignorada
pelo git; `ROTEADOR_EXECUCAO_DIR` muda o local) e o histórico em `log.jsonl`
na mesma pasta, com o texto livre mascarado pela regra do roteador.

Comandos (no Windows, `py -3` no lugar de `python3`):

    python3 .claude/hooks/execucao.py iniciar <slug> --pedido "..." --branch feature/<slug>
    python3 .claude/hooks/execucao.py passo <slug> <passo> [--sha ... --run-ci-branch ...]
    python3 .claude/hooks/execucao.py status [<slug>]
    python3 .claude/hooks/execucao.py pendentes
    python3 .claude/hooks/execucao.py verificar <slug>
    python3 .claude/hooks/execucao.py grupo <slug> <grupo> --especialista "..." --modelo opus
    python3 .claude/hooks/execucao.py retomada <slug> --especialista "..." --modelo opus [--sessao ...]

`passo` grava o passo concluído e calcula o próximo; chame logo depois de
concluir cada passo e antes de começar o seguinte. `verificar` confere o estado
contra o git e o GitHub (a fonte da verdade), avança o que já aconteceu e
aponta divergências; rode antes de agir numa retomada.

`grupo` junta execuções que o mesmo subagente conduz (ex.: as entregas de um
plano), para a retomada abrir um subagente por grupo, e não um por entrega.
`retomada` é a confirmação de que o subagente aberto pela retomada automática
recebeu a instrução de continuar: ele mesmo roda o comando como primeira ação.
Sem esse registro a continuidade não dá a execução por encaminhada.

Só biblioteca padrão. Gravação atômica (arquivo temporário + `os.replace`).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

DIR_HOOKS = Path(__file__).resolve().parent
RAIZ = DIR_HOOKS.parent.parent  # smart-agent-config/
DIR_EXECUCAO = Path(
    os.getenv("ROTEADOR_EXECUCAO_DIR") or (DIR_HOOKS.parent / "roteador" / "execucao")
)

sys.path.insert(0, str(DIR_HOOKS))
try:
    from roteador import mascarar
except Exception:  # noqa: BLE001 - sem o roteador, máscara mínima
    def mascarar(texto: str) -> str:
        return re.sub(r"\b[A-Za-z0-9_\-]{32,}\b", "<valor-longo>", texto)


# Ordem do pipeline (plano 41, §12.2). `tentativa_ci` e `bloqueado` não são passos:
# entram como campos (`tentativas_ci`, `situacao`).
PASSOS = [
    "planejado",
    "branch_criada",
    "implementado",
    "push",
    "ci_branch",
    "review",
    "merge",
    "ci_dev",
    "deploy_dev",
    "relatorio",
]
SITUACOES = ("em_andamento", "bloqueado", "aguardando_dono", "concluido")
MAX_TENTATIVAS_CI = 3
RE_SLUG = re.compile(r"^[a-z0-9][a-z0-9-]{0,79}$")


# ------------------------------------------------------------ utilidades
def agora() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def arquivo(slug: str) -> Path:
    if not RE_SLUG.match(slug):
        raise ValueError(f"slug inválido: {slug!r} (use kebab-case minúsculo)")
    return DIR_EXECUCAO / f"{slug}.json"


def proximo(passo: str | None) -> str | None:
    if passo is None:
        return PASSOS[0]
    i = PASSOS.index(passo)
    return PASSOS[i + 1] if i + 1 < len(PASSOS) else None


def ler(slug: str) -> dict | None:
    try:
        return json.loads(arquivo(slug).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def gravar(estado: dict) -> None:
    """Gravação atômica: um leitor nunca vê o arquivo pela metade."""
    DIR_EXECUCAO.mkdir(parents=True, exist_ok=True)
    estado["atualizado_em"] = agora()
    destino = arquivo(estado["slug"])
    fd, tmp = tempfile.mkstemp(prefix=f".{estado['slug']}.", suffix=".tmp", dir=DIR_EXECUCAO)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as arq:
            json.dump(estado, arq, ensure_ascii=False, indent=2)
            arq.write("\n")
        os.replace(tmp, destino)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise


def _abrir_log_privado(caminho: Path):
    """Abre o log para acréscimo com modo 600: ele cita pedidos e comandos do dono."""
    fd = os.open(caminho, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
    if hasattr(os, "fchmod"):  # arquivo antigo, criado com 644 antes desta regra
        try:
            os.fchmod(fd, 0o600)
        except OSError:
            pass
    return os.fdopen(fd, "a", encoding="utf-8")


def registrar_log(evento: str, slug: str, **dados) -> None:
    try:
        DIR_EXECUCAO.mkdir(parents=True, exist_ok=True)
        linha = {"em": agora(), "evento": evento, "slug": slug}
        linha.update({k: mascarar(v) if isinstance(v, str) else v for k, v in dados.items()})
        with _abrir_log_privado(DIR_EXECUCAO / "log.jsonl") as arq:
            arq.write(json.dumps(linha, ensure_ascii=False) + "\n")
    except OSError:
        pass


def listar() -> list[dict]:
    estados = []
    for caminho in sorted(DIR_EXECUCAO.glob("*.json")):
        try:
            estados.append(json.loads(caminho.read_text(encoding="utf-8")))
        except (OSError, ValueError):
            continue
    return estados


def pendentes() -> list[dict]:
    """Execuções que ainda pedem ação (não concluídas)."""
    return [e for e in listar() if e.get("situacao") != "concluido"]


def ativas() -> list[dict]:
    """Execuções em curso (ainda no pipeline): em andamento ou bloqueadas."""
    return [e for e in listar() if e.get("situacao") in ("em_andamento", "bloqueado")]


def _de_iso(texto) -> datetime | None:
    try:
        dt = datetime.fromisoformat(str(texto))
    except (TypeError, ValueError):
        return None
    return dt if dt.tzinfo else dt.replace(tzinfo=timezone.utc)


def encaminhada_desde(estado: dict, desde: datetime | None) -> bool:
    """A retomada já entregou a instrução de continuar a esta execução desde `desde`?"""
    enviada = _de_iso((estado.get("retomada") or {}).get("em"))
    return bool(enviada and desde and enviada >= desde)


def para_retomar(desde: datetime | None = None) -> list[dict]:
    """Execuções que a retomada automática precisa reencaminhar a um subagente.

    Só `em_andamento`: `bloqueado` e `aguardando_dono` esperam o dono, e
    `concluido` acabou. Quem já recebeu a instrução nesta janela (desde `desde`)
    fica de fora, para a mesma instrução não ser enviada duas vezes.
    """
    return [
        e for e in listar()
        if e.get("situacao") == "em_andamento" and not encaminhada_desde(e, desde)
    ]


def definir_grupo(estado: dict, grupo: str, especialista: str | None = None, modelo: str | None = None) -> dict:
    if not RE_SLUG.match(grupo):
        raise ValueError(f"grupo inválido: {grupo!r} (use kebab-case minúsculo)")
    estado["grupo"] = {"slug": grupo, "especialista": especialista, "modelo": modelo}
    return estado


def registrar_retomada(estado: dict, *, especialista: str | None = None, modelo: str | None = None,
                       subagente_id: str | None = None, sessao: str | None = None) -> dict:
    """Marca que o subagente da retomada recebeu a instrução (passo `retomada_enviada`)."""
    estado["retomada"] = {
        "em": agora(),
        "especialista": especialista,
        "modelo": modelo,
        "subagente_id": subagente_id,
        "sessao": sessao,
    }
    sub = estado.setdefault("subagente", {})
    for chave, valor in (("tipo", especialista), ("modelo", modelo), ("id", subagente_id)):
        if valor:
            sub[chave] = valor
    return estado


def resumo_pendentes(limite: int | None = 5) -> str:
    """Texto curto para o SessionStart (usado pelo `continuidade.py`). `None`: todas.

    As que estão em curso vêm primeiro e nunca são cortadas: em ordem alfabética, as
    dezenas que só esperam o dono escondiam a que estava parada.
    """
    itens = pendentes()
    if not itens:
        return ""
    em_curso = [e for e in itens if e.get("situacao") != "aguardando_dono"]
    com_dono = [e for e in itens if e.get("situacao") == "aguardando_dono"]
    com_dono.sort(key=lambda e: str(e.get("atualizado_em") or ""), reverse=True)
    blocos = []
    if em_curso:
        blocos.append(
            "[execução] Tarefas ponta a ponta em andamento (plano 41 §12). Antes de agir, rode "
            "`python3 .claude/hooks/execucao.py verificar <slug>` e continue do próximo passo, "
            "sem refazer push, merge ou deploy:\n"
            + "\n".join(
                f"- `{e.get('slug')}` ({e.get('situacao')}): concluído `{e.get('passo_concluido')}`, "
                f"próximo `{e.get('proximo_passo')}`, branch `{e.get('branch')}`"
                for e in em_curso
            )
        )
    if com_dono:
        vagas = len(com_dono) if limite is None else max(0, limite - len(em_curso))
        linhas = [
            f"- `{e.get('slug')}`: concluído `{e.get('passo_concluido')}`, branch `{e.get('branch')}`"
            for e in com_dono[:vagas]
        ]
        if len(com_dono) > vagas:
            linhas.append(f"- … e mais {len(com_dono) - vagas} (`execucao.py pendentes`)")
        blocos.append(
            f"[execução] {len(com_dono)} aguardando o dono (não reabra nem refaça):\n" + "\n".join(linhas)
        )
    return "\n".join(blocos)


# --------------------------------------------------------------- comandos
def novo_estado(slug: str, pedido: str, branch: str, **extra) -> dict:
    return {
        "slug": slug,
        "pedido": mascarar(pedido or "")[:400],
        "session_id": extra.get("session_id"),
        "subagente": {
            "tipo": extra.get("especialista"),
            "id": extra.get("subagente_id"),
            "modelo": extra.get("modelo"),
        },
        "fase_prevc": extra.get("fase"),
        "branch": branch,
        "base_sha": extra.get("base_sha"),
        "head_sha": None,
        "merge_sha": None,
        "passo_concluido": None,
        "proximo_passo": PASSOS[0],
        "tentativas_ci": 0,
        "runs": {"ci_branch": None, "ci_dev": None, "deploy_dev": None},
        "beta_tag": None,
        "deploy_implantou": None,
        "review": {"sha": None, "achados_abertos": None},
        "pendencias": [],
        "situacao": "em_andamento",
        "criado_em": agora(),
        "atualizado_em": agora(),
    }


def iniciar(slug: str, pedido: str, branch: str, **extra) -> tuple[dict, bool]:
    """Cria o estado; se já existe, devolve o existente (idempotente). (estado, criado)."""
    existente = ler(slug)
    if existente is not None:
        return existente, False
    estado = novo_estado(slug, pedido, branch, **extra)
    gravar(estado)
    registrar_log("iniciar", slug, branch=branch, pedido=estado["pedido"])
    return estado, True


def aplicar_passo(estado: dict, passo: str, **campos) -> dict:
    """Marca `passo` como concluído e grava os campos informados.

    Nunca regride: um passo anterior ao já concluído só atualiza campos (é o
    caso de voltar ao push depois de corrigir o CI).
    """
    if passo not in PASSOS:
        raise ValueError(f"passo desconhecido: {passo} (válidos: {', '.join(PASSOS)})")
    atual = estado.get("passo_concluido")
    if atual is None or PASSOS.index(passo) >= PASSOS.index(atual):
        estado["passo_concluido"] = passo
        estado["proximo_passo"] = proximo(passo)
    for chave in ("head_sha", "merge_sha", "base_sha", "beta_tag", "fase_prevc"):
        if campos.get(chave):
            estado[chave] = campos[chave]
    for chave in ("ci_branch", "ci_dev", "deploy_dev"):
        if campos.get(f"run_{chave}"):
            estado["runs"][chave] = campos[f"run_{chave}"]
    if campos.get("review_sha"):
        estado["review"] = {"sha": campos["review_sha"], "achados_abertos": campos.get("achados_abertos", 0)}
    # Limpa antes de anotar: juntas, as duas opções trocam as pendências antigas
    # pelas novas. Ao contrário, a nova sumia sem aviso.
    if campos.get("limpar_pendencias"):
        estado["pendencias"] = []
    for texto in campos.get("pendencias") or []:
        estado["pendencias"].append(mascarar(texto)[:300])
    if campos.get("tentativa_ci"):
        estado["tentativas_ci"] = int(estado.get("tentativas_ci") or 0) + 1
        if estado["tentativas_ci"] > MAX_TENTATIVAS_CI:
            estado["situacao"] = "bloqueado"
    if campos.get("situacao"):
        if campos["situacao"] not in SITUACOES:
            raise ValueError(f"situação desconhecida: {campos['situacao']}")
        estado["situacao"] = campos["situacao"]
    elif passo == "relatorio" and estado["passo_concluido"] == "relatorio" and estado["situacao"] == "em_andamento":
        estado["situacao"] = "aguardando_dono"
    return estado


# ------------------------------------------------------------- verificação
def _rodar(comando: list[str], cwd: Path, timeout: int = 60) -> tuple[int, str]:
    try:
        proc = subprocess.run(
            comando, cwd=cwd, capture_output=True, text=True, timeout=timeout, encoding="utf-8"
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        return 127, f"{type(exc).__name__}"
    return proc.returncode, (proc.stdout or "").strip()


def raiz_git(rodar=_rodar) -> Path:
    codigo, saida = rodar(["git", "rev-parse", "--show-toplevel"], RAIZ)
    return Path(saida) if codigo == 0 and saida else RAIZ


def _ancestral(rodar, cwd: Path, antigo: str, novo: str) -> bool:
    codigo, _ = rodar(["git", "merge-base", "--is-ancestor", antigo, novo], cwd)
    return codigo == 0


def _runs(rodar, cwd: Path, workflow: str, **filtro) -> list[dict]:
    comando = ["gh", "run", "list", "--workflow", workflow, "--limit", "30",
               "--json", "databaseId,headSha,status,conclusion"]
    for chave, valor in filtro.items():
        comando += [f"--{chave}", valor]
    codigo, saida = rodar(comando, cwd)
    if codigo != 0:
        return []
    try:
        return json.loads(saida or "[]")
    except ValueError:
        return []


def _run_verde_que_contem(rodar, cwd: Path, runs: list[dict], sha: str) -> dict | None:
    """Run concluído com sucesso cujo commit é `sha` ou descendente dele.

    Regra do run cancelado (plano 41 §12.2): no CI e no deploy, um push mais novo
    na mesma branch cancela/substitui o run anterior; vale o run verde de um
    commit descendente, que contém o nosso.
    """
    verdes = [r for r in runs if r.get("status") == "completed" and r.get("conclusion") == "success"]
    exato = next((r for r in verdes if r.get("headSha") == sha), None)
    if exato:
        return exato
    # O `gh run list` vem do mais novo para o mais antigo; o descendente mais
    # antigo é o mais próximo do nosso commit (o mais novo pode ser de outra tarefa).
    for run in reversed(verdes):
        if _ancestral(rodar, cwd, sha, run.get("headSha") or ""):
            return run
    return None


def _deploy_implantou(rodar, cwd: Path, run_id) -> bool | None:
    """Se o job de deploy do `deploy-dev.yml` rodou (True) ou foi pulado (False).

    O workflow passa verde mesmo quando nada muda nas imagens nem no bundle: aí o
    job "Deploy DEV …" fica `skipped` e não há beta nova.
    """
    if not run_id:
        return None
    codigo, saida = rodar(["gh", "run", "view", str(run_id), "--json", "jobs"], cwd)
    if codigo != 0:
        return None
    try:
        jobs = json.loads(saida or "{}").get("jobs", [])
    except ValueError:
        return None
    for job in jobs:
        if str(job.get("name", "")).startswith("Deploy DEV"):
            return job.get("conclusion") == "success"
    return None


def verificar(slug: str, rodar=_rodar) -> tuple[dict, list[str]]:
    """Reconcilia o estado com o git e o GitHub. Devolve (estado, observações)."""
    estado = ler(slug)
    if estado is None:
        raise FileNotFoundError(f"sem estado para `{slug}` em {DIR_EXECUCAO}")
    cwd = raiz_git(rodar)
    obs: list[str] = []
    rodar(["git", "fetch", "--quiet", "--prune", "--tags", "origin"], cwd, 120)

    provado = None  # passo mais avançado comprovado pela fonte externa
    branch = estado.get("branch")
    remoto = None
    if branch:
        codigo, saida = rodar(["git", "ls-remote", "--heads", "origin", branch], cwd)
        if codigo == 0 and saida:
            remoto = saida.split()[0]
            provado = "branch_criada"
            obs.append(f"branch remota `{branch}` em {remoto[:8]}")
        else:
            obs.append(f"branch remota `{branch}` não existe (pode já ter sido apagada após o merge)")

    head = estado.get("head_sha")
    if head and remoto and (remoto == head or _ancestral(rodar, cwd, head, remoto)):
        provado = "push"
    if head:
        run = _run_verde_que_contem(rodar, cwd, _runs(rodar, cwd, "ci.yml", branch=branch or ""), head)
        if run:
            estado["runs"]["ci_branch"] = run.get("databaseId")
            provado = "ci_branch"
        if _ancestral(rodar, cwd, head, "origin/dev"):
            codigo, saida = rodar(
                ["git", "log", "origin/dev", "--merges", "--ancestry-path", "--reverse",
                 "--format=%H", f"^{head}"], cwd,
            )
            merge = saida.splitlines()[0] if codigo == 0 and saida else None
            if merge and not estado.get("merge_sha"):
                estado["merge_sha"] = merge
            provado = "merge"
            obs.append(f"head {head[:8]} já está na origin/dev")

    merge_sha = estado.get("merge_sha")
    if merge_sha and _ancestral(rodar, cwd, merge_sha, "origin/dev"):
        if PASSOS.index(provado or "planejado") < PASSOS.index("merge"):
            provado = "merge"
        run = _run_verde_que_contem(rodar, cwd, _runs(rodar, cwd, "ci.yml", branch="dev"), merge_sha)
        if run:
            estado["runs"]["ci_dev"] = run.get("databaseId")
            provado = "ci_dev"
            dep = _run_verde_que_contem(
                rodar, cwd, _runs(rodar, cwd, "deploy-dev.yml", branch="dev"), merge_sha
            )
            if dep:
                estado["runs"]["deploy_dev"] = dep.get("databaseId")
                provado = "deploy_dev"
                estado["deploy_implantou"] = _deploy_implantou(rodar, cwd, dep.get("databaseId"))
                if estado["deploy_implantou"] is False:
                    obs.append(
                        "Deploy → DEV verde sem implantar (job de deploy pulado: só ferramental/docs "
                        "mudou); sem beta nova, nada a levar para prod"
                    )
        codigo, saida = rodar(["git", "tag", "--contains", merge_sha, "--list", "v*-beta.*"], cwd)
        if codigo == 0 and saida:
            tags = sorted(saida.split(), key=lambda t: [int(n) for n in re.findall(r"\d+", t)])
            estado["beta_tag"] = tags[0]
            obs.append(f"beta que contém o merge: {tags[0]}")

    atual = estado.get("passo_concluido")
    if provado and (atual is None or PASSOS.index(provado) > PASSOS.index(atual)):
        obs.append(f"estado atrasado: `{atual}` → `{provado}` (comprovado no git/GitHub)")
        estado["passo_concluido"] = provado
        estado["proximo_passo"] = proximo(provado)
    elif atual in PASSOS and provado and PASSOS.index(provado) < PASSOS.index(atual):
        # Review e relatório não têm prova externa; só aponta divergência nos passos que têm.
        if atual in ("merge", "ci_dev", "deploy_dev") and PASSOS.index(provado) < PASSOS.index("merge"):
            obs.append(f"DIVERGÊNCIA: estado diz `{atual}`, mas o merge não aparece na origin/dev")
    # O próximo passo sempre deriva do último concluído (arquivo editado à mão ou antigo).
    estado["proximo_passo"] = proximo(estado.get("passo_concluido"))
    gravar(estado)
    registrar_log("verificar", slug, passo=estado["passo_concluido"], observacoes=len(obs))
    return estado, obs


# ------------------------------------------------------------------ CLI
def _imprimir(dados) -> None:
    print(json.dumps(dados, ensure_ascii=False, indent=2))


def main(argv: list[str] | None = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="Estado da execução ponta a ponta (plano 41 §12).")
    sub = parser.add_subparsers(dest="comando", required=True)

    p = sub.add_parser("iniciar")
    p.add_argument("slug")
    p.add_argument("--pedido", default="")
    p.add_argument("--branch", required=True)
    p.add_argument("--fase")
    p.add_argument("--especialista")
    p.add_argument("--modelo")
    p.add_argument("--subagente-id")
    p.add_argument("--session-id")
    p.add_argument("--base-sha")

    p = sub.add_parser("passo")
    p.add_argument("slug")
    p.add_argument("passo", choices=PASSOS)
    p.add_argument("--sha", dest="head_sha")
    p.add_argument("--merge-sha")
    p.add_argument("--base-sha")
    p.add_argument("--beta-tag")
    p.add_argument("--fase", dest="fase_prevc")
    p.add_argument("--run-ci-branch", type=int)
    p.add_argument("--run-ci-dev", type=int)
    p.add_argument("--run-deploy-dev", type=int)
    p.add_argument("--review-sha")
    p.add_argument("--achados-abertos", type=int, default=0)
    p.add_argument("--pendencia", action="append", dest="pendencias")
    p.add_argument("--limpar-pendencias", action="store_true")
    p.add_argument("--tentativa-ci", action="store_true", help="conta uma tentativa de correção do CI")
    p.add_argument("--situacao", choices=SITUACOES)

    p = sub.add_parser("status")
    p.add_argument("slug", nargs="?")
    sub.add_parser("pendentes")
    p = sub.add_parser("verificar")
    p.add_argument("slug")
    p = sub.add_parser("grupo", help="junta a execução a um grupo conduzido por um só subagente")
    p.add_argument("slug")
    p.add_argument("grupo")
    p.add_argument("--especialista")
    p.add_argument("--modelo")
    p = sub.add_parser("retomada", help="confirma que o subagente da retomada recebeu a instrução")
    p.add_argument("slug")
    p.add_argument("--especialista")
    p.add_argument("--modelo")
    p.add_argument("--subagente-id")
    p.add_argument("--sessao")

    args = parser.parse_args(argv)
    try:
        if args.comando == "iniciar":
            estado, criado = iniciar(
                args.slug, args.pedido, args.branch, fase=args.fase, especialista=args.especialista,
                modelo=args.modelo, subagente_id=args.subagente_id, session_id=args.session_id,
                base_sha=args.base_sha,
            )
            print("criado" if criado else "já existia (nada alterado)")
            _imprimir(estado)
        elif args.comando == "passo":
            estado = ler(args.slug)
            if estado is None:
                print(f"sem estado para `{args.slug}`; rode `iniciar` antes", file=sys.stderr)
                return 1
            campos = {k: v for k, v in vars(args).items() if k not in ("comando", "slug", "passo")}
            aplicar_passo(estado, args.passo, **campos)
            gravar(estado)
            registrar_log("passo", args.slug, passo=args.passo, situacao=estado["situacao"],
                          tentativas_ci=estado["tentativas_ci"])
            _imprimir(estado)
            if estado["situacao"] == "bloqueado":
                print(f"BLOQUEADO: {estado['tentativas_ci']} tentativas de CI (máximo {MAX_TENTATIVAS_CI}); "
                      "pare e relate ao dono com o log resumido e mascarado.", file=sys.stderr)
        elif args.comando == "status":
            _imprimir(ler(args.slug) if args.slug else listar())
        elif args.comando == "pendentes":
            texto = resumo_pendentes(limite=None)
            print(texto or "nenhuma execução pendente")
        elif args.comando in ("grupo", "retomada"):
            estado = ler(args.slug)
            if estado is None:
                print(f"sem estado para `{args.slug}`; rode `iniciar` antes", file=sys.stderr)
                return 1
            if args.comando == "grupo":
                definir_grupo(estado, args.grupo, args.especialista, args.modelo)
                gravar(estado)
                registrar_log("grupo", args.slug, grupo=args.grupo)
            else:
                registrar_retomada(estado, especialista=args.especialista, modelo=args.modelo,
                                   subagente_id=args.subagente_id, sessao=args.sessao)
                gravar(estado)
                registrar_log("retomada_enviada", args.slug, especialista=args.especialista or "",
                              sessao=args.sessao or "", passo=estado.get("passo_concluido"))
            _imprimir(estado)
        elif args.comando == "verificar":
            estado, obs = verificar(args.slug)
            for linha in obs:
                print(f"- {linha}")
            print(f"passo concluído: {estado['passo_concluido']} · próximo: {estado['proximo_passo']} "
                  f"· situação: {estado['situacao']}")
    except (ValueError, FileNotFoundError) as exc:
        print(f"erro: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
