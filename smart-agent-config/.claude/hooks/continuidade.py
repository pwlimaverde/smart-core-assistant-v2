"""Continuidade após limite de uso (ganchos + verificador do agendador).

Peça complementar do roteador (`roteador.py`). Dois papéis no mesmo arquivo:

1. Gancho do Claude Code (sem argumentos, JSON no stdin), registrado em
   `UserPromptSubmit`, `SessionStart`, `Stop`, `StopFailure` e `Notification`:
   - `UserPromptSubmit` guarda o último pedido (mascarado) da sessão;
   - `Stop` marca a tarefa como concluída;
   - `StopFailure` com erro retomável (`rate_limit`, `server_error`) marca a
     sessão como parada por limite e calcula quando retomar;
   - `Notification` `quota_auto_resume_fired` indica que o próprio Claude Code
     retomou (auto-continue nativo da sessão interativa): cancela a nossa;
   - `UserPromptSubmit`/`SessionStart` injetam os avisos pendentes (limite
     detectado, retomada feita, desistência) para o coordenador saber;
   - `SessionStart`/`CwdChanged` mandam a sessão vigiar o arquivo de sinal dela, e
     `FileChanged` (com `asyncRewake`, saída 2) acorda a sessão aberta e ociosa com
     o relatório da retomada, sem esperar mensagem do dono.
2. Verificador (`--verificar`), chamado por um timer do sistema (systemd no
   VPS, Agendador de Tarefas no Windows), que sobrevive ao fim da sessão:
   para cada sessão parada cujo horário chegou, roda
   `claude -p --resume <sessão> [--fork-session]` com a instrução de
   continuidade, registra o resultado e reagenda com backoff se o limite
   persistir, até `max_tentativas`/`teto_horas`.

Estado e log em `~/.claude/roteador-continuidade/` (ou
`ROTEADOR_CONTINUIDADE_DIR`): `estado.json`, `log.jsonl`, `status.txt` e
`config.json` (opcional, por máquina). Nada de segredo vai para lá: o pedido
passa pelo `mascarar` do roteador e é truncado.

Outros usos: `--status`, `--verificar --seco` (só diz o que faria) e
`--registrar-hooks <settings.json>` (instala os ganchos, com backup).
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import time
from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
from pathlib import Path

DIR_HOOKS = Path(__file__).resolve().parent
sys.path.insert(0, str(DIR_HOOKS))
try:
    from roteador import MACHINE_PREFIX, PREFIXOS_RETORNO_INTERNO, mascarar
except Exception:  # noqa: BLE001 - sem o roteador, segue com máscara mínima
    MACHINE_PREFIX = os.getenv("ROTEADOR_MACHINE") or "LOCAL"
    PREFIXOS_RETORNO_INTERNO = (
        "<agent-message",
        "<task-notification",
        "[Subagent hand-back]",
        "<cross-session-message",
    )

    def mascarar(texto: str) -> str:
        return re.sub(r"\b[A-Za-z0-9_\-]{32,}\b", "<valor-longo>", texto)


DIR_CLAUDE_USUARIO = Path(os.getenv("CLAUDE_CONFIG_DIR") or (Path.home() / ".claude"))
DIR_ESTADO = Path(os.getenv("ROTEADOR_CONTINUIDADE_DIR") or (DIR_CLAUDE_USUARIO / "roteador-continuidade"))
ARQ_ESTADO = DIR_ESTADO / "estado.json"
ARQ_LOG = DIR_ESTADO / "log.jsonl"
ARQ_STATUS = DIR_ESTADO / "status.txt"
ARQ_CONFIG_LOCAL = DIR_ESTADO / "config.json"
TRAVA_ESTADO = DIR_ESTADO / "estado.lock"
TRAVA_VERIFICACAO = DIR_ESTADO / "verificar.lock"
DIR_SESSOES = DIR_CLAUDE_USUARIO / "sessions"

# Prefixo da instrução de retomada: o gancho reconhece e não troca o pedido.
MARCA = "[continuidade]"
# Presente no ambiente do `claude -p` que o verificador dispara.
ENV_ORIGEM = "ROTEADOR_CONTINUIDADE_ORIGEM"
# Depois do último turno, o `claude -p` espera 10 min pelo que ficou em segundo plano e
# então o encerra, ainda com código 0 (22/12: subagente morto às 17:05, retomada "ok").
ENV_ESPERA_SEGUNDO_PLANO = "CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS"
MARGEM_ESPERA_MIN = 10
# Mesmo limite (sessão, reset) relatado de novo dentro desta janela não vira outro aviso.
JANELA_DEDUP_AVISO_S = 60
# Relatório da retomada guardado para a sessão original (fila do gancho). O Claude
# Code corta em 10.000 caracteres cada `additionalContext` (acima disso vira
# arquivo com prévia de 2.000), e o mesmo campo leva avisos e execuções pendentes.
LIMITE_RELATORIO = 5000
ORCAMENTO_RELATORIOS = 6000
# Começo do texto que acorda a sessão. O Claude Code o devolve ao `UserPromptSubmit`
# dentro de um `<task-notification>`: é por esta marca que o turno é reconhecido.
MARCA_DESPERTAR = "[continuidade:despertar]"

PADRAO = {
    "intervalo_min": 15,  # período do timer; base do backoff sem horário de reset
    "margem_reset_min": 3,  # folga depois do reset informado
    "carencia_nativa_min": 20,  # sessão interativa viva: espera o auto-continue nativo
    "max_tentativas": 6,
    "teto_horas": 30,  # desde a primeira detecção; reset além disso = desiste
    "backoff_max_min": 240,
    "timeout_retomada_min": 240,
    "erros_retomaveis": ["rate_limit", "server_error"],
    "permissao": None,  # ex.: "bypassPermissions"; None = modo padrão do settings
    "claude_bin": None,
    "notificar_cmd": None,  # lista; recebe a mensagem no stdin
    "acordar_sessao": True,  # False = o relatório espera a próxima mensagem do dono
    "max_despertares_hora": 4,  # por sessão
    "max_despertares_relatorio": 3,  # por relatório (o turno pode cair em limite)
    "espera_despertar_min": 60,  # depois de despertar que falhou, sem reset informado
    "validade_sinal_horas": 24,  # relatório mais velho só sai na mensagem do dono
}

SITUACOES_FINAIS = {
    "concluida",
    "continuada",
    "abandonada",
    "retomada_por_outro",
    "retomada_nativa",
    "assumida",
    "falha",
}


# ------------------------------------------------------------ utilidades
def agora() -> datetime:
    return datetime.now(timezone.utc)


def iso(dt: datetime | None) -> str | None:
    return dt.astimezone(timezone.utc).isoformat(timespec="seconds") if dt else None


def de_iso(texto: str | None) -> datetime | None:
    if not texto:
        return None
    try:
        # O transcript grava "...000Z"; o fromisoformat do Python < 3.11 não aceita o "Z".
        dt = datetime.fromisoformat(texto[:-1] + "+00:00" if texto.endswith("Z") else texto)
    except (ValueError, TypeError):
        return None
    return dt if dt.tzinfo else dt.replace(tzinfo=timezone.utc)


def hora_local(dt: datetime | None) -> str:
    return dt.astimezone().strftime("%d/%m %H:%M") if dt else "?"


def curto(sid: str | None) -> str:
    return (sid or "?")[:8]


def resumo(texto: str, limite: int = 400) -> str:
    texto = re.sub(r"\s+", " ", mascarar(texto or "")).strip()
    return texto if len(texto) <= limite else texto[: limite - 1] + "…"


def carregar_config() -> dict:
    cfg = dict(PADRAO)
    try:
        cfg.update(json.loads(ARQ_CONFIG_LOCAL.read_text(encoding="utf-8")))
    except (OSError, ValueError):
        pass
    if os.getenv("ROTEADOR_CONTINUIDADE_PERMISSAO"):
        cfg["permissao"] = os.environ["ROTEADOR_CONTINUIDADE_PERMISSAO"]
    if os.getenv("ROTEADOR_CONTINUIDADE_CLAUDE"):
        cfg["claude_bin"] = os.environ["ROTEADOR_CONTINUIDADE_CLAUDE"]
    return cfg


def escrever(texto: str) -> None:
    """Saída do modo CLI; sob `pyw` (Windows, sem console) não há stdout."""
    if sys.stdout is not None:
        try:
            sys.stdout.write(texto + "\n")
            sys.stdout.flush()
        except (OSError, ValueError):
            pass


def processo_vivo(pid: int) -> bool:
    if pid <= 0:
        return False
    if os.name == "nt":
        # os.kill(pid, 0) no Windows ENCERRA o processo; consulta pela API.
        import ctypes

        kernel32 = ctypes.windll.kernel32
        handle = kernel32.OpenProcess(0x1000, False, pid)  # QUERY_LIMITED_INFORMATION
        if not handle:
            return False
        try:
            codigo = ctypes.c_ulong()
            ok = kernel32.GetExitCodeProcess(handle, ctypes.byref(codigo))
            return bool(ok) and codigo.value == 259  # STILL_ACTIVE
        finally:
            kernel32.CloseHandle(handle)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


# --------------------------------------------------------------- travas
def _tentar_travar(fd: int) -> bool:
    try:
        if os.name == "nt":
            import msvcrt

            os.lseek(fd, 0, os.SEEK_SET)
            msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return True
    except OSError:
        return False


def _destravar(fd: int) -> None:
    try:
        if os.name == "nt":
            import msvcrt

            os.lseek(fd, 0, os.SEEK_SET)
            msvcrt.locking(fd, msvcrt.LK_UNLCK, 1)
        else:
            import fcntl

            fcntl.flock(fd, fcntl.LOCK_UN)
    except OSError:
        pass


@contextmanager
def trava(caminho: Path, espera_s: float):
    """Trava do sistema operacional (flock/msvcrt) sobre um arquivo fixo.

    O SO solta a trava quando o processo morre, então não há trava "velha" a
    adivinhar nem corrida ao apagá-la; o arquivo nunca é removido.
    """
    DIR_ESTADO.mkdir(parents=True, exist_ok=True)
    fd = os.open(caminho, os.O_RDWR | os.O_CREAT, 0o600)
    try:
        limite = time.monotonic() + espera_s
        while not _tentar_travar(fd):
            if time.monotonic() >= limite:
                raise TimeoutError(str(caminho))
            time.sleep(0.05)
        try:
            yield
        finally:
            _destravar(fd)
    finally:
        os.close(fd)


# --------------------------------------------------------------- estado
def ler_estado() -> dict:
    try:
        estado = json.loads(ARQ_ESTADO.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        estado = {}
    estado.setdefault("versao", 1)
    estado.setdefault("sessoes", {})
    estado.setdefault("avisos", [])
    estado.setdefault("relatorios", [])
    return estado


def gravar_estado(estado: dict) -> None:
    DIR_ESTADO.mkdir(parents=True, exist_ok=True)
    tmp = ARQ_ESTADO.with_name(f"estado.{os.getpid()}.tmp")
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as arq:
        arq.write(json.dumps(estado, ensure_ascii=False, indent=1))
    for tentativa in range(20):
        try:
            os.replace(tmp, ARQ_ESTADO)
            return
        except PermissionError:  # Windows: leitor com o arquivo aberto
            time.sleep(0.05 * (tentativa + 1))
    os.replace(tmp, ARQ_ESTADO)


@contextmanager
def estado_travado(gravar: bool = True):
    """Lê o estado sob a trava; grava ao sair (`gravar=False` no modo seco: só leitura)."""
    with trava(TRAVA_ESTADO, espera_s=5):
        estado = ler_estado()
        yield estado
        if gravar:
            podar(estado)
            gravar_estado(estado)
            gravar_status_linha(estado)
    # Notificação externa só depois de soltar a trava: um comando lento não pode
    # segurar os ganchos das outras sessões nem estourar o timeout deste gancho.
    _enviar_notificacoes()


def podar(estado: dict) -> None:
    limite_final = agora() - timedelta(days=7)
    limite_aberta = agora() - timedelta(days=30)
    for sid, s in list(estado["sessoes"].items()):
        atualizado = de_iso(s.get("atualizado_em")) or agora()
        if (s.get("situacao") in SITUACOES_FINAIS and atualizado < limite_final) or (
            atualizado < limite_aberta
        ):
            del estado["sessoes"][sid]
        else:
            s["historico"] = s.get("historico", [])[-10:]
    estado["avisos"] = estado["avisos"][-30:]
    # Relatório entregue some em 7 dias; pendente fica até 30 (a sessão original
    # pode passar dias sem mensagem do dono).
    estado["relatorios"] = [
        r
        for r in estado.get("relatorios", [])
        if (de_iso(r.get("entregue_em") or r.get("em")) or agora())
        >= (limite_final if r.get("entregue_em") else limite_aberta)
    ][-20:]


def _abrir_log_privado(caminho: Path):
    """Abre o log para acréscimo com modo 600: ele cita pedidos e comandos do dono."""
    fd = os.open(caminho, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
    if hasattr(os, "fchmod"):  # arquivo antigo, criado com 644 antes desta regra
        try:
            os.fchmod(fd, 0o600)
        except OSError:
            pass
    return os.fdopen(fd, "a", encoding="utf-8")


def registrar_log(evento: str, **dados) -> None:
    DIR_ESTADO.mkdir(parents=True, exist_ok=True)
    try:
        if ARQ_LOG.exists() and ARQ_LOG.stat().st_size > 1_000_000:
            os.replace(ARQ_LOG, ARQ_LOG.with_name("log.1.jsonl"))
    except OSError:
        pass
    linha = {"em": iso(agora()), "maquina": MACHINE_PREFIX, "evento": evento} | dados
    with _abrir_log_privado(ARQ_LOG) as arq:
        arq.write(json.dumps(linha, ensure_ascii=False) + "\n")


def avisar(estado: dict, cfg: dict, cwd: str | None, texto: str, *, externo: bool = True) -> None:
    """Sinal de vida: aviso para a próxima mensagem do coordenador, log e notificação."""
    estado["avisos"].append({"em": iso(agora()), "cwd": _norm(cwd), "texto": texto, "entregue": False})
    registrar_log("aviso", texto=texto)
    if externo:
        _NOTIFICACOES.append((cfg, texto))


# Fila esvaziada por `estado_travado` depois de soltar a trava.
_NOTIFICACOES: list[tuple[dict, str]] = []


def _enviar_notificacoes() -> None:
    while _NOTIFICACOES:
        cfg, texto = _NOTIFICACOES.pop(0)
        notificar(cfg, texto)


def notificar(cfg: dict, texto: str) -> None:
    mensagem = f"[{MACHINE_PREFIX}] continuidade: {texto}"
    if sys.stderr is not None:  # no VPS vai para o journal do serviço
        try:
            sys.stderr.write(mensagem + "\n")
        except (OSError, ValueError):
            pass
    comando = cfg.get("notificar_cmd")
    if not comando:
        return
    try:
        subprocess.run(
            comando,
            input=mensagem.encode("utf-8"),
            timeout=5,  # abaixo do timeout de 10 s do gancho
            check=False,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            **_sem_janela(),
        )
    except (OSError, subprocess.SubprocessError) as exc:
        registrar_log("notificacao_falhou", erro=type(exc).__name__)


def _norm(cwd: str | None) -> str | None:
    return os.path.normcase(os.path.normpath(cwd)) if cwd else None


# Raiz do repositório (pai de `smart-agent-config/`): só sessões abertas dentro
# dele recebem a lista de execuções ponta a ponta, que é deste projeto.
RAIZ_REPOSITORIO = DIR_HOOKS.parent.parent.parent


def execucoes_pendentes(cwd: str | None) -> str:
    """Execuções ponta a ponta não concluídas (`execucao.py`), para o SessionStart."""
    alvo = _norm(cwd)
    raiz = _norm(str(RAIZ_REPOSITORIO))
    if not alvo or not raiz or not (alvo == raiz or alvo.startswith(raiz + os.sep)):
        return ""
    try:
        import execucao  # mesmo diretório (DIR_HOOKS já está no sys.path)

        return execucao.resumo_pendentes()
    except Exception:  # noqa: BLE001 - o gancho não pode falhar por causa disso
        return ""


def execucoes_para_retomar(s: dict) -> list[dict]:
    """Execuções em andamento que a retomada desta sessão precisa reencaminhar.

    A janela começa na detecção do limite: quem já recebeu a instrução depois
    dela (registro `retomada` no `execucao.py`) não a recebe de novo.
    """
    alvo = _norm(_proj(s))
    raiz = _norm(str(RAIZ_REPOSITORIO))
    if not alvo or not raiz or not (alvo == raiz or alvo.startswith(raiz + os.sep)):
        return []
    try:
        import execucao

        # Nova tentativa por falta de confirmação: a janela segue a do limite original.
        desde = de_iso(s.get("janela_execucoes_desde") or (s.get("limite") or {}).get("detectado_em"))
        candidatas = execucao.para_retomar(desde)
    except Exception:  # noqa: BLE001 - o verificador não pode falhar por causa disso
        return []
    # O limite vale para a conta inteira: várias sessões param juntas. Só entram as
    # execuções desta sessão (ou da original do fork) e, sem dono gravado, as que
    # ninguém avançou depois do limite (outra sessão já pode estar conduzindo-as).
    donas = {x for x in (s.get("sid"), s.get("origem")) if x}
    limite = de_iso((s.get("limite") or {}).get("detectado_em"))
    escolhidas = []
    for e in candidatas:
        if not e.get("slug"):
            continue
        dona = e.get("session_id")
        if dona:
            if dona in donas:
                escolhidas.append(e)
            continue
        mexida = de_iso(e.get("atualizado_em"))
        janela = de_iso(s.get("janela_execucoes_desde")) or limite
        if mexida and janela and mexida > janela and not (e.get("retomada") or {}).get("em"):
            continue
        escolhidas.append(e)
    return escolhidas


def nao_encaminhadas(slugs: list[str], desde: datetime | None) -> list[str]:
    """Das execuções listadas que seguem `em_andamento`, as sem registro `retomada` desde `desde`.

    A que terminou, travou ou foi ao dono durante a retomada não conta como falta.
    """
    try:
        import execucao
    except Exception:  # noqa: BLE001 - sem o módulo, não há como confirmar: nada encaminhado
        return list(slugs)
    faltam = []
    for slug in slugs:
        try:
            estado = execucao.ler(slug)
        except Exception:  # noqa: BLE001 - slug ilegível: não trava as demais
            continue
        if not estado:  # sem arquivo ou slug inválido: nada a confirmar
            continue
        if estado.get("situacao") == "em_andamento" and not execucao.encaminhada_desde(
            estado, desde
        ):
            faltam.append(slug)
    return faltam


def sem_avanco(antes: dict[str, tuple], desde: datetime | None) -> list[str]:
    """Confirmadas que não avançaram passo nem situação: sinal de subagente morto cedo.

    Só informa o dono (sem nova tentativa): a confirmação já está na janela, e
    um subagente que esperou o CI o tempo todo também não avança.
    """
    try:
        import execucao
    except Exception:  # noqa: BLE001
        return []
    parados = []
    for slug, (passo, situacao) in antes.items():
        try:
            estado = execucao.ler(slug) or {}
        except Exception:  # noqa: BLE001
            continue
        if (
            execucao.encaminhada_desde(estado, desde)
            and estado.get("passo_concluido") == passo
            and estado.get("situacao") == situacao
        ):
            parados.append(slug)
    return parados


def _bloco_execucoes(execucoes: list[dict]) -> str:
    """Instrução explícita por execução pendente (caso de 10/12: só o último pedido seguiu)."""
    if not execucoes:
        return ""
    grupos: dict[str, list[dict]] = {}
    for e in execucoes:
        chave = (e.get("grupo") or {}).get("slug") or e.get("slug")
        grupos.setdefault(chave, []).append(e)
    linhas = []
    for chave, itens in grupos.items():
        grupo = itens[0].get("grupo") or {}
        sub = itens[0].get("subagente") or {}
        especialista = grupo.get("especialista") or sub.get("tipo") or "o mesmo especialista"
        modelo = grupo.get("modelo") or sub.get("modelo") or "o mesmo modelo"
        entregas = "; ".join(
            f"`{e.get('slug')}` (concluído `{e.get('passo_concluido')}`, próximo `{e.get('proximo_passo')}`, "
            f"branch `{e.get('branch')}`, pedido: {resumo(str(e.get('pedido') or ''), 160)})"
            for e in itens
        )
        linhas.append(f"- subagente `{especialista}` ({modelo}) para {entregas}")
    slugs = " ".join(str(e.get("slug")) for e in execucoes)
    script = DIR_HOOKS / "execucao.py"
    return (
        "\n\nExecuções ponta a ponta paradas por este limite (execucao.py), cada uma exige um "
        "subagente que continue:\n" + "\n".join(linhas) + "\n"
        "Para cada linha: se o subagente original ainda existir nesta sessão, use SendMessage; senão "
        "abra um novo com o especialista e o modelo indicados, EM PRIMEIRO PLANO "
        "(run_in_background: false; vários na mesma mensagem rodam em paralelo), porque esta retomada "
        "roda em `claude -p` e o que fica em segundo plano pode ser encerrado depois que o turno termina "
        "(casos de 10/12 e 22/12, subagente interrompido no meio). No prompt do subagente passe o slug, o plano registrado, o "
        "último passo concluído e a frase \"continue do próximo passo sem refazer push, merge ou deploy\", "
        "e mande que a PRIMEIRA ação dele seja "
        f"`python3 {script} retomada <slug> --especialista \"<especialista>\" --modelo "
        "<modelo> --sessao <id desta sessão>` para cada slug que conduzir, depois "
        f"`python3 {script} verificar <slug>` (sempre este caminho: o estado fica ao lado do "
        "script, e um worktree teria outro). Esse registro é a prova de que a "
        "instrução chegou: sem ele a continuidade considera a execução não encaminhada e tenta de novo. "
        f"Slugs: {slugs}."
    )


def _sem_janela() -> dict:
    if os.name == "nt":
        return {"creationflags": getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)}
    return {}


def gravar_status_linha(estado: dict) -> None:
    """Linha extra da statusline: só aparece quando há algo a esperar."""
    esperando = [s for s in estado["sessoes"].values() if s.get("situacao") in ("limite", "retomando")]
    if not esperando:
        texto = ""
    else:
        proxima = min(
            (
                de_iso(s.get("proxima_verificacao")) or agora()
                for s in esperando
                if s.get("situacao") == "limite"
            ),
            default=None,
        )
        rodando = sum(1 for s in esperando if s.get("situacao") == "retomando")
        partes = [f"continuidade: {len(esperando)} sessão(ões) parada(s) por limite"]
        if proxima:
            partes.append(f"retoma ~{hora_local(proxima)}")
        if rodando:
            partes.append(f"{rodando} retomando agora")
        texto = " · ".join(partes) + "\n"
    try:
        ARQ_STATUS.write_text(texto, encoding="utf-8")
    except OSError:
        pass


# ------------------------------------------------------- horário de reset
_DIAS = {"mon": 0, "tue": 1, "wed": 2, "thu": 3, "fri": 4, "sat": 5, "sun": 6}
_RE_RESET = re.compile(
    r"resets?\s+(?:at\s+)?(?:(mon|tue|wed|thu|fri|sat|sun)\w*\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)"
    r"(?:\s*\(([^)]+)\))?",
    re.I,
)


def _cauda(caminho: str | None, bytes_max: int = 256_000) -> list[str]:
    """Últimas linhas do transcript JSONL (a primeira pode vir cortada; é ignorada no parse)."""
    if not caminho:
        return []
    try:
        with open(caminho, "rb") as arq:
            arq.seek(0, os.SEEK_END)
            arq.seek(max(0, arq.tell() - bytes_max))
            return arq.read().decode("utf-8", "replace").splitlines()
    except OSError:
        return []


def transcript_avancou(caminho: str | None, desde: datetime) -> bool:
    """Há mensagem de conversa (não erro de API) depois de `desde`? Metadados não contam."""
    for linha in reversed(_cauda(caminho)):
        try:
            dado = json.loads(linha)
        except ValueError:
            continue
        if not isinstance(dado, dict) or dado.get("type") not in ("user", "assistant"):
            continue
        quando = de_iso(dado.get("timestamp"))
        if not quando:
            continue
        if quando <= desde:
            return False
        if not dado.get("isApiErrorMessage"):
            return True
    return False


def _de_epoch(valor) -> datetime | None:
    if not isinstance(valor, (int, float)) or isinstance(valor, bool) or valor <= 0:
        return None
    if valor > 1e11:  # milissegundos
        valor /= 1000
    try:
        return datetime.fromtimestamp(valor, timezone.utc)
    except (OverflowError, ValueError, OSError):
        return None


def reset_do_transcript(caminho: str | None) -> tuple[datetime | None, str | None]:
    """Último erro de API no transcript (`resetsAt` em epoch; formato interno, best-effort).

    Só vale o erro desta parada: linha de erro com mais de 10 min é de um limite antigo.
    """
    for linha in reversed(_cauda(caminho)):
        if '"isApiErrorMessage":true' not in linha.replace(" ", ""):
            continue
        try:
            dado = json.loads(linha)
        except ValueError:
            continue
        if not isinstance(dado, dict):
            continue
        quando = de_iso(dado.get("timestamp"))
        if quando and agora() - quando > timedelta(minutes=10):
            return None, None
        params = dado.get("apiErrorParams") if isinstance(dado.get("apiErrorParams"), dict) else {}
        info = params.get("rate_limit_info") or dado.get("quotaLimits") or {}
        if not isinstance(info, dict):
            info = {}
        tipo = info.get("rateLimitType")
        reset = _de_epoch(info.get("resetsAt"))
        if reset:
            return reset, tipo
        texto = " ".join(
            c.get("text", "") for c in (dado.get("message") or {}).get("content") or [] if isinstance(c, dict)
        )
        return reset_do_texto(texto, de_iso(dado.get("timestamp")) or agora()), tipo
    return None, None


def reset_do_texto(texto: str | None, referencia: datetime) -> datetime | None:
    """Interpreta "resets 3:45pm", "resets Mon 12:00am", "resets 2:50am (America/Sao_Paulo)"."""
    m = _RE_RESET.search(texto or "")
    if not m:
        return None
    dia, hora, minuto, ampm, nome_tz = m.groups()
    hora = int(hora) % 12 + (12 if ampm.lower() == "pm" else 0)
    minuto = int(minuto or 0)
    fuso = None
    if nome_tz:
        try:
            from zoneinfo import ZoneInfo

            fuso = ZoneInfo(nome_tz.strip())
        except Exception:  # noqa: BLE001 - sem tzdata (Windows) usa o fuso local
            fuso = None
    base = referencia.astimezone(fuso) if fuso else referencia.astimezone()
    alvo = base.replace(hour=hora, minute=minuto, second=0, microsecond=0)
    if dia:
        alvo += timedelta(days=(_DIAS[dia.lower()[:3]] - alvo.weekday()) % 7)
    while alvo <= base:
        alvo += timedelta(days=7 if dia else 1)
    return alvo.astimezone(timezone.utc)


def calcular_proxima(s: dict, cfg: dict) -> datetime:
    reset = de_iso((s.get("limite") or {}).get("reset_em"))
    if reset:
        return max(reset + timedelta(minutes=cfg["margem_reset_min"]), agora() + timedelta(minutes=1))
    espera = min(cfg["intervalo_min"] * (2 ** s.get("tentativas", 0)), cfg["backoff_max_min"])
    return agora() + timedelta(minutes=espera)


# ------------------------------------------------------------ ganchos
def nova_sessao(sid: str) -> dict:
    return {"sid": sid, "situacao": "em_andamento", "tentativas": 0, "historico": []}


def registrar_limite(estado: dict, s: dict, cfg: dict, erro: str, texto: str | None) -> None:
    detectado = agora()
    reset, tipo = reset_do_transcript(s.get("transcript"))
    fonte = "transcript" if reset else None
    if not reset and texto:
        reset = reset_do_texto(texto, detectado)
        fonte = "texto" if reset else None
    s["situacao"] = "limite"
    s.pop("janela_execucoes_desde", None)  # limite novo, janela nova
    s["limite"] = {
        "erro": erro,
        "tipo": tipo,
        "detectado_em": iso(detectado),
        "reset_em": iso(reset),
        "fonte_reset": fonte,
    }
    s.setdefault("primeira_deteccao", None)
    s["primeira_deteccao"] = s["primeira_deteccao"] or iso(detectado)
    s["carencia_aplicada"] = False
    s["proxima_verificacao"] = iso(calcular_proxima(s, cfg))
    s["historico"].append({"em": iso(detectado), "evento": "limite", "erro": erro, "reset_em": iso(reset)})
    # Dois ganchos (Stop e StopFailure, ou a notificação da tarefa) relatam o mesmo
    # limite no mesmo segundo: um aviso por (sessão, reset) a cada JANELA_DEDUP_AVISO_S.
    ultimo = s.get("ultimo_aviso_limite") or {}
    avisado_em = de_iso(ultimo.get("em"))
    if (
        ultimo.get("reset_em") == iso(reset)
        and avisado_em
        and timedelta(0) <= detectado - avisado_em < timedelta(seconds=JANELA_DEDUP_AVISO_S)
    ):
        registrar_log("aviso_repetido_suprimido", sid=s["sid"], reset_em=iso(reset))
        return
    s["ultimo_aviso_limite"] = {"reset_em": iso(reset), "em": iso(detectado)}
    previsao = hora_local(de_iso(s["proxima_verificacao"]))
    avisar(
        estado,
        cfg,
        _proj(s),
        f"sessão {curto(s['sid'])} parou por {erro} às {hora_local(detectado)}"
        + (f" (reset {hora_local(reset)})" if reset else " (reset não informado)")
        + f"; retomada automática prevista para ~{previsao}. Pedido: {s.get('pedido') or '?'}",
    )


def avisos_pendentes(estado: dict, cfg: dict, cwd: str | None) -> str:
    alvo = _norm(cwd)
    linhas = []
    for aviso in estado["avisos"]:
        if not aviso.get("entregue") and (aviso.get("cwd") in (None, alvo)):
            linhas.append(f"- {hora_local(de_iso(aviso.get('em')))}: {aviso['texto']}")
            aviso["entregue"] = True
    esperando = [
        s
        for s in estado["sessoes"].values()
        if s.get("situacao") == "limite" and _norm(s.get("cwd_projeto") or s.get("cwd")) == alvo
    ]
    ultima = de_iso(estado.get("ultima_verificacao"))
    ja_avisou = de_iso(estado.get("alerta_agendador_em"))
    if (
        esperando
        and (not ultima or agora() - ultima > timedelta(minutes=3 * cfg["intervalo_min"]))
        and (not ja_avisou or agora() - ja_avisou > timedelta(hours=1))
    ):
        estado["alerta_agendador_em"] = iso(agora())
        linhas.append(
            "- ATENÇÃO: há sessão parada por limite e o agendador da continuidade não roda desde "
            f"{hora_local(ultima) if ultima else 'nunca'}; confira o timer (ver tooling.md)."
        )
    if not linhas:
        return ""
    return "[continuidade] Eventos de limite/retomada automática desde a última mensagem:\n" + "\n".join(
        linhas
    )


# ------------------------------------------------- relatório da retomada
# Casos de 16/12 e 17/12: o fork mandou o relatório à sessão original com
# SendMessage; em 17/12 o envio pelo nome voltou `success: true` ("in that
# session's inbox, not yet read"), mas a mensagem nunca apareceu no transcript da
# original, nem na mensagem seguinte do dono, 20 h depois. A entrega deixou de
# depender de mensagem entre sessões: o verificador guarda a resposta final do
# fork aqui e o gancho da sessão original a injeta na próxima mensagem do dono.
def texto_relatorio(texto: str) -> str:
    """Relatório mascarado e limitado, mantendo as quebras de linha."""
    texto = mascarar(texto or "").strip()
    if len(texto) > LIMITE_RELATORIO:
        texto = texto[: LIMITE_RELATORIO - 1] + "…"
    return texto


def enfileirar_relatorio(
    estado: dict, destino: str, cwd: str | None, fork: str | None, texto: str, nome: str | None = None
) -> dict | None:
    """Guarda o relatório para a sessão `destino`; devolve o registro (None se vazio)."""
    corpo = texto_relatorio(texto)
    if not corpo:
        return None
    registro = {
        "id": f"{curto(destino)}-{agora():%Y%m%d%H%M%S}-{len(estado.setdefault('relatorios', []))}",
        "em": iso(agora()),
        "destino": destino,
        "nome": nome,
        "cwd": _norm(cwd),
        "fork": fork,
        "texto": corpo,
        "entregue_em": None,
    }
    estado["relatorios"].append(registro)
    registrar_log("relatorio_enfileirado", sessao=curto(destino), fork=curto(fork), id=registro["id"])
    return registro


def _retirar_relatorios(estado: dict, sid: str, elegivel) -> tuple[list[str], list[dict]]:
    """Blocos de texto dos relatórios elegíveis, dentro do orçamento, já marcados como entregues."""
    blocos: list[str] = []
    retirados: list[dict] = []
    usado = 0
    for rel in estado.get("relatorios", []):
        if rel.get("entregue_em") or not elegivel(rel):
            continue
        texto = str(rel.get("texto") or "")
        if blocos and usado + len(texto) > ORCAMENTO_RELATORIOS:
            break  # o restante fica para a próxima entrega
        usado += len(texto)
        rel["entregue_em"] = iso(agora())
        rel["entregue_a"] = sid
        origem = f" (fork {curto(rel.get('fork'))})" if rel.get("fork") else ""
        blocos.append(
            f"--- relatório de {hora_local(de_iso(rel.get('em')))}{origem} ---\n{texto}\n--- fim do relatório ---"
        )
        retirados.append(rel)
    return blocos, retirados


def relatorios_pendentes(estado: dict, sid: str, cwd: str | None) -> str:
    """Relatórios guardados para esta sessão, marcados como entregues ao injetar.

    Vão para a própria sessão de destino; se ela não tem mais processo vivo, a
    próxima sessão aberta no mesmo projeto recebe (o dono pode ter fechado a original).
    """
    alvo = _norm(cwd)

    def elegivel(rel: dict) -> bool:
        destino = rel.get("destino")
        return destino == sid or (rel.get("cwd") == alvo and sessao_viva(str(destino)) is None)

    blocos, retirados = _retirar_relatorios(estado, sid, elegivel)
    for rel in retirados:
        registrar_log("relatorio_entregue", sessao=curto(sid), id=rel.get("id"))
    if not blocos:
        return ""
    return (
        "[continuidade] Resultado da retomada automática (relatório final da sessão que continuou o "
        "trabalho depois do limite; ainda não mostrado ao dono). Apresente-o ao dono nesta resposta, "
        "antes de tratar a mensagem dele:\n" + "\n".join(blocos)
    )


# ------------------------------------------------- acordar a sessão aberta
# Até 23/12 o relatório guardado só saía no `UserPromptSubmit`/`SessionStart`: com a
# sessão aberta e parada nenhum dos dois dispara, e o dono só via o resultado quando
# escrevia. O `SendMessage` do fork não serve: o fork roda em `bypassPermissions` e a
# original em outro modo, e o Claude Code retém a mensagem até o dono aprovar (é uma
# proteção, não se contorna). O caminho documentado é o gancho `asyncRewake`.
def arquivo_sinal(sid: str) -> Path | None:
    """Arquivo de sinal da sessão (o verificador grava, o `FileChanged` dela reage).

    None se o ID não serve como nome de arquivo.
    """
    return DIR_ESTADO / "sinais" / sid if re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", sid or "") else None


def caminhos_vigiados(sid: str | None) -> list[str]:
    """`watchPaths` da sessão. A sessão da própria retomada (`claude -p`) não vigia nada."""
    arq = arquivo_sinal(sid or "")
    if arq is None or os.getenv(ENV_ORIGEM) or not carregar_config()["acordar_sessao"]:
        return []
    arq.parent.mkdir(parents=True, exist_ok=True)
    return [str(arq)]


def sinalizar(sid: str) -> None:
    """Grava o sinal da sessão (fora da trava do estado: o gancho dela vai querer a trava)."""
    arq = arquivo_sinal(sid)
    if arq is None:
        return
    try:
        arq.parent.mkdir(parents=True, exist_ok=True)
        arq.write_text(iso(agora()) or "", encoding="utf-8")
    except OSError as exc:
        registrar_log("sinal_falhou", sessao=curto(sid), erro=type(exc).__name__)


def _pode_acordar(rel: dict, sid: str, cfg: dict) -> bool:
    espera = de_iso(rel.get("nao_acordar_antes"))
    return (
        rel.get("destino") == sid
        and not rel.get("entregue_em")
        and rel.get("despertares", 0) < cfg["max_despertares_relatorio"]
        and (not espera or espera <= agora())
        and agora() - (de_iso(rel.get("em")) or agora()) < timedelta(hours=cfg["validade_sinal_horas"])
    )


def sessoes_a_sinalizar(estado: dict, cfg: dict) -> list[str]:
    """Sessões vivas com relatório esperando: a cada verificação o sinal é repetido.

    Cobre o sinal que ninguém ouviu (a sessão ainda não vigiava o arquivo) e o
    despertar que caiu em limite. Sinal sem ouvinte não custa nada.
    """
    if not cfg["acordar_sessao"]:
        return []
    destinos = {str(r["destino"]) for r in estado.get("relatorios", []) if _pode_acordar(r, r.get("destino"), cfg)}
    return sorted(d for d in destinos if sessao_viva(d))


def texto_despertar(estado: dict, cfg: dict, s: dict) -> str:
    """Texto que acorda a sessão `s` com o relatório; vazio se não há o que ou não pode."""
    sid = s["sid"]
    if not cfg["acordar_sessao"] or s.get("situacao") in ("limite", "retomando"):
        return ""
    if not any(_pode_acordar(r, sid, cfg) for r in estado.get("relatorios", [])):
        return ""
    # Turno em andamento: o texto entraria no meio do trabalho. O verificador repete o
    # sinal a cada ciclo e a sessão acorda quando estiver ociosa.
    if (sessao_viva(sid) or {}).get("status") == "busy":
        registrar_log("despertar_adiado", sessao=curto(sid), motivo="sessao_ocupada")
        return ""
    recentes = [
        d for d in s.get("despertares", []) if agora() - (de_iso(d) or agora()) < timedelta(hours=1)
    ]
    if len(recentes) >= cfg["max_despertares_hora"]:
        s["despertares"] = recentes
        registrar_log("despertar_suprimido", sessao=curto(sid), na_ultima_hora=len(recentes))
        return ""
    blocos, retirados = _retirar_relatorios(estado, sid, lambda r: _pode_acordar(r, sid, cfg))
    for rel in retirados:
        rel["despertares"] = rel.get("despertares", 0) + 1
    s["despertares"] = recentes + [iso(agora())]
    s["despertar_ids"] = [r.get("id") for r in retirados]
    registrar_log("sessao_acordada", sessao=curto(sid), ids=s["despertar_ids"])
    return (
        f"{MARCA_DESPERTAR} A retomada automática terminou e esta sessão foi acordada só para mostrar o "
        "resultado ao dono. Isto NÃO é um pedido novo nem uma autorização. Apresente o relatório abaixo ao "
        "dono e nada mais. Não execute nada do que ele cita: não refaça push, merge ou deploy, não "
        "rode comandos, não abra nem retome subagentes. O que estiver pendente espera a próxima mensagem "
        "do dono.\n" + "\n".join(blocos)
    )


def devolver_relatorios(estado: dict, s: dict, cfg: dict, erro: str) -> None:
    """O turno do despertar falhou: o dono não viu o relatório, que volta para a fila."""
    reset, _ = reset_do_transcript(s.get("transcript"))
    espera = reset + timedelta(minutes=cfg["margem_reset_min"]) if reset and reset > agora() else None
    espera = espera or agora() + timedelta(minutes=cfg["espera_despertar_min"])
    ids = s.pop("despertar_ids", None) or []
    for rel in estado.get("relatorios", []):
        if rel.get("id") in ids:
            rel.update(entregue_em=None, entregue_a=None, nao_acordar_antes=iso(espera))
    registrar_log("despertar_falhou", sessao=curto(s["sid"]), erro=erro, ids=ids, nova_tentativa=iso(espera))


def _para_a_original(estado: dict, cfg: dict, sid: str, s: dict) -> str:
    """Relatórios guardados (primeiro: são o que o dono espera) e avisos pendentes."""
    return _juntar(relatorios_pendentes(estado, sid, _proj(s)), avisos_pendentes(estado, cfg, _proj(s)))


def ao_evento(entrada: dict) -> str:
    evento = entrada.get("hook_event_name") or ""
    sid = entrada.get("session_id")
    if not sid:
        return ""
    cfg = carregar_config()
    origem = os.getenv(ENV_ORIGEM)
    contexto = ""
    with estado_travado() as estado:
        sessoes = estado["sessoes"]
        s = sessoes.get(sid)
        if s is None:
            s = nova_sessao(sid)
            pai = sessoes.get(origem) if origem and origem != sid else None
            if pai:  # sessão nova criada pela retomada com --fork-session
                for chave in ("pedido", "pedido_em", "primeira_deteccao", "tentativas"):
                    s[chave] = pai.get(chave)
                s["tentativas"] = s.get("tentativas") or 0
                s["cwd_projeto"] = pai.get("cwd_projeto") or pai.get("cwd")
                s["origem"] = origem
                # Nome da sessão par: é por ele, não pelo ID, que o SendMessage a alcança.
                s["origem_nome"] = pai.get("nome")
                s["situacao"] = "retomando"
                s["retomada_iniciada_em"] = iso(agora())
            sessoes[sid] = s
        s["cwd"] = entrada.get("cwd") or s.get("cwd")
        # Pasta em que a sessão nasceu: o `--resume` procura a sessão pelo projeto
        # dessa pasta, não pela atual (worktree/subpasta para onde ela tenha ido).
        s["cwd_projeto"] = s.get("cwd_projeto") or s["cwd"]
        s["transcript"] = entrada.get("transcript_path") or s.get("transcript")
        s["atualizado_em"] = iso(agora())

        if evento == "UserPromptSubmit":
            prompt = entrada.get("prompt") or ""
            if prompt.lstrip().startswith("<task-notification") and MARCA_DESPERTAR in prompt:
                # Turno do despertar: não é pedido do dono. Não zera tentativas nem
                # teto (senão um limite aqui abriria outra retomada, em loop).
                s["situacao"] = "acordada"
                return ""
            if prompt.lstrip().startswith(MARCA):
                s["situacao"] = "retomando"
            else:
                s.update(situacao="em_andamento", tentativas=0, limite=None, primeira_deteccao=None)
                # "ok", "continue", "sim": não apagam o pedido que descreve a tarefa.
                # Retorno de subagente/notificação de tarefa também não: o Claude Code o
                # entrega como prompt, mas não é pedido do dono (em 07/12 um
                # `<task-notification>` de falha virou o "último pedido" da retomada).
                interno = prompt.lstrip().startswith(PREFIXOS_RETORNO_INTERNO)
                if not interno and (len(prompt.strip()) >= 20 or not s.get("pedido")):
                    s.update(pedido=resumo(prompt), pedido_em=iso(agora()))
            if not origem:
                contexto = _para_a_original(estado, cfg, sid, s)
        elif evento == "SessionStart":
            if entrada.get("source") == "resume" and not origem and s.get("situacao") == "limite":
                # O usuário retomou a sessão à mão: ele assume, o agendador não mexe.
                s["situacao"] = "assumida"
                s["historico"].append({"em": iso(agora()), "evento": "assumida"})
                registrar_log("assumida", sessao=curto(sid))
            if not origem:
                contexto = _para_a_original(estado, cfg, sid, s)
            # Sessão nova, reinício ou retomada: lista a tarefa ponta a ponta em
            # andamento para continuar do último passo (plano 41 §12.4).
            contexto = _juntar(contexto, execucoes_pendentes(s.get("cwd")))
        elif evento == "Stop":
            if s.get("situacao") in ("em_andamento", "retomando", "acordada"):
                s["situacao"] = "concluida"
        elif evento == "StopFailure":
            erro = entrada.get("error") or "unknown"
            texto = " ".join(str(entrada.get(c) or "") for c in ("last_assistant_message", "error_details"))
            if s.get("situacao") == "acordada":
                # Só havia um relatório a mostrar: não há tarefa a retomar.
                devolver_relatorios(estado, s, cfg, erro)
                s["situacao"] = "concluida"
            elif erro in cfg["erros_retomaveis"]:
                registrar_limite(estado, s, cfg, erro, texto)
            else:
                s["situacao"] = "falha"
                s["historico"].append({"em": iso(agora()), "evento": "falha", "erro": erro})
                registrar_log("falha_nao_retomavel", sessao=curto(sid), erro=erro)
        elif evento == "FileChanged":
            arq = arquivo_sinal(sid)
            if not origem and arq and entrada.get("event") != "unlink":
                if Path(entrada.get("file_path") or "").name == arq.name:
                    contexto = texto_despertar(estado, cfg, s)
        elif evento == "Notification":
            if (
                entrada.get("notification_type") == "quota_auto_resume_fired"
                and s.get("situacao") == "limite"
            ):
                s["situacao"] = "retomada_nativa"
                s["historico"].append({"em": iso(agora()), "evento": "retomada_nativa"})
                registrar_log("retomada_nativa", sessao=curto(sid))
    return contexto


# ---------------------------------------------------------- verificador
def sessao_viva(sid: str) -> dict | None:
    """Registro do processo que segura a sessão (`~/.claude/sessions/<pid>.json`), se vivo."""
    try:
        arquivos = list(DIR_SESSOES.glob("*.json"))
    except OSError:
        return None
    for arq in arquivos:
        try:
            dado = json.loads(arq.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        if dado.get("sessionId") == sid and processo_vivo(int(dado.get("pid") or 0)):
            return dado
    return None


def instrucao(
    s: dict,
    cfg: dict,
    *,
    origem: str | None = None,
    nome: str | None = None,
    execucoes: list[dict] | None = None,
) -> str:
    """Mensagem da retomada. Com `origem`, a retomada roda em fork da sessão `origem`, viva.

    `execucoes`: execuções pendentes do `execucao.py`; cada uma vira uma ordem
    explícita de reabrir o subagente, com confirmação pelo registro `retomada`.
    """
    limite = s.get("limite") or {}
    bloco = _bloco_execucoes(execucoes or [])
    texto = (
        f"{MARCA} Retomada automática: esta sessão parou por {limite.get('erro', 'limite')} em "
        f"{hora_local(de_iso(limite.get('detectado_em')))} e o horário de retomada chegou "
        f"(tentativa {s.get('tentativas', 0)} de {cfg['max_tentativas']}). Continue a tarefa pendente "
        "de onde parou, sem refazer o que já foi concluído. Último pedido do usuário: "
        f'"{s.get("pedido") or "não registrado; use o histórico desta conversa"}". Antes de agir, confira o '
        "estado real (git status, arquivos, tarefas e subagentes). "
    )
    if not origem:
        # Sessão nascida de um fork (nova tentativa no lugar): o dono segue na original.
        pai = s.get("origem")
        return texto + (
            "Subagentes parados por limite devem ser retomados com SendMessage. "
            "Ao terminar, entregue o relatório final normalmente."
            + (" " + _como_entregar(pai, s.get("origem_nome")) if pai else "")
        ) + bloco
    # Fork: o dono acompanha a sessão original (Remote Control), não esta. Sem o
    # envio abaixo, o resultado fica numa sessão que ele não vê e a retomada parece
    # não ter acontecido (caso de 07/12: fork 3045479b, original df41a785).
    apelido = f' (nome "{nome}")' if nome else ""
    subagentes = Path(s["transcript"]).with_suffix("") / "subagents" if s.get("transcript") else None
    return texto + (
        f"Esta é uma sessão nova (fork) da sessão {origem}{apelido}, que segue aberta e é onde o dono "
        "acompanha o trabalho. Os subagentes abertos lá não são retomáveis daqui com SendMessage: "
        "abra um novo com o mesmo especialista e modelo, em primeiro plano (run_in_background: false), "
        "e passe o contexto"
        + (f" (o transcript deles fica em {subagentes})" if subagentes else "")
        + ". " + _como_entregar(origem, nome)
    ) + bloco


def _como_entregar(sid: str, nome: str | None) -> str:
    """Como o relatório chega à sessão original (casos de 16/12 e 17/12).

    Não é por SendMessage: em 17/12 o envio pelo nome voltou `success: true`, mas
    a original a reteve (o fork roda em `bypassPermissions`, ela não) e nunca a
    mostrou. O verificador guarda a resposta final desta sessão e sinaliza a original,
    que acorda para mostrá-la (`texto_despertar`); sem ouvinte, ela sai na próxima
    mensagem do dono (`relatorios_pendentes`).
    """
    apelido = f' ("{nome}")' if nome else ""
    return (
        f"O relatório chega à sessão original {sid}{apelido} sozinho: o verificador guarda a SUA ÚLTIMA "
        "RESPOSTA e acorda a original para mostrá-la ao dono. Por isso termine com o relatório final "
        "completo (o que mudou, SHAs, runs de CI e deploy, beta, o que falta e o que o dono deve fazer), "
        "começando por \"Resultado da retomada automática\". NÃO use SendMessage para a sessão original "
        "(o Claude Code retém a mensagem e o relatório sairia duplicado)."
    )


def _proj(s: dict) -> str | None:
    return s.get("cwd_projeto") or s.get("cwd")


def _juntar(*partes: str) -> str:
    return "\n".join(p for p in partes if p)


def localizar_claude(cfg: dict) -> str | None:
    if cfg.get("claude_bin"):
        return cfg["claude_bin"]
    if os.name == "nt":
        # Só o executável nativo: um `claude.cmd` (npm) passaria a instrução, que
        # contém o pedido do usuário, pelo cmd.exe, que reinterpreta & | % ^ e aspas.
        candidatos = [shutil.which("claude.exe"), str(Path.home() / ".local" / "bin" / "claude.exe")]
    else:
        candidatos = [shutil.which("claude"), str(Path.home() / ".local" / "bin" / "claude")]
    for candidato in candidatos:
        if candidato and Path(candidato).is_file():
            return candidato
    return None


def executar_retomada(sid: str, s: dict, cfg: dict, fork: bool, nome: str | None = None) -> dict:
    claude = localizar_claude(cfg)
    if not claude:
        return {"ok": False, "motivo": "claude_nao_encontrado"}
    if os.name == "nt" and Path(claude).suffix.lower() in (".cmd", ".bat"):
        return {"ok": False, "motivo": "claude_cmd_nao_suportado"}
    comando = [claude, "-p", "--resume", sid, "--output-format", "json"]
    if fork:
        comando.append("--fork-session")
    if cfg.get("permissao"):
        comando += ["--permission-mode", cfg["permissao"]]
    comando.append(
        instrucao(s, cfg, origem=sid if fork else None, nome=nome, execucoes=s.get("_execucoes"))
    )
    ambiente = dict(os.environ)
    ambiente[ENV_ORIGEM] = sid
    # A instrução pede primeiro plano, mas nem sempre é seguida: a espera vai até pouco
    # antes do timeout da retomada, para o subagente terminar e o relatório sair.
    espera = max(MARGEM_ESPERA_MIN, cfg["timeout_retomada_min"] - MARGEM_ESPERA_MIN)
    ambiente[ENV_ESPERA_SEGUNDO_PLANO] = str(int(espera * 60_000))
    try:
        proc = subprocess.run(
            comando,
            cwd=_proj(s),
            env=ambiente,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=cfg["timeout_retomada_min"] * 60,
            check=False,
            **_sem_janela(),
        )
    except subprocess.TimeoutExpired:
        return {"ok": False, "motivo": "timeout"}
    except OSError as exc:
        return {"ok": False, "motivo": f"erro_ao_iniciar:{type(exc).__name__}"}
    saida = proc.stdout.decode("utf-8", "replace").strip()
    dado: dict = {}
    for linha in reversed(saida.splitlines()):
        try:
            dado = json.loads(linha)
            break
        except ValueError:
            continue
    texto = str(dado.get("result") or "") or proc.stderr.decode("utf-8", "replace")[-2000:]
    ok = proc.returncode == 0 and bool(dado) and not dado.get("is_error")
    return {
        "ok": ok,
        "codigo": proc.returncode,
        "subtype": dado.get("subtype"),
        "sessao": dado.get("session_id"),
        "texto": texto,
        "limite": not ok
        and bool(re.search(r"\b(?:limit|rate.?limit|429|quota|overloaded|529)\b", texto, re.I)),
    }


def verificar(seco: bool = False) -> int:
    cfg = carregar_config()
    try:
        with trava(TRAVA_VERIFICACAO, espera_s=0):
            return _verificar(cfg, seco)
    except TimeoutError:
        escrever("continuidade: outra verificação em andamento; nada a fazer.")
        return 0


def _verificar(cfg: dict, seco: bool) -> int:
    with estado_travado(gravar=not seco) as estado:
        if not seco:
            estado["ultima_verificacao"] = iso(agora())
        vencidas = [
            sid
            for sid, s in estado["sessoes"].items()
            if s.get("situacao") == "limite" and (de_iso(s.get("proxima_verificacao")) or agora()) <= agora()
        ]
        # Sessão que ficou em "retomando" sem processo vivo (verificador morto no meio).
        for sid, s in estado["sessoes"].items():
            inicio = de_iso(s.get("retomada_iniciada_em"))
            if (
                s.get("situacao") == "retomando"
                and inicio
                and agora() - inicio > timedelta(minutes=cfg["timeout_retomada_min"] + 30)
            ):
                s["situacao"] = "limite"
                s["proxima_verificacao"] = iso(agora())
                vencidas.append(sid)
        sinais = [] if seco else sessoes_a_sinalizar(estado, cfg)
    for sid in sinais:
        sinalizar(sid)
    if not vencidas:
        escrever("continuidade: nenhuma sessão vencida.")
    for sid in vencidas:
        _tratar(sid, cfg, seco)
    return 0


def _tratar(sid: str, cfg: dict, seco: bool) -> None:
    with estado_travado(gravar=not seco) as estado:
        s = estado["sessoes"].get(sid)
        if not s or s.get("situacao") != "limite":
            return
        s.setdefault("historico", [])
        limite = s.get("limite") or {}
        detectado = de_iso(limite.get("detectado_em")) or agora()
        primeira = de_iso(s.get("primeira_deteccao")) or detectado
        reset = de_iso(limite.get("reset_em"))
        teto = primeira + timedelta(hours=cfg["teto_horas"])
        motivo = None
        if s.get("tentativas", 0) >= cfg["max_tentativas"]:
            motivo = f"{s['tentativas']} tentativas sem sucesso"
        elif agora() > teto or (reset and reset > teto):
            motivo = f"limite além do teto de {cfg['teto_horas']}h" + (
                f" (reset {hora_local(reset)})" if reset else ""
            )
        elif not _proj(s) or not Path(_proj(s)).is_dir():
            motivo = "diretório da sessão não existe mais"
        if motivo:
            escrever(f"continuidade: {curto(sid)} -> abandonar ({motivo})")
            if not seco:
                s["situacao"] = "abandonada"
                s["historico"].append({"em": iso(agora()), "evento": "abandonada", "motivo": motivo})
                avisar(
                    estado,
                    cfg,
                    _proj(s),
                    f"desisti de retomar a sessão {curto(sid)}: {motivo}. Retome à mão "
                    f"(`claude --resume {sid}`). Pedido: {s.get('pedido') or '?'}",
                )
            return
        # Alguém já continuou (usuário, auto-continue nativo): há conversa nova no transcript.
        if transcript_avancou(s.get("transcript"), detectado + timedelta(minutes=2)):
            escrever(f"continuidade: {curto(sid)} -> já continuada por outro meio")
            if not seco:
                s["situacao"] = "retomada_por_outro"
                s["historico"].append({"em": iso(agora()), "evento": "retomada_por_outro"})
                registrar_log("retomada_por_outro", sessao=curto(sid))
            return
        viva = sessao_viva(sid)
        # `cli`/desktop têm o auto-continue nativo; `sdk-*` (Remote Control, -p) não.
        interativa = bool(viva) and not str(viva.get("entrypoint") or "").startswith("sdk")
        if interativa and not s.get("carencia_aplicada"):
            # Sessão aberta no terminal: dá a vez ao auto-continue nativo antes do fork.
            escrever(f"continuidade: {curto(sid)} -> sessão interativa viva; carência")
            if not seco:
                s["carencia_aplicada"] = True
                s["proxima_verificacao"] = iso(agora() + timedelta(minutes=cfg["carencia_nativa_min"]))
            return
        fork = bool(viva)
        escrever(f"continuidade: {curto(sid)} -> retomar ({'fork' if fork else 'no lugar'})")
        if seco:
            return
        s["situacao"] = "retomando"
        s["tentativas"] = s.get("tentativas", 0) + 1
        s["retomada_iniciada_em"] = iso(agora())
        s["historico"].append({"em": iso(agora()), "evento": "retomando", "fork": fork})
        avisar(
            estado,
            cfg,
            _proj(s),
            f"retomada automática da sessão {curto(sid)} iniciada "
            f"({'em sessão nova, a original segue aberta' if fork else 'na própria sessão'}; "
            f"tentativa {s['tentativas']}/{cfg['max_tentativas']}).",
        )
        nome = str(viva.get("name") or "")[:80] if viva else ""
        if nome:
            s["nome"] = nome  # a sessão do fork herda (ao_evento) para endereçar o relatório
        copia = dict(s)
        execucoes = execucoes_para_retomar(s)
        copia["_execucoes"] = execucoes
        enviar = [str(e["slug"]) for e in execucoes if e.get("slug")]
        antes = {str(e["slug"]): (e.get("passo_concluido"), e.get("situacao")) for e in execucoes if e.get("slug")}
        inicio_retomada = de_iso(s["retomada_iniciada_em"])

    resultado = executar_retomada(sid, copia, cfg, fork, nome or None)
    # Retomada que termina "ok" sem que cada execução listada confirme o recebimento
    # da instrução (registro `retomada` no execucao.py) não conta como encaminhada.
    faltam = nao_encaminhadas(enviar, inicio_retomada) if resultado["ok"] else []
    if faltam:
        resultado = dict(resultado, ok=False, motivo="execucoes_nao_encaminhadas", nao_encaminhadas=faltam)
    parados = sem_avanco(antes, inicio_retomada) if resultado["ok"] else []
    # Fork (ou nova tentativa no lugar de uma sessão nascida de fork): o dono está na
    # sessão original, então a resposta final vai para a fila dela. Vale também quando
    # faltou encaminhar execução: o que foi feito precisa chegar ao dono.
    entregar_a = sid if fork else copia.get("origem")
    relatorio_final = resultado.get("subtype") == "success" and bool(resultado.get("texto"))

    with estado_travado() as estado:
        s = estado["sessoes"].get(sid) or {k: v for k, v in copia.items() if k != "_execucoes"}
        estado["sessoes"][sid] = s
        destino_sid = resultado.get("sessao")
        destino = estado["sessoes"].get(destino_sid) if destino_sid and destino_sid != sid else None
        texto = resumo(resultado.get("texto") or "", 300)
        s["historico"].append(
            {
                "em": iso(agora()),
                "evento": "retomada_ok" if resultado["ok"] else "retomada_falhou",
                "codigo": resultado.get("codigo"),
                "subtype": resultado.get("subtype"),
                "motivo": resultado.get("motivo"),
                "sessao": curto(destino_sid),
            }
        )
        registrar_log(
            "retomada",
            sessao=curto(sid),
            ok=resultado["ok"],
            codigo=resultado.get("codigo"),
            subtype=resultado.get("subtype"),
            motivo=resultado.get("motivo"),
            limite=resultado.get("limite"),
            destino=curto(destino_sid),
        )
        # Só limite de novo (ou timeout) volta para a fila; outra falha (binário
        # ausente, sessão não encontrada, autenticação) para e mostra o motivo real.
        retomavel = bool(resultado.get("limite")) or resultado.get("motivo") == "timeout"
        faltam = resultado.get("nao_encaminhadas") or []
        if faltam:
            registrar_log("execucoes_nao_encaminhadas", sessao=curto(sid), slugs=faltam)
        guardado = None
        if entregar_a and relatorio_final:
            pai = estado["sessoes"].get(entregar_a) or {}
            guardado = enfileirar_relatorio(
                estado,
                entregar_a,
                _proj(pai) or _proj(s),
                destino_sid or (sid if not fork else None),
                str(resultado.get("texto") or ""),
                nome=pai.get("nome") or copia.get("origem_nome"),
            )
        if destino is not None:
            # Fork: a sessão nova carrega a tarefa (os ganchos dela já registraram).
            s["situacao"] = "continuada"
            s["continuada_em"] = destino_sid
            if faltam and destino.get("situacao") in ("retomando", "em_andamento", "concluida"):
                destino["limite"] = dict(s.get("limite") or {})
                destino["primeira_deteccao"] = destino.get("primeira_deteccao") or s.get("primeira_deteccao")
                _reagendar_encaminhamento(destino, cfg, s.get("janela_execucoes_desde"))
            elif not resultado["ok"] and destino.get("situacao") in ("retomando", "em_andamento"):
                _apos_falha(destino, cfg, texto, retomavel)
        elif faltam and s.get("situacao") in ("retomando", "em_andamento", "concluida"):
            _reagendar_encaminhamento(s, cfg)
        elif not resultado["ok"] and s.get("situacao") in ("retomando", "em_andamento", "concluida"):
            _apos_falha(s, cfg, texto, retomavel)
        elif resultado["ok"] and s.get("situacao") == "retomando":
            s["situacao"] = "concluida"
        alvo = destino or s
        if faltam:
            msg = (
                f"retomada da sessão {curto(sid)} terminou, mas NÃO encaminhou a subagente as execuções "
                f"{', '.join(faltam)} (sem registro `retomada` no execucao.py); "
                + (
                    f"nova tentativa ~{hora_local(de_iso(alvo.get('proxima_verificacao')))}."
                    if alvo.get("situacao") == "limite"
                    else "sem nova tentativa automática; retome à mão."
                )
            )
            if guardado:
                msg += (
                    f" O relatório do que foi feito vai para a sessão {curto(entregar_a)}, que é acordada "
                    "para mostrá-lo (ou o mostra na próxima mensagem do dono)."
                )
        elif resultado["ok"]:
            msg = f"retomada automática da sessão {curto(sid)} terminou às {hora_local(agora())}"
            if destino is not None:
                msg += f" na sessão {destino_sid} (`claude --resume {destino_sid}` para ver)"
            if guardado:
                msg += (
                    f". O relatório completo foi guardado para a sessão {curto(entregar_a)}, que é acordada "
                    "para mostrá-lo (ou o mostra na próxima mensagem do dono)"
                )
            msg += f". Resumo: {texto or '(sem texto)'}"
            if parados:
                msg += (
                    f" ATENÇÃO: {', '.join(parados)} confirmaram a instrução mas não avançaram nenhum "
                    "passo; confira se o subagente seguiu até o fim."
                )
        elif alvo.get("situacao") == "limite":
            msg = (
                f"retomada da sessão {curto(sid)} esbarrou no limite de novo; próxima tentativa "
                f"~{hora_local(de_iso(alvo.get('proxima_verificacao')))}."
            )
        else:
            causa = resultado.get("motivo") or resultado.get("subtype") or f"código {resultado.get('codigo')}"
            msg = (
                f"retomada da sessão {curto(sid)} falhou ({causa}): {texto}. Sem nova tentativa "
                f"automática; retome à mão (`claude --resume {sid}`)."
            )
        avisar(estado, cfg, _proj(s), msg)
    if guardado and cfg["acordar_sessao"]:
        sinalizar(str(entregar_a))


def _apos_falha(s: dict, cfg: dict, texto: str, retomavel: bool) -> None:
    if retomavel:
        _voltar_para_limite(s, cfg, texto)
    else:
        s["situacao"] = "falha"
        s["historico"].append({"em": iso(agora()), "evento": "falha", "erro": "retomada"})


def _reagendar_encaminhamento(s: dict, cfg: dict, janela: str | None = None) -> None:
    """Volta para a fila sem abrir janela nova: só as execuções não confirmadas são reenviadas.

    A janela das execuções fica em `janela_execucoes_desde`; `limite.detectado_em`
    passa a ser agora, senão a própria retomada que acabou de rodar conta como
    "transcript avançou" e o verificador desiste (`retomada_por_outro`).
    """
    limite = dict(s.get("limite") or {})
    s["janela_execucoes_desde"] = janela or s.get("janela_execucoes_desde") or limite.get("detectado_em")
    limite["detectado_em"] = iso(agora())
    s["limite"] = limite
    s["situacao"] = "limite"
    s.setdefault("historico", []).append({"em": iso(agora()), "evento": "execucoes_nao_encaminhadas"})
    s["proxima_verificacao"] = iso(agora() + timedelta(minutes=cfg["intervalo_min"]))


def _voltar_para_limite(s: dict, cfg: dict, texto: str) -> None:
    s["situacao"] = "limite"
    s.pop("janela_execucoes_desde", None)  # limite/timeout de novo: reenvia a todas
    limite = s.get("limite") or {}
    novo_reset = reset_do_texto(texto, agora())
    limite.update(
        detectado_em=iso(agora()), reset_em=iso(novo_reset), fonte_reset="texto" if novo_reset else None
    )
    s["limite"] = limite
    s["proxima_verificacao"] = iso(calcular_proxima(s, cfg))


# ------------------------------------------------------------ instalação
EVENTOS_GANCHO = ("UserPromptSubmit", "SessionStart", "Stop", "StopFailure", "Notification")


def registrar_hooks(arquivo: Path) -> int:
    """Acrescenta os ganchos ao settings.json indicado (idempotente, com backup)."""
    script = str(Path(__file__).resolve())
    if os.name == "nt":
        script = script.replace("\\", "/")
        gancho = {"type": "command", "command": "py", "args": ["-3", script], "timeout": 10}
    else:
        gancho = {"type": "command", "command": "python3", "args": [script], "timeout": 10}
    dados = json.loads(arquivo.read_text(encoding="utf-8")) if arquivo.exists() else {}
    hooks = dados.setdefault("hooks", {})
    novos = []
    for evento in EVENTOS_GANCHO:
        grupos = hooks.setdefault(evento, [])
        ja = any("continuidade.py" in json.dumps(h) for g in grupos for h in g.get("hooks", []))
        if not ja:
            grupo = {"hooks": [dict(gancho)]}
            if evento == "Notification":
                grupo["matcher"] = "quota_auto_resume_fired"
            grupos.append(grupo)
            novos.append(evento)
    if not novos:
        escrever(f"ganchos já registrados em {arquivo}")
        return 0
    if arquivo.exists():
        # Backup fora do repositório: ao lado do settings ele viraria arquivo não rastreado.
        pasta = DIR_ESTADO / "backups"
        pasta.mkdir(parents=True, exist_ok=True)
        copia = pasta / f"{arquivo.name}.{datetime.now():%Y%m%d%H%M%S}"
        shutil.copy2(arquivo, copia)
        escrever(f"backup: {copia}")
    arquivo.write_text(json.dumps(dados, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    escrever(f"ganchos registrados em {arquivo}: {', '.join(novos)}")
    return 0


def mostrar_status() -> int:
    cfg = carregar_config()
    estado = ler_estado()
    escrever(f"máquina: {MACHINE_PREFIX} · estado: {ARQ_ESTADO}")
    escrever(f"última verificação do agendador: {hora_local(de_iso(estado.get('ultima_verificacao')))}")
    escrever(
        f"claude: {localizar_claude(cfg) or 'NÃO ENCONTRADO'} · permissão: {cfg.get('permissao') or 'padrão'}"
    )
    for sid, s in estado["sessoes"].items():
        if s.get("situacao") in ("em_andamento", "concluida"):
            continue
        escrever(
            f"- {curto(sid)} {s.get('situacao')} tentativas={s.get('tentativas', 0)} "
            f"próxima={hora_local(de_iso(s.get('proxima_verificacao')))} cwd={s.get('cwd')}"
        )
    pendentes = sum(1 for a in estado["avisos"] if not a.get("entregue"))
    escrever(f"avisos não entregues: {pendentes}")
    for rel in estado["relatorios"]:
        if not rel.get("entregue_em"):
            escrever(
                f"relatório pendente {rel.get('id')} para {curto(rel.get('destino'))} "
                f"(guardado {hora_local(de_iso(rel.get('em')))}, {len(str(rel.get('texto') or ''))} caracteres)"
            )
    return 0


def entregar_relatorio_manual(destino: str, arquivo: Path, fork: str | None = None) -> int:
    """Põe na fila da sessão `destino` um relatório que não chegou (reenvio à mão)."""
    try:
        texto = arquivo.read_text(encoding="utf-8")
    except OSError as exc:
        escrever(f"não consegui ler {arquivo}: {type(exc).__name__}")
        return 1
    with estado_travado() as estado:
        s = estado["sessoes"].get(destino) or {}
        registro = enfileirar_relatorio(estado, destino, _proj(s), fork, texto, nome=s.get("nome"))
    if not registro:
        escrever("relatório vazio; nada guardado.")
        return 1
    if carregar_config()["acordar_sessao"]:
        sinalizar(destino)
    escrever(f"relatório {registro['id']} guardado para {curto(destino)}; ela é acordada para mostrá-lo.")
    return 0


def main() -> int:
    args = sys.argv[1:]
    if args:
        if sys.stdout is not None and hasattr(sys.stdout, "reconfigure"):
            sys.stdout.reconfigure(encoding="utf-8")
        if args[0] == "--verificar":
            try:
                return verificar(seco="--seco" in args)
            except Exception as exc:  # noqa: BLE001 - registra e sai; o timer tenta de novo
                registrar_log("erro_verificador", erro=f"{type(exc).__name__}: {resumo(str(exc), 200)}")
                return 1
        if args[0] == "--status":
            return mostrar_status()
        if args[0] == "--registrar-hooks" and len(args) > 1:
            return registrar_hooks(Path(args[1]))
        if args[0] == "--entregar-relatorio" and len(args) > 2:
            return entregar_relatorio_manual(args[1], Path(args[2]), args[3] if len(args) > 3 else None)
        escrever(
            "uso: continuidade.py [--verificar [--seco] | --status | --registrar-hooks <settings.json> | "
            "--entregar-relatorio <sessão> <arquivo> [<fork>]]"
        )
        return 2
    # Gancho: nunca pode travar nem derrubar a sessão.
    try:
        entrada = json.loads(sys.stdin.buffer.read().decode("utf-8", "replace") or "{}")
        contexto = ao_evento(entrada)
        evento = entrada.get("hook_event_name")
        if contexto and evento == "FileChanged":
            # `asyncRewake`: a saída 2 acorda a sessão com o que está no stderr.
            sys.stderr.buffer.write(contexto.encode("utf-8"))
            sys.stderr.buffer.flush()
            return 2
        especifico = {}
        if contexto and evento in ("UserPromptSubmit", "SessionStart"):
            especifico["additionalContext"] = contexto
        # Um `cd` da sessão esvazia a lista vigiada: por isso também no CwdChanged.
        if evento in ("SessionStart", "CwdChanged"):
            vigiados = caminhos_vigiados(entrada.get("session_id"))
            if vigiados:
                especifico["watchPaths"] = vigiados
        if especifico:
            saida = {"hookSpecificOutput": {"hookEventName": evento} | especifico}
            sys.stdout.buffer.write(json.dumps(saida, ensure_ascii=False).encode("utf-8"))
    except Exception as exc:  # noqa: BLE001
        try:
            registrar_log("erro_gancho", erro=type(exc).__name__)
        except Exception:  # noqa: BLE001
            pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
