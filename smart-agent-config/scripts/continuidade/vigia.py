"""Vigia dos serviços críticos do VPS (timer systemd a cada 5 min, sem chamada de API).

Pedido do dono (10/12): "fique monitorando com um time para reiniciar o serviço caso
pare por algum motivo". Cada ciclo é local (systemctl, docker ps e leitura de JSON) e
termina em segundos. Três frentes:

1. **Units críticas** (`UNIDADES`): timer e serviço da continuidade, `claude-rc`,
   `docker` e o runner do GitHub (`actions.runner.*`). Unit inativa ou em falha é
   reiniciada, no máximo `MAX_REINICIOS_HORA` vezes por hora cada; passou disso, só
   registra. O `roteador-continuidade.service` é `oneshot` (fica `inactive` entre
   execuções, e isso é saudável): em falha, só `reset-failed`, e o timer o roda de novo.
   Unit desabilitada de propósito (`systemctl disable`) não é religada.
2. **Containers** dos projetos Smart Core: `unhealthy`, `restarting`, `dead` e `exited`
   com código diferente de zero são **só registrados** (na mudança de estado). O vigia
   nunca reinicia nem derruba container, de prod ou de dev.
3. **Execuções ponta a ponta** (`.claude/roteador/execucao/*.json`, do `execucao.py`):
   `em_andamento` sem progresso há mais de `PARADA_MIN` minutos vira aviso pelo canal da
   continuidade (`continuidade.avisar`: entra na próxima mensagem/`SessionStart` das
   sessões do projeto, no log dela e no journal). **Não** há retomada aqui: quem reabre
   conversa é só o `roteador-continuidade` (duas escritas no mesmo transcript perdem
   mensagens). Progresso = o mais recente entre `atualizado_em`, a última escrita nos
   transcripts da sessão e do subagente registrados na execução e a dos transcripts de
   quem a conduz (`_condutores_ativos`): quase nenhuma execução registra esses ids, e a
   retomada automática conduz por outra sessão.

Instalado por `instalar-vigia-vps.sh` em `/usr/local/lib/smartcore-vigia/vigia.py`.
Pausa: `touch /var/lib/smartcore-vigia/pausado` (registra, mas não reinicia nada).
Estado e log em `/var/lib/smartcore-vigia/` (ou `SMARTCORE_VIGIA_DIR`): `estado.json`,
`log.jsonl` (eventos, modo 600, rotação em 1 MB) e `status.txt` (resumo do último ciclo).

    python3 /usr/local/lib/smartcore-vigia/vigia.py --verificar [--seco]   # ciclo; --seco não age
    python3 /usr/local/lib/smartcore-vigia/vigia.py --status               # último ciclo + eventos

Só biblioteca padrão.
"""

from __future__ import annotations

import fnmatch
import json
import os
import re
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path
from typing import Callable

# smart-agent-config/ do espelho. A unit roda uma cópia instalada em
# /usr/local/lib/smartcore-vigia/ (o espelho pode estar em outra branch, sem este
# arquivo) e aponta a raiz por `SMARTCORE_AGENT_CONFIG`.
RAIZ = Path(os.getenv("SMARTCORE_AGENT_CONFIG") or Path(__file__).resolve().parents[2])
DIR_HOOKS = RAIZ / ".claude" / "hooks"
DIR_ESTADO = Path(os.getenv("SMARTCORE_VIGIA_DIR") or "/var/lib/smartcore-vigia")
DIR_EXECUCAO = Path(os.getenv("ROTEADOR_EXECUCAO_DIR") or (RAIZ / ".claude" / "roteador" / "execucao"))
DIR_PROJETOS = Path(os.getenv("CLAUDE_CONFIG_DIR") or (Path.home() / ".claude")) / "projects"

# `nome` exato ou `padrao` (fnmatch sobre as units carregadas). Tipos:
# timer/servico precisam estar `active`; oneshot só não pode estar `failed`.
UNIDADES = [
    {"nome": "roteador-continuidade.timer", "tipo": "timer"},
    {"nome": "roteador-continuidade.service", "tipo": "oneshot"},
    {"nome": "claude-rc.service", "tipo": "servico"},
    {"nome": "docker.service", "tipo": "servico"},
    {"padrao": "actions.runner.*.service", "tipo": "servico"},
]
MAX_REINICIOS_HORA = 3
PARADA_MIN = 30
RELEMBRAR_H = 6  # execução que segue parada recebe novo aviso depois disto
CONTINUIDADE_ATRASADA_MIN = 20  # timer a cada 5 min: 4 ciclos sem verificação
PREFIXOS_COMPOSE = ("smart-core", "releases-stack")
TIMEOUT_REINICIO_S = 150
ESTADOS_TRANSITORIOS = {"activating", "deactivating", "reloading", "refreshing"}
# `disabled`/`masked` = alguém desligou de propósito: o vigia registra e não religa.
ARQUIVO_DESLIGADO = {"disabled", "masked", "masked-runtime"}

Rodar = Callable[[list[str], int], tuple[int, str]]
# Modo seco (`--verificar --seco`): só diz o que faria, sem gravar log nem estado.
_SECO = False


# ------------------------------------------------------------ utilidades
def agora() -> datetime:
    return datetime.now(timezone.utc)


def iso(dt: datetime | None) -> str | None:
    return dt.astimezone(timezone.utc).isoformat(timespec="seconds") if dt else None


def de_iso(texto) -> datetime | None:
    if not texto or not isinstance(texto, str):
        return None
    try:
        dt = datetime.fromisoformat(texto[:-1] + "+00:00" if texto.endswith("Z") else texto)
    except ValueError:
        return None
    return dt if dt.tzinfo else dt.replace(tzinfo=timezone.utc)


def hora_local(dt: datetime | None) -> str:
    return dt.astimezone().strftime("%d/%m %H:%M") if dt else "?"


def rodar_padrao(comando: list[str], timeout: int = 30) -> tuple[int, str]:
    try:
        proc = subprocess.run(
            comando, capture_output=True, text=True, encoding="utf-8", errors="replace",
            timeout=timeout, check=False, stdin=subprocess.DEVNULL,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        return 127, type(exc).__name__
    return proc.returncode, (proc.stdout or "").strip()


def escrever(texto: str) -> None:
    """Uma linha no stdout: no VPS vai para o journal (`journalctl -u smartcore-vigia`)."""
    print(f"vigia: {texto}", flush=True)


# ------------------------------------------------------------ estado e log
def ler_estado() -> dict:
    try:
        estado = json.loads((DIR_ESTADO / "estado.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        estado = {}
    for chave in ("reinicios", "limite_avisado", "containers", "execucoes"):
        if not isinstance(estado.get(chave), dict):
            estado[chave] = {}
    return estado


def _gravar_privado(caminho: Path, texto: str) -> None:
    tmp = caminho.with_name(f".{caminho.name}.{os.getpid()}.tmp")
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as arq:
        arq.write(texto)
    os.replace(tmp, caminho)


def gravar_estado(estado: dict) -> None:
    DIR_ESTADO.mkdir(parents=True, exist_ok=True)
    _gravar_privado(DIR_ESTADO / "estado.json", json.dumps(estado, ensure_ascii=False, indent=1) + "\n")


def registrar(evento: str, **dados) -> None:
    """Evento no `log.jsonl` (600) e no journal. Nada de segredo passa por aqui."""
    linha = {"em": iso(agora()), "evento": evento} | dados
    escrever(f"{evento} " + " ".join(f"{k}={v}" for k, v in dados.items()))
    if _SECO:
        return
    try:
        DIR_ESTADO.mkdir(parents=True, exist_ok=True)
        log = DIR_ESTADO / "log.jsonl"
        if log.exists() and log.stat().st_size > 1_000_000:
            os.replace(log, log.with_name("log.1.jsonl"))
        fd = os.open(log, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
        with os.fdopen(fd, "a", encoding="utf-8") as arq:
            arq.write(json.dumps(linha, ensure_ascii=False) + "\n")
    except OSError:
        pass


# ------------------------------------------------------------ units
def propriedades(unit: str, rodar: Rodar) -> dict:
    codigo, saida = rodar(
        ["systemctl", "show", unit, "--property=LoadState,ActiveState,SubState,UnitFileState"], 30
    )
    if codigo != 0:
        return {}
    return dict(linha.split("=", 1) for linha in saida.splitlines() if "=" in linha)


def expandir_unidades(unidades: list[dict], rodar: Rodar) -> list[dict]:
    """Troca cada `padrao` pelas units carregadas que casam com ele."""
    lista: list[dict] = []
    carregadas: list[str] | None = None
    for u in unidades:
        if "nome" in u:
            lista.append(dict(u))
            continue
        if carregadas is None:
            codigo, saida = rodar(
                ["systemctl", "list-units", "--all", "--plain", "--no-legend", "--type=service,timer"], 30
            )
            carregadas = [linha.split()[0] for linha in saida.splitlines() if linha.split()] if codigo == 0 else []
        achadas = sorted(n for n in carregadas if fnmatch.fnmatchcase(n, u["padrao"]))
        if not achadas:
            lista.append({"nome": u["padrao"], "tipo": u["tipo"], "ausente": True})
        lista.extend({"nome": n, "tipo": u["tipo"]} for n in achadas)
    return lista


def decidir_unidade(tipo: str, props: dict) -> str:
    """ok | reiniciar | reset_failed | transitorio | desligada | ausente."""
    if props.get("LoadState") != "loaded":
        return "ausente"
    ativo = props.get("ActiveState", "")
    if ativo in ESTADOS_TRANSITORIOS:
        return "transitorio"
    if tipo == "oneshot":
        return "reset_failed" if ativo == "failed" else "ok"
    if ativo == "active":
        return "ok"
    if props.get("UnitFileState") in ARQUIVO_DESLIGADO:
        return "desligada"
    return "reiniciar"


def reinicios_na_ultima_hora(estado: dict, unit: str, momento: datetime) -> list[str]:
    janela = momento - timedelta(hours=1)
    recentes = [t for t in estado["reinicios"].get(unit, []) if (de_iso(t) or momento) > janela]
    if recentes:
        estado["reinicios"][unit] = recentes
    else:
        estado["reinicios"].pop(unit, None)
    return recentes


def vigiar_unidades(estado: dict, rodar: Rodar, *, seco: bool, pausado: bool) -> list[str]:
    momento = agora()
    resumo: list[str] = []
    for u in expandir_unidades(UNIDADES, rodar):
        unit = u["nome"]
        props = {} if u.get("ausente") else propriedades(unit, rodar)
        decisao = decidir_unidade(u["tipo"], props)
        situacao = f"{props.get('ActiveState', '?')}/{props.get('SubState', '?')}"
        resumo.append(f"{unit}: {situacao} -> {decisao}")
        if decisao in ("ok", "transitorio"):
            continue
        if decisao in ("ausente", "desligada"):
            # Registra uma vez por hora para não encher o log a cada 5 min.
            if _avisar_uma_vez_por_hora(estado, f"{decisao}:{unit}", momento):
                registrar(f"unit_{decisao}", unit=unit, estado=situacao)
            continue
        if seco or pausado:
            # Pausado dura horas: uma linha por hora por unit, não uma a cada 5 min.
            if seco or _avisar_uma_vez_por_hora(estado, f"pausado:{unit}", momento):
                registrar("unit_caida_sem_acao", unit=unit, estado=situacao, motivo="seco" if seco else "pausado")
            continue
        if decisao == "reset_failed":
            codigo, _ = rodar(["systemctl", "reset-failed", unit], 30)
            registrar("unit_reset_failed", unit=unit, estado=situacao, ok=codigo == 0)
            continue
        recentes = reinicios_na_ultima_hora(estado, unit, momento)
        if len(recentes) >= MAX_REINICIOS_HORA:
            if _avisar_uma_vez_por_hora(estado, f"limite:{unit}", momento):
                registrar("unit_limite_reinicios", unit=unit, estado=situacao, reinicios_1h=len(recentes))
            continue
        tentativa = len(recentes) + 1  # antes do append: `recentes` é a lista do estado
        estado["reinicios"].setdefault(unit, []).append(iso(momento))
        if props.get("ActiveState") == "failed":
            # Unit que estourou o StartLimitBurst (`start-limit-hit`) recusa até o
            # `restart` manual enquanto o contador não for zerado.
            rodar(["systemctl", "reset-failed", unit], 30)
        codigo, saida = rodar(["systemctl", "restart", unit], TIMEOUT_REINICIO_S)
        depois = propriedades(unit, rodar)
        registrar(
            "unit_reiniciada",
            unit=unit,
            antes=situacao,
            depois=f"{depois.get('ActiveState', '?')}/{depois.get('SubState', '?')}",
            ok=codigo == 0 and depois.get("ActiveState") in ("active", "activating"),
            tentativa_1h=tentativa,
            erro=saida[-200:] if codigo != 0 else None,
        )
    return resumo


def _avisar_uma_vez_por_hora(estado: dict, chave: str, momento: datetime) -> bool:
    ultimo = de_iso(estado["limite_avisado"].get(chave))
    if ultimo and momento - ultimo < timedelta(hours=1):
        return False
    estado["limite_avisado"][chave] = iso(momento)
    return True


# ------------------------------------------------------------ containers
RE_SAIDA = re.compile(r"^Exited \((-?\d+)\)")


def problema_container(estado_docker: str, status: str) -> str | None:
    """Rótulo do problema, ou None se o container está bem (exited 0 é job que terminou)."""
    if estado_docker == "running":
        return "unhealthy" if "(unhealthy)" in status else None
    if estado_docker in ("restarting", "dead"):
        return estado_docker
    if estado_docker == "exited":
        m = RE_SAIDA.match(status)
        codigo = int(m.group(1)) if m else None
        return None if codigo == 0 else f"exited({codigo if codigo is not None else '?'})"
    return None


def vigiar_containers(estado: dict, rodar: Rodar) -> list[str]:
    """Só registra. Nunca reinicia container (prod ou dev): quem decide é o deploy/dono."""
    codigo, saida = rodar(
        [
            "docker", "ps", "-a", "--format",
            '{{.Names}}\t{{.State}}\t{{.Status}}\t{{.Label "com.docker.compose.project"}}',
        ],
        30,
    )
    if codigo != 0:
        registrar("docker_indisponivel", detalhe=saida[-200:])
        return ["docker ps falhou"]
    atuais: dict[str, str] = {}
    for linha in saida.splitlines():
        partes = linha.split("\t")
        if len(partes) < 4 or not partes[3].startswith(PREFIXOS_COMPOSE):
            continue
        nome, est, status, projeto = partes[:4]
        problema = problema_container(est, status)
        if problema:
            atuais[nome] = problema
            if estado["containers"].get(nome) != problema:
                registrar("container_com_problema", container=nome, projeto=projeto, problema=problema, status=status)
    for nome, problema in estado["containers"].items():
        if nome not in atuais:
            registrar("container_normalizado", container=nome, problema_anterior=problema)
    estado["containers"] = atuais
    return [f"{n}: {p}" for n, p in sorted(atuais.items())]


# ------------------------------------------------------------ execuções
def _mtime(caminho: Path) -> datetime | None:
    try:
        return datetime.fromtimestamp(caminho.stat().st_mtime, tz=timezone.utc)
    except OSError:
        return None


def ultima_atividade(execucao: dict, dir_projetos: Path = DIR_PROJETOS) -> datetime | None:
    """O mais recente entre `atualizado_em` e os transcripts da sessão e do subagente."""
    marcas = [de_iso(execucao.get("atualizado_em"))]
    sid = execucao.get("session_id")
    sub = (execucao.get("subagente") or {}).get("id")
    if sid and re.fullmatch(r"[A-Za-z0-9_-]+", str(sid)):
        marcas += [_mtime(p) for p in dir_projetos.glob(f"*/{sid}.jsonl")]
    if sub and re.fullmatch(r"[A-Za-z0-9_-]+", str(sub)):
        marcas += [_mtime(p) for p in dir_projetos.glob(f"*/*/subagents/agent-{sub}.jsonl")]
    validas = [m for m in marcas if m]
    return max(validas) if validas else None


def _conduz(transcript: Path, slugs: set[str]) -> bool:
    """O dono deste transcript gravou passo de alguma destas execuções?

    Só vale comando de terminal com `iniciar`/`passo`/`retomada` e o slug: quem apenas
    cita a execução (coordenador, auditoria, `verificar`) não a faz andar.
    """
    nome = rf"(?:{'|'.join(re.escape(s) for s in sorted(slugs))})(?![\w-])"
    verbo = r"(?<![\w-])(?:iniciar|passo|retomada)\s+[\"']?"
    citado = re.compile(rf"(?<![\w-]){nome}")
    direto = re.compile(verbo + nome)
    # Por variável: `for s in a b; do … passo "$s"` ou `S=a; … passo $S`.
    por_variavel = re.compile(verbo + r"\$")
    atribuido = re.compile(rf"(?:\bfor\s+\w+\s+in\s(?:[^;\n]*[\s\"'])?|\b\w+=[\"']?){nome}")
    try:
        with transcript.open(encoding="utf-8", errors="replace") as arq:
            for linha in arq:
                if '"tool_use"' not in linha or not citado.search(linha):
                    continue
                try:
                    conteudo = json.loads(linha)["message"]["content"]
                except (ValueError, KeyError, TypeError):
                    continue
                for bloco in conteudo if isinstance(conteudo, list) else []:
                    if not isinstance(bloco, dict) or bloco.get("type") != "tool_use":
                        continue
                    entrada = bloco.get("input")
                    comando = entrada.get("command") if isinstance(entrada, dict) else None
                    if not isinstance(comando, str) or "execucao" not in comando:
                        continue
                    if direto.search(comando) or (por_variavel.search(comando) and atribuido.search(comando)):
                        return True
    except OSError:
        pass
    return False


def _condutores_ativos(slugs: set[str], desde: datetime, dir_projetos: Path) -> datetime | None:
    """Última escrita de um transcript, mexido depois de `desde`, que conduz os `slugs`.

    Do mais novo para o mais antigo: o primeiro que conduz já é a resposta, e só são
    lidos arquivos recentes (o ciclo segue em segundos).
    """
    recentes = []
    for modelo in ("*/*.jsonl", "*/*/subagents/agent-*.jsonl"):
        for caminho in dir_projetos.glob(modelo):
            quando = _mtime(caminho)
            if quando and quando > desde:
                recentes.append((quando, caminho))
    for quando, caminho in sorted(recentes, reverse=True):
        if _conduz(caminho, slugs):
            return quando
    return None


def execucao_parada(
    execucao: dict,
    momento: datetime,
    dir_projetos: Path = DIR_PROJETOS,
    slugs: set[str] | None = None,
) -> datetime | None:
    """Devolve a última atividade se a execução está `em_andamento` e parada; senão None.

    `slugs`: a execução e as que dividem a branch com ela (um pipeline só).
    """
    if execucao.get("situacao") != "em_andamento":
        return None  # aguardando_dono, concluido e bloqueado esperam o dono, não o vigia
    ultima = ultima_atividade(execucao, dir_projetos)
    limite = momento - timedelta(minutes=PARADA_MIN)
    if ultima is None or ultima >= limite:
        return None
    # Só procura quem conduz quando o resto diz "parada": é a parte que lê transcripts.
    if slugs and _condutores_ativos(slugs, limite, dir_projetos):
        return None
    return ultima


def _continuidade():
    """Módulo `continuidade.py` (canal único de aviso/retomada). None se não carregar."""
    try:
        sys.path.insert(0, str(DIR_HOOKS))
        import continuidade  # noqa: PLC0415 - só quando há o que sinalizar

        return continuidade
    except Exception:  # noqa: BLE001
        return None


def sinalizar_pela_continuidade(execucao: dict, texto: str) -> str:
    """Aviso pelo canal existente. Devolve `avisado`, `coberta` (a continuidade já vai
    retomar a sessão dela) ou `sem_continuidade`. Não dispara retomada nenhuma."""
    mod = _continuidade()
    if mod is None:
        return "sem_continuidade"
    sid = execucao.get("session_id")
    with mod.estado_travado() as estado:
        sessao = estado["sessoes"].get(sid) if sid else None
        if sessao and sessao.get("situacao") in ("limite", "retomando"):
            return "coberta"
        # Sem sessão gravada (o comum), quem decide se a execução entra na retomada de
        # uma sessão parada por limite é a própria continuidade.
        for outra in estado["sessoes"].values() if not sid else ():
            if outra.get("situacao") in ("limite", "retomando") and any(
                e.get("slug") == execucao.get("slug") for e in mod.execucoes_para_retomar(outra)
            ):
                return "coberta"
        cwd = (sessao or {}).get("cwd_projeto") or (sessao or {}).get("cwd") or str(RAIZ)
        mod.avisar(estado, mod.carregar_config(), cwd, texto)
    return "avisado"


def vigiar_execucoes(
    estado: dict,
    *,
    seco: bool,
    sinalizar: Callable[[dict, str], str] = sinalizar_pela_continuidade,
    dir_execucao: Path | None = None,
    dir_projetos: Path | None = None,
) -> list[str]:
    momento = agora()
    pasta = dir_execucao or DIR_EXECUCAO
    resumo: list[str] = []
    vistos: set[str] = set()
    execucoes: list[tuple[str, dict]] = []
    por_branch: dict[str, set[str]] = {}
    for caminho in sorted(pasta.glob("*.json")):
        try:
            execucao = json.loads(caminho.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        slug = str(execucao.get("slug") or caminho.stem)
        execucoes.append((slug, execucao))
        if execucao.get("situacao") == "em_andamento" and execucao.get("branch"):
            por_branch.setdefault(execucao["branch"], set()).add(slug)
    for slug, execucao in execucoes:
        slugs = {slug} | por_branch.get(execucao.get("branch") or "", set())
        ultima = execucao_parada(execucao, momento, dir_projetos or DIR_PROJETOS, slugs)
        if ultima is None:
            continue
        vistos.add(slug)
        minutos = int((momento - ultima).total_seconds() // 60)
        resumo.append(f"{slug}: parada há {minutos} min (próximo {execucao.get('proximo_passo')})")
        anterior = estado["execucoes"].get(slug) or {}
        sinalizado = de_iso(anterior.get("sinalizado_em"))
        mesma_parada = anterior.get("ultima_atividade") == iso(ultima)
        # "coberta" não avisou ninguém: reavalia a cada ciclo, porque a retomada pode
        # terminar sem mexer na execução e aí o aviso é devido.
        coberta = mesma_parada and anterior.get("canal") == "coberta"
        if (
            mesma_parada and not coberta and sinalizado
            and momento - sinalizado < timedelta(hours=RELEMBRAR_H)
        ):
            continue
        texto = (
            f"[vigia] execução `{slug}` sem progresso desde {hora_local(ultima)} ({minutos} min): "
            f"passo concluído `{execucao.get('passo_concluido')}`, próximo `{execucao.get('proximo_passo')}`, "
            f"branch `{execucao.get('branch')}`. Retome com `python3 .claude/hooks/execucao.py verificar {slug}` "
            "e continue do próximo passo (subagente parado: SendMessage ao mesmo agente). "
            "Se a sessão parou por limite, a continuidade já a retoma sozinha."
        )
        if seco:
            registrar("execucao_parada_sem_acao", slug=slug, minutos=minutos, motivo="seco")
            continue
        try:
            canal = sinalizar(execucao, texto)
        except Exception as exc:  # noqa: BLE001 - o aviso não pode derrubar o ciclo
            canal = f"erro:{type(exc).__name__}"
        if coberta and canal == "coberta":
            continue  # nada mudou: sem linha nova no log
        estado["execucoes"][slug] = {"ultima_atividade": iso(ultima), "sinalizado_em": iso(momento), "canal": canal}
        registrar(
            "execucao_parada",
            slug=slug,
            minutos=minutos,
            proximo=execucao.get("proximo_passo"),
            canal=canal,
        )
    for slug in list(estado["execucoes"]):
        if slug not in vistos:
            registrar("execucao_retomou_ou_saiu", slug=slug)
            del estado["execucoes"][slug]
    return resumo


def continuidade_atrasada(momento: datetime, rodar: Rodar = rodar_padrao) -> str | None:
    """O timer da continuidade pode estar `active` e mesmo assim não rodar: confere a marca.

    A retomada roda dentro do próprio serviço e pode levar horas; nesse tempo ele fica
    `activating` e a marca não anda. Não é atraso: o `TimeoutStartSec` da unit limita.
    """
    if propriedades("roteador-continuidade.service", rodar).get("ActiveState") in ESTADOS_TRANSITORIOS:
        return None
    mod = _continuidade()
    if mod is None:
        return None
    try:
        ultima = de_iso(mod.ler_estado().get("ultima_verificacao"))
    except Exception:  # noqa: BLE001
        return None
    if ultima and momento - ultima > timedelta(minutes=CONTINUIDADE_ATRASADA_MIN):
        return iso(ultima)
    return None


# ------------------------------------------------------------ ciclo
def ciclo(rodar: Rodar = rodar_padrao, *, seco: bool = False) -> int:
    global _SECO
    _SECO = seco
    estado = ler_estado()
    momento = agora()
    pausado = (DIR_ESTADO / "pausado").exists()
    units = vigiar_unidades(estado, rodar, seco=seco, pausado=pausado)
    containers = vigiar_containers(estado, rodar)
    execucoes = vigiar_execucoes(estado, seco=seco)
    atraso = continuidade_atrasada(momento, rodar)
    if atraso and _avisar_uma_vez_por_hora(estado, "continuidade_atrasada", momento):
        registrar("continuidade_atrasada", ultima_verificacao=atraso)
    estado["ultimo_ciclo"] = iso(momento)
    linhas = [
        f"último ciclo: {hora_local(momento)}{' (PAUSADO: não reinicia)' if pausado else ''}"
        f"{' (seco)' if seco else ''}",
        "units:", *[f"  {u}" for u in units],
        f"containers com problema (só registro): {len(containers)}", *[f"  {c}" for c in containers],
        f"execuções paradas > {PARADA_MIN} min: {len(execucoes)}", *[f"  {e}" for e in execucoes],
    ]
    if atraso:
        linhas.append(f"ATENÇÃO: continuidade sem verificar desde {atraso}")
    if not seco:
        gravar_estado(estado)
        _gravar_privado(DIR_ESTADO / "status.txt", "\n".join(linhas) + "\n")
    escrever(
        f"ciclo ok: {sum(1 for u in units if u.endswith('-> ok'))}/{len(units)} units ok, "
        f"{len(containers)} container(s) com problema, {len(execucoes)} execução(ões) parada(s)"
        f"{' [seco]' if seco else ''}{' [pausado]' if pausado else ''}"
    )
    if seco:
        print("\n".join(linhas))
    return 0


def mostrar_status() -> int:
    try:
        print((DIR_ESTADO / "status.txt").read_text(encoding="utf-8"), end="")
    except OSError:
        print("vigia: sem status ainda (o timer não rodou?)")
    try:
        ultimas = (DIR_ESTADO / "log.jsonl").read_text(encoding="utf-8").splitlines()[-10:]
    except OSError:
        ultimas = []
    if ultimas:
        print("últimos eventos:")
        for linha in ultimas:
            print(f"  {linha}")
    return 0


def main(argv: list[str]) -> int:
    if argv[:1] == ["--verificar"]:
        try:
            return ciclo(seco="--seco" in argv)
        except Exception as exc:  # noqa: BLE001 - registra e sai; o timer tenta de novo
            registrar("erro_vigia", erro=f"{type(exc).__name__}: {str(exc)[:200]}")
            return 1
    if argv[:1] == ["--status"]:
        return mostrar_status()
    print("uso: vigia.py --verificar [--seco] | --status")
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
