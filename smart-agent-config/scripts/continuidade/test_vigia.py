"""Testes do vigia (`vigia.py`): só biblioteca padrão, sem rede, sem systemctl nem docker.

    python3 -m unittest discover -s scripts/continuidade -p 'test_*.py' -v
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
import unittest
from datetime import timedelta
from pathlib import Path
from unittest import mock

# A continuidade lê o diretório de estado na importação: aponta para um temporário
# antes de qualquer import, para o teste nunca tocar no ~/.claude real.
_TMP_CONT = tempfile.mkdtemp(prefix="vigia-cont-")
os.environ["ROTEADOR_CONTINUIDADE_DIR"] = _TMP_CONT
os.environ.setdefault("ROTEADOR_MACHINE", "TESTE")

sys.path.insert(0, str(Path(__file__).resolve().parent))
import vigia  # noqa: E402


class FalsoSistema:
    """Simula `systemctl` e `docker ps` e anota cada comando recebido."""

    def __init__(self, units: dict[str, dict], docker: str = "", docker_ok: bool = True):
        self.units = units
        self.docker = docker
        self.docker_ok = docker_ok
        self.comandos: list[list[str]] = []

    def __call__(self, comando: list[str], timeout: int = 30) -> tuple[int, str]:
        self.comandos.append(comando)
        if comando[:2] == ["systemctl", "show"]:
            props = self.units.get(comando[2], {"LoadState": "not-found", "ActiveState": "inactive"})
            return 0, "\n".join(f"{k}={v}" for k, v in props.items())
        if comando[:2] == ["systemctl", "list-units"]:
            return 0, "\n".join(f"{n} loaded active running x" for n in self.units)
        if comando[:2] == ["systemctl", "restart"]:
            self.units[comando[2]]["ActiveState"] = "active"
            return 0, ""
        if comando[:2] == ["systemctl", "reset-failed"]:
            self.units[comando[2]]["ActiveState"] = "inactive"
            return 0, ""
        if comando[:2] == ["docker", "ps"]:
            return (0, self.docker) if self.docker_ok else (1, "Cannot connect")
        return 1, "comando inesperado"

    def acoes(self, verbo: str) -> list[str]:
        return [c[2] for c in self.comandos if c[:2] == ["systemctl", verbo]]


def saudaveis() -> dict[str, dict]:
    ativo = {"LoadState": "loaded", "ActiveState": "active", "SubState": "running", "UnitFileState": "enabled"}
    return {
        "roteador-continuidade.timer": dict(ativo, SubState="waiting"),
        "roteador-continuidade.service": {
            "LoadState": "loaded", "ActiveState": "inactive", "SubState": "dead", "UnitFileState": "static",
        },
        "claude-rc.service": dict(ativo),
        "docker.service": dict(ativo),
        "actions.runner.dono-repo.maquina.service": dict(ativo),
    }


class BaseComDiretorio(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="vigia-"))
        self._dir_original = vigia.DIR_ESTADO
        vigia.DIR_ESTADO = self.tmp / "estado"
        vigia._SECO = False

    def tearDown(self):
        vigia.DIR_ESTADO = self._dir_original
        vigia._SECO = False

    def eventos(self) -> list[dict]:
        log = vigia.DIR_ESTADO / "log.jsonl"
        if not log.exists():
            return []
        return [json.loads(linha) for linha in log.read_text(encoding="utf-8").splitlines()]


class DecidirUnidade(unittest.TestCase):
    def test_servico_ativo_e_ok(self):
        self.assertEqual(vigia.decidir_unidade("servico", {"LoadState": "loaded", "ActiveState": "active"}), "ok")

    def test_servico_inativo_ou_em_falha_reinicia(self):
        for ativo in ("inactive", "failed"):
            props = {"LoadState": "loaded", "ActiveState": ativo, "UnitFileState": "enabled"}
            self.assertEqual(vigia.decidir_unidade("servico", props), "reiniciar")

    def test_oneshot_inativo_e_saudavel_e_em_falha_so_reset(self):
        self.assertEqual(vigia.decidir_unidade("oneshot", {"LoadState": "loaded", "ActiveState": "inactive"}), "ok")
        self.assertEqual(
            vigia.decidir_unidade("oneshot", {"LoadState": "loaded", "ActiveState": "failed"}), "reset_failed"
        )

    def test_transitorio_ausente_e_desligada_nao_reiniciam(self):
        self.assertEqual(
            vigia.decidir_unidade("servico", {"LoadState": "loaded", "ActiveState": "activating"}), "transitorio"
        )
        self.assertEqual(vigia.decidir_unidade("servico", {"LoadState": "not-found"}), "ausente")
        self.assertEqual(vigia.decidir_unidade("servico", {}), "ausente")
        props = {"LoadState": "loaded", "ActiveState": "inactive", "UnitFileState": "disabled"}
        self.assertEqual(vigia.decidir_unidade("timer", props), "desligada")


class VigiarUnidades(BaseComDiretorio):
    def test_tudo_saudavel_nao_reinicia_nada(self):
        falso = FalsoSistema(saudaveis())
        resumo = vigia.vigiar_unidades(vigia.ler_estado(), falso, seco=False, pausado=False)
        self.assertEqual(falso.acoes("restart"), [])
        self.assertEqual(falso.acoes("reset-failed"), [])
        self.assertEqual(len(resumo), 5)
        self.assertTrue(all(r.endswith("-> ok") for r in resumo))
        self.assertEqual(self.eventos(), [])

    def test_padrao_do_runner_e_expandido(self):
        falso = FalsoSistema(saudaveis())
        nomes = [u["nome"] for u in vigia.expandir_unidades(vigia.UNIDADES, falso)]
        self.assertIn("actions.runner.dono-repo.maquina.service", nomes)
        self.assertNotIn("actions.runner.*.service", nomes)

    def test_runner_ausente_e_registrado_sem_reinicio(self):
        units = saudaveis()
        del units["actions.runner.dono-repo.maquina.service"]
        falso = FalsoSistema(units)
        vigia.vigiar_unidades(vigia.ler_estado(), falso, seco=False, pausado=False)
        self.assertEqual(falso.acoes("restart"), [])
        self.assertEqual([e["evento"] for e in self.eventos()], ["unit_ausente"])

    def test_servico_caido_e_reiniciado_e_registrado(self):
        units = saudaveis()
        units["claude-rc.service"].update(ActiveState="failed", SubState="failed")
        falso = FalsoSistema(units)
        vigia.vigiar_unidades(vigia.ler_estado(), falso, seco=False, pausado=False)
        self.assertEqual(falso.acoes("restart"), ["claude-rc.service"])
        # Em `failed` (p.ex. start-limit-hit), o contador é zerado antes do restart.
        verbos = [c[1] for c in falso.comandos if c[1] in ("reset-failed", "restart")]
        self.assertEqual(verbos, ["reset-failed", "restart"])
        evento = self.eventos()[-1]
        self.assertEqual(evento["evento"], "unit_reiniciada")
        self.assertTrue(evento["ok"])
        self.assertEqual(evento["tentativa_1h"], 1)

    def test_servico_inativo_sem_falha_nao_recebe_reset_failed(self):
        units = saudaveis()
        units["docker.service"].update(ActiveState="inactive", SubState="dead")
        falso = FalsoSistema(units)
        vigia.vigiar_unidades(vigia.ler_estado(), falso, seco=False, pausado=False)
        self.assertEqual(falso.acoes("reset-failed"), [])
        self.assertEqual(falso.acoes("restart"), ["docker.service"])

    def test_pausado_registra_uma_vez_por_hora(self):
        estado = vigia.ler_estado()
        for _ in range(3):
            units = saudaveis()
            units["docker.service"].update(ActiveState="failed")
            vigia.vigiar_unidades(estado, FalsoSistema(units), seco=False, pausado=True)
        sem_acao = [e for e in self.eventos() if e["evento"] == "unit_caida_sem_acao"]
        self.assertEqual(len(sem_acao), 1)

    def test_limite_de_reinicios_por_hora(self):
        estado = vigia.ler_estado()
        for _ in range(vigia.MAX_REINICIOS_HORA + 2):
            units = saudaveis()
            units["docker.service"].update(ActiveState="inactive", SubState="dead")
            vigia.vigiar_unidades(estado, FalsoSistema(units), seco=False, pausado=False)
        reinicios = [e for e in self.eventos() if e["evento"] == "unit_reiniciada"]
        limites = [e for e in self.eventos() if e["evento"] == "unit_limite_reinicios"]
        self.assertEqual(len(reinicios), vigia.MAX_REINICIOS_HORA)
        self.assertEqual(len(limites), 1, "o limite é registrado uma vez por hora, não a cada ciclo")
        self.assertEqual([e["tentativa_1h"] for e in reinicios], list(range(1, vigia.MAX_REINICIOS_HORA + 1)))

    def test_reinicios_antigos_saem_da_janela(self):
        estado = vigia.ler_estado()
        velho = vigia.iso(vigia.agora() - timedelta(hours=2))
        estado["reinicios"]["docker.service"] = [velho] * vigia.MAX_REINICIOS_HORA
        units = saudaveis()
        units["docker.service"].update(ActiveState="inactive")
        falso = FalsoSistema(units)
        vigia.vigiar_unidades(estado, falso, seco=False, pausado=False)
        self.assertEqual(falso.acoes("restart"), ["docker.service"])
        self.assertEqual(len(estado["reinicios"]["docker.service"]), 1)

    def test_oneshot_em_falha_so_recebe_reset_failed(self):
        units = saudaveis()
        units["roteador-continuidade.service"].update(ActiveState="failed")
        falso = FalsoSistema(units)
        vigia.vigiar_unidades(vigia.ler_estado(), falso, seco=False, pausado=False)
        self.assertEqual(falso.acoes("restart"), [])
        self.assertEqual(falso.acoes("reset-failed"), ["roteador-continuidade.service"])

    def test_unit_desabilitada_de_proposito_nao_e_religada(self):
        units = saudaveis()
        units["claude-rc.service"].update(ActiveState="inactive", UnitFileState="disabled")
        falso = FalsoSistema(units)
        vigia.vigiar_unidades(vigia.ler_estado(), falso, seco=False, pausado=False)
        self.assertEqual(falso.acoes("restart"), [])
        self.assertEqual(self.eventos()[-1]["evento"], "unit_desligada")

    def test_seco_e_pausado_nao_agem(self):
        for kwargs in ({"seco": True, "pausado": False}, {"seco": False, "pausado": True}):
            units = saudaveis()
            units["docker.service"].update(ActiveState="failed")
            falso = FalsoSistema(units)
            vigia.vigiar_unidades(vigia.ler_estado(), falso, **kwargs)
            self.assertEqual(falso.acoes("restart"), [], kwargs)


DOCKER = "\n".join(
    [
        "smart-core-v2-prod-runtime_api-1\trunning\tUp 2 hours (healthy)\tsmart-core-v2-prod",
        "smart-core-v2-prod-worker-1\trunning\tUp 2 hours (unhealthy)\tsmart-core-v2-prod",
        "smart-core-v2-dev-minio-setup-1\texited\tExited (0) 3 minutes ago\tsmart-core-v2-dev",
        "smart-core-v2-dev-migrate-1\texited\tExited (1) 3 minutes ago\tsmart-core-v2-dev",
        "smart-core-v2-dev-ia_engine-1\trestarting\tRestarting (1) 5 seconds ago\tsmart-core-v2-dev",
        "outro-projeto-app-1\texited\tExited (137) 1 hour ago\tpaulo-ecoprint-app",
        "avulso\texited\tExited (2) 1 hour ago\t",
    ]
)


class VigiarContainers(BaseComDiretorio):
    def test_problema_container(self):
        self.assertIsNone(vigia.problema_container("running", "Up 1 hour (healthy)"))
        self.assertIsNone(vigia.problema_container("running", "Up 1 hour"))
        self.assertEqual(vigia.problema_container("running", "Up 1 hour (unhealthy)"), "unhealthy")
        self.assertIsNone(vigia.problema_container("exited", "Exited (0) 1 minute ago"))
        self.assertEqual(vigia.problema_container("exited", "Exited (137) 1 minute ago"), "exited(137)")
        self.assertEqual(vigia.problema_container("restarting", "Restarting (1)"), "restarting")
        self.assertEqual(vigia.problema_container("dead", ""), "dead")

    def test_so_registra_e_so_projetos_smart_core(self):
        falso = FalsoSistema({}, docker=DOCKER)
        estado = vigia.ler_estado()
        resumo = vigia.vigiar_containers(estado, falso)
        self.assertEqual(
            sorted(estado["containers"]),
            ["smart-core-v2-dev-ia_engine-1", "smart-core-v2-dev-migrate-1", "smart-core-v2-prod-worker-1"],
        )
        self.assertEqual(len(resumo), 3)
        # Nenhum comando além do `docker ps`: o vigia nunca reinicia nem para container.
        self.assertEqual([c[:2] for c in falso.comandos], [["docker", "ps"]])

    def test_registra_na_mudanca_de_estado(self):
        estado = vigia.ler_estado()
        vigia.vigiar_containers(estado, FalsoSistema({}, docker=DOCKER))
        vigia.vigiar_containers(estado, FalsoSistema({}, docker=DOCKER))
        problemas = [e for e in self.eventos() if e["evento"] == "container_com_problema"]
        self.assertEqual(len(problemas), 3, "o mesmo problema não é registrado a cada ciclo")
        so_saudavel = DOCKER.splitlines()[0]
        vigia.vigiar_containers(estado, FalsoSistema({}, docker=so_saudavel))
        normalizados = [e for e in self.eventos() if e["evento"] == "container_normalizado"]
        self.assertEqual(len(normalizados), 3)
        self.assertEqual(estado["containers"], {})

    def test_docker_indisponivel(self):
        resumo = vigia.vigiar_containers(vigia.ler_estado(), FalsoSistema({}, docker_ok=False))
        self.assertEqual(resumo, ["docker ps falhou"])
        self.assertEqual(self.eventos()[-1]["evento"], "docker_indisponivel")


class VigiarExecucoes(BaseComDiretorio):
    def setUp(self):
        super().setUp()
        self.dir_exec = self.tmp / "execucao"
        self.dir_proj = self.tmp / "projects"
        self.dir_exec.mkdir()
        self.dir_proj.mkdir()
        self.sinais: list[tuple[str, str]] = []

    def sinalizar(self, execucao: dict, texto: str) -> str:
        self.sinais.append((execucao["slug"], texto))
        return "avisado"

    def gravar(self, slug: str, situacao: str, minutos_atras: int, **extra) -> None:
        dado = {
            "slug": slug,
            "situacao": situacao,
            "passo_concluido": "push",
            "proximo_passo": "ci_branch",
            "branch": f"feature/{slug}",
            "atualizado_em": vigia.iso(vigia.agora() - timedelta(minutes=minutos_atras)),
            "session_id": None,
            "subagente": {"tipo": "Devops Specialist", "id": None, "modelo": "opus"},
        } | extra
        (self.dir_exec / f"{slug}.json").write_text(json.dumps(dado), encoding="utf-8")

    def vigiar(self, estado: dict, seco: bool = False) -> list[str]:
        return vigia.vigiar_execucoes(
            estado, seco=seco, sinalizar=self.sinalizar, dir_execucao=self.dir_exec, dir_projetos=self.dir_proj
        )

    def test_so_em_andamento_parada_ha_mais_de_30_min_e_sinalizada(self):
        self.gravar("parada", "em_andamento", 45)
        self.gravar("recente", "em_andamento", 10)
        self.gravar("esperando", "aguardando_dono", 600)
        self.gravar("feita", "concluido", 600)
        self.gravar("travada", "bloqueado", 600)
        (self.dir_exec / "log.jsonl").write_text("{}\n", encoding="utf-8")
        resumo = self.vigiar(vigia.ler_estado())
        self.assertEqual([s for s, _ in self.sinais], ["parada"])
        self.assertEqual(len(resumo), 1)
        self.assertIn("execucao.py verificar parada", self.sinais[0][1])

    def test_sinaliza_uma_vez_por_parada_e_relembra_depois(self):
        self.gravar("parada", "em_andamento", 45)
        estado = vigia.ler_estado()
        self.vigiar(estado)
        self.vigiar(estado)
        self.assertEqual(len(self.sinais), 1)
        estado["execucoes"]["parada"]["sinalizado_em"] = vigia.iso(
            vigia.agora() - timedelta(hours=vigia.RELEMBRAR_H + 1)
        )
        self.vigiar(estado)
        self.assertEqual(len(self.sinais), 2)

    def test_coberta_vira_aviso_quando_a_retomada_acaba_sem_mexer_nela(self):
        self.gravar("parada", "em_andamento", 45)
        estado = vigia.ler_estado()
        canais = iter(["coberta", "coberta", "avisado"])
        chamadas: list[str] = []

        def sinalizar(execucao: dict, texto: str) -> str:
            chamadas.append(next(canais))
            return chamadas[-1]

        self.sinalizar = sinalizar
        for _ in range(4):
            self.vigiar(estado)
        self.assertEqual(chamadas, ["coberta", "coberta", "avisado"])
        self.assertEqual([e["canal"] for e in self.eventos()], ["coberta", "avisado"])

    def test_transcript_do_subagente_recente_conta_como_progresso(self):
        self.gravar("aguardando-ci", "em_andamento", 90, subagente={"id": "abc123"})
        transcript = self.dir_proj / "-projeto" / "sessao-x" / "subagents" / "agent-abc123.jsonl"
        transcript.parent.mkdir(parents=True)
        transcript.write_text("{}\n", encoding="utf-8")
        self.vigiar(vigia.ler_estado())
        self.assertEqual(self.sinais, [])

    def test_transcript_antigo_nao_esconde_a_parada(self):
        self.gravar("parada", "em_andamento", 90, session_id="sessao-y")
        transcript = self.dir_proj / "-projeto" / "sessao-y.jsonl"
        transcript.parent.mkdir(parents=True)
        transcript.write_text("{}\n", encoding="utf-8")
        velho = (vigia.agora() - timedelta(hours=2)).timestamp()
        os.utime(transcript, (velho, velho))
        self.vigiar(vigia.ler_estado())
        self.assertEqual([s for s, _ in self.sinais], ["parada"])

    def transcript(self, nome: str, comando: str, minutos_atras: int = 0, ferramenta: str = "tool_use") -> None:
        """Transcript com um comando de terminal (ou um texto, se `ferramenta` for "text")."""
        bloco = {"type": ferramenta, "name": "Bash", "input": {"command": comando}, "text": comando}
        caminho = self.dir_proj / "-projeto" / nome
        caminho.parent.mkdir(parents=True, exist_ok=True)
        linha = {"type": "assistant", "message": {"content": [bloco]}}
        caminho.write_text("não é json\n" + json.dumps(linha) + "\n", encoding="utf-8")
        quando = (vigia.agora() - timedelta(minutes=minutos_atras)).timestamp()
        os.utime(caminho, (quando, quando))

    def test_condutor_ativo_sem_id_registrado_conta_como_progresso(self):
        # Caso real (22/12): a retomada conduzia por outra sessão, sem id na execução.
        self.gravar("sugestao", "em_andamento", 45)
        self.transcript("fork/subagents/agent-z9.jsonl", "X=.claude/hooks/execucao.py; python3 $X passo sugestao push")
        self.vigiar(vigia.ler_estado())
        self.assertEqual(self.sinais, [])

    def test_condutor_em_laco_conta_como_progresso(self):
        for slug in ("fatia-a", "fatia-b", "fatia-c"):
            self.gravar(slug, "em_andamento", 45)
        self.transcript("s.jsonl", 'for s in fatia-a fatia-b; do python3 execucao.py passo "$s" merge; done')
        self.transcript("t.jsonl", "S=fatia-c; python3 execucao.py passo $S merge")
        self.vigiar(vigia.ler_estado())
        self.assertEqual(self.sinais, [])

    def test_condutor_que_parou_nao_esconde_a_parada(self):
        self.gravar("parada", "em_andamento", 90)
        self.transcript("s/subagents/agent-a.jsonl", "python3 execucao.py passo parada push", minutos_atras=60)
        self.vigiar(vigia.ler_estado())
        self.assertEqual([s for s, _ in self.sinais], ["parada"])

    def test_quem_so_cita_a_execucao_nao_esconde_a_parada(self):
        self.gravar("parada", "em_andamento", 45)
        self.transcript("a.jsonl", "python3 execucao.py verificar parada")
        self.transcript("b.jsonl", "python3 execucao.py passo parada-outra push")
        self.transcript("d.jsonl", 'python3 execucao.py passo "$s" push  # parada')
        self.transcript("c.jsonl", "rode execucao.py passo parada push", ferramenta="text")
        self.vigiar(vigia.ler_estado())
        self.assertEqual([s for s, _ in self.sinais], ["parada"])

    def test_execucoes_da_mesma_branch_dividem_o_condutor(self):
        self.gravar("provedor", "em_andamento", 45, branch="feature/maritaca")
        self.gravar("padrao", "em_andamento", 45, branch="feature/maritaca")
        self.gravar("alheia", "em_andamento", 45)
        self.transcript("s/subagents/agent-a.jsonl", "python3 execucao.py passo padrao push")
        self.vigiar(vigia.ler_estado())
        self.assertEqual([s for s, _ in self.sinais], ["alheia"])

    def test_execucao_que_voltou_a_andar_sai_do_estado(self):
        self.gravar("parada", "em_andamento", 45)
        estado = vigia.ler_estado()
        self.vigiar(estado)
        self.assertIn("parada", estado["execucoes"])
        self.gravar("parada", "em_andamento", 1)
        self.vigiar(estado)
        self.assertNotIn("parada", estado["execucoes"])

    def test_seco_nao_sinaliza(self):
        self.gravar("parada", "em_andamento", 45)
        vigia._SECO = True
        self.vigiar(vigia.ler_estado(), seco=True)
        self.assertEqual(self.sinais, [])
        self.assertEqual(self.eventos(), [])


class CanalDaContinuidade(BaseComDiretorio):
    """Usa o `continuidade.py` real, com estado num diretório temporário."""

    def setUp(self):
        super().setUp()
        self.cont = vigia._continuidade()
        self.assertIsNotNone(self.cont)
        self.assertEqual(str(self.cont.DIR_ESTADO), _TMP_CONT)
        self.cont.ARQ_ESTADO.unlink(missing_ok=True)

    def test_aviso_entra_na_fila_da_continuidade_sem_retomar(self):
        canal = vigia.sinalizar_pela_continuidade({"slug": "x", "session_id": None}, "[vigia] teste")
        self.assertEqual(canal, "avisado")
        estado = self.cont.ler_estado()
        self.assertEqual(estado["avisos"][-1]["texto"], "[vigia] teste")
        self.assertEqual(estado["avisos"][-1]["cwd"], self.cont._norm(str(vigia.RAIZ)))
        # Nenhuma sessão foi posta em `limite`: o vigia não aciona retomada.
        self.assertEqual(estado["sessoes"], {})

    def test_sessao_ja_em_limite_fica_com_a_continuidade(self):
        with self.cont.estado_travado() as estado:
            estado["sessoes"]["sess-1"] = {"sid": "sess-1", "situacao": "limite", "historico": []}
        canal = vigia.sinalizar_pela_continuidade({"slug": "x", "session_id": "sess-1"}, "[vigia] teste")
        self.assertEqual(canal, "coberta")
        self.assertEqual(self.cont.ler_estado()["avisos"], [])

    def test_execucao_sem_sessao_fica_com_a_retomada_que_a_cobre(self):
        with self.cont.estado_travado() as estado:
            estado["sessoes"]["sess-3"] = {"sid": "sess-3", "situacao": "limite", "historico": []}
        with mock.patch.object(self.cont, "execucoes_para_retomar", return_value=[{"slug": "x"}]):
            coberta = vigia.sinalizar_pela_continuidade({"slug": "x", "session_id": None}, "[vigia] teste")
            outra = vigia.sinalizar_pela_continuidade({"slug": "y", "session_id": None}, "[vigia] teste")
        self.assertEqual((coberta, outra), ("coberta", "avisado"))

    def test_aviso_usa_a_pasta_da_sessao_registrada(self):
        with self.cont.estado_travado() as estado:
            estado["sessoes"]["sess-2"] = {
                "sid": "sess-2", "situacao": "concluida", "cwd_projeto": "/tmp/projeto", "historico": [],
            }
        vigia.sinalizar_pela_continuidade({"slug": "x", "session_id": "sess-2"}, "[vigia] teste")
        self.assertEqual(self.cont.ler_estado()["avisos"][-1]["cwd"], self.cont._norm("/tmp/projeto"))


class ContinuidadeAtrasada(BaseComDiretorio):
    def atraso(self, ativo: str) -> str | None:
        units = saudaveis()
        units["roteador-continuidade.service"]["ActiveState"] = ativo
        falsa = mock.Mock()
        falsa.ler_estado.return_value = {"ultima_verificacao": vigia.iso(vigia.agora() - timedelta(minutes=90))}
        with mock.patch.object(vigia, "_continuidade", return_value=falsa):
            return vigia.continuidade_atrasada(vigia.agora(), FalsoSistema(units))

    def test_retomada_em_curso_nao_e_atraso(self):
        self.assertIsNone(self.atraso("activating"))

    def test_servico_parado_com_marca_velha_e_atraso(self):
        self.assertIsNotNone(self.atraso("inactive"))


class Ciclo(BaseComDiretorio):
    def test_ciclo_saudavel_grava_status_e_nao_age(self):
        falso = FalsoSistema(saudaveis(), docker=DOCKER.splitlines()[0])
        original = vigia.DIR_EXECUCAO
        vigia.DIR_EXECUCAO = self.tmp / "sem-execucoes"
        try:
            self.assertEqual(vigia.ciclo(falso), 0)
        finally:
            vigia.DIR_EXECUCAO = original
        self.assertEqual(falso.acoes("restart"), [])
        status = (vigia.DIR_ESTADO / "status.txt").read_text(encoding="utf-8")
        self.assertIn("containers com problema (só registro): 0", status)
        self.assertEqual(oct((vigia.DIR_ESTADO / "estado.json").stat().st_mode & 0o777), "0o600")

    def test_ciclo_seco_nao_grava_nada(self):
        units = saudaveis()
        units["docker.service"].update(ActiveState="failed")
        falso = FalsoSistema(units, docker=DOCKER)
        original = vigia.DIR_EXECUCAO
        vigia.DIR_EXECUCAO = self.tmp / "sem-execucoes"
        try:
            vigia.ciclo(falso, seco=True)
        finally:
            vigia.DIR_EXECUCAO = original
        self.assertEqual(falso.acoes("restart"), [])
        self.assertFalse(vigia.DIR_ESTADO.exists())


if __name__ == "__main__":
    unittest.main()
