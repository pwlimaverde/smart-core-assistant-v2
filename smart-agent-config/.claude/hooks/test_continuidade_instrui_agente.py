"""Retomada automática instrui cada execução pendente a continuar (caso de 10/12).

Em 10/12 a sessão df41a785 parou por limite com dois subagentes em segundo
plano: fotos de perfil + beta do Windows e monitoramento. A retomada das 04:15
levou só o "último pedido" (o monitoramento), abriu o subagente em segundo plano
dentro do `claude -p` (morto quando o processo saiu, às 04:25) e o verificador
registrou "retomada_ok". As fotos nunca receberam instrução de continuar.

Agora a instrução lista cada execução `em_andamento` do execucao.py, e a
retomada só conta como encaminhada quando cada uma registra `retomada`.
Estado em diretórios temporários; nada em `~/.claude` é tocado. Sem rede.
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import continuidade as c  # noqa: E402
import execucao as e  # noqa: E402

CWD = str(c.RAIZ_REPOSITORIO / "smart-agent-config")
DETECTADO = datetime(2026, 12, 10, 1, 7, 7, tzinfo=timezone.utc)
RELOGIO = datetime(2026, 12, 10, 4, 15, 2, tzinfo=timezone.utc)


class _Base(unittest.TestCase):
    def setUp(self):
        self._estado = tempfile.TemporaryDirectory()
        self._exec = tempfile.TemporaryDirectory()
        base = Path(self._estado.name)
        self._patches = [
            mock.patch.object(c, "DIR_ESTADO", base),
            mock.patch.object(c, "ARQ_ESTADO", base / "estado.json"),
            mock.patch.object(c, "ARQ_LOG", base / "log.jsonl"),
            mock.patch.object(c, "ARQ_STATUS", base / "status.txt"),
            mock.patch.object(c, "ARQ_CONFIG_LOCAL", base / "config.json"),
            mock.patch.object(c, "TRAVA_ESTADO", base / "estado.lock"),
            mock.patch.object(c, "TRAVA_VERIFICACAO", base / "verificar.lock"),
            mock.patch.object(e, "DIR_EXECUCAO", Path(self._exec.name)),
        ]
        for p in self._patches:
            p.start()
        os.environ.pop(c.ENV_ORIGEM, None)

    def tearDown(self):
        for p in reversed(self._patches):
            p.stop()
        self._estado.cleanup()
        self._exec.cleanup()

    def execucao(self, slug: str, situacao: str = "em_andamento", passo: str = "push", **extra) -> dict:
        estado = e.novo_estado(slug, f"pedido de {slug}", f"fix/{slug}", especialista="Backend Specialist",
                               modelo="opus")
        estado.update(situacao=situacao, passo_concluido=passo, proximo_passo=e.proximo(passo))
        estado.update(extra)
        # Gravada antes do limite: execução parada junto com a sessão.
        with mock.patch.object(e, "agora", return_value=c.iso(DETECTADO - timedelta(minutes=5))):
            e.gravar(estado)
        return estado

    def sessao(self) -> dict:
        return {
            "sid": "df41",
            "situacao": "limite",
            "tentativas": 0,
            "historico": [],
            "cwd": CWD,
            "cwd_projeto": CWD,
            "transcript": None,
            "pedido": "fique monitorando com um time para reiniciar o serviço caso pare por algum motivo",
            "limite": {"erro": "rate_limit", "detectado_em": c.iso(DETECTADO)},
            "primeira_deteccao": c.iso(DETECTADO),
            "proxima_verificacao": "2026-12-10T04:13:00+00:00",
        }


class InstrucaoListaExecucoes(_Base):
    def test_execucao_pendente_de_subagente_gera_instrucao(self):
        self.execucao("avatar-parser-evolution")
        s = self.sessao()
        texto = c.instrucao(s, dict(c.PADRAO), origem="df41", execucoes=c.execucoes_para_retomar(s))
        self.assertIn("`avatar-parser-evolution`", texto)
        self.assertIn("próximo `ci_branch`", texto)
        self.assertIn("subagente `Backend Specialist` (opus)", texto)
        self.assertIn("continue do próximo passo sem refazer push, merge ou deploy", texto)
        self.assertIn(f"{c.DIR_HOOKS / 'execucao.py'} retomada <slug>", texto)
        self.assertIn("run_in_background: false", texto)
        # O relatório vai para a sessão original pela fila do gancho (fix de 18/12).
        self.assertIn("sessão original df41 sozinho", texto)

    def test_concluida_bloqueada_e_aguardando_dono_nao_geram(self):
        self.execucao("pronta", situacao="concluido", passo="relatorio")
        self.execucao("travada", situacao="bloqueado")
        self.execucao("com-o-dono", situacao="aguardando_dono", passo="relatorio")
        s = self.sessao()
        self.assertEqual(c.execucoes_para_retomar(s), [])
        texto = c.instrucao(s, dict(c.PADRAO), execucoes=c.execucoes_para_retomar(s))
        self.assertNotIn("Execuções ponta a ponta", texto)

    def test_nao_repete_instrucao_ja_enviada_na_mesma_janela(self):
        enviada = self.execucao("vigia-servicos-vps")
        self.execucao("avatar-parser-evolution")
        e.registrar_retomada(enviada, especialista="Devops Specialist", modelo="opus")
        e.gravar(enviada)
        slugs = [x["slug"] for x in c.execucoes_para_retomar(self.sessao())]
        self.assertEqual(slugs, ["avatar-parser-evolution"])

    def test_registro_anterior_a_janela_nao_conta(self):
        antiga = self.execucao("vigia-servicos-vps")
        antiga["retomada"] = {"em": c.iso(DETECTADO - timedelta(days=3))}
        e.gravar(antiga)
        slugs = [x["slug"] for x in c.execucoes_para_retomar(self.sessao())]
        self.assertEqual(slugs, ["vigia-servicos-vps"])

    def test_execucao_de_outra_sessao_nao_entra(self):
        self.execucao("da-outra", session_id="outra-sessao")
        self.execucao("desta", session_id="df41")
        self.execucao("do-fork", session_id="original")
        s = dict(self.sessao(), origem="original")
        self.assertEqual(sorted(x["slug"] for x in c.execucoes_para_retomar(s)), ["desta", "do-fork"])

    def test_sem_dono_e_avancada_depois_do_limite_nao_entra(self):
        viva = self.execucao("conduzida-por-outro")
        with mock.patch.object(e, "agora", return_value=c.iso(DETECTADO + timedelta(hours=1))):
            e.gravar(viva)  # alguém avançou depois do limite, sem passar pela retomada
        self.execucao("parada")
        self.assertEqual([x["slug"] for x in c.execucoes_para_retomar(self.sessao())], ["parada"])

    def test_execucao_sem_slug_e_ignorada(self):
        self.assertEqual(c.nao_encaminhadas(["Slug Invalido"], DETECTADO), [])

    def test_concluida_durante_a_retomada_nao_e_falta(self):
        est = self.execucao("fechou-sozinha")
        est["situacao"] = "concluido"
        e.gravar(est)  # fechou durante a retomada, sem registro `retomada`
        self.assertEqual(c.nao_encaminhadas(["fechou-sozinha"], DETECTADO), [])

    def test_grupo_vira_um_subagente_so(self):
        for slug in ("avatar-parser-evolution", "avatar-windows-contatos"):
            est = self.execucao(slug)
            e.definir_grupo(est, "avatares-contatos-e-beta-windows", "Architect Specialist", "opus")
            with mock.patch.object(e, "agora", return_value=c.iso(DETECTADO - timedelta(minutes=1))):
                e.gravar(est)
        texto = c.instrucao(self.sessao(), dict(c.PADRAO), execucoes=c.execucoes_para_retomar(self.sessao()))
        self.assertEqual(texto.count("- subagente `Architect Specialist` (opus)"), 1)
        self.assertIn("`avatar-windows-contatos`", texto)

    def test_nova_tentativa_no_lugar_de_fork_manda_relatorio_a_original(self):
        s = dict(self.sessao(), origem="df41-original")
        texto = c.instrucao(s, dict(c.PADRAO))
        self.assertIn("sessão original df41-original sozinho", texto)


class TratarConfirmaEncaminhamento(_Base):
    def preparar(self) -> None:
        c.ARQ_ESTADO.write_text(
            json.dumps({"versao": 1, "avisos": [], "sessoes": {"df41": self.sessao()}}), encoding="utf-8"
        )

    def tratar(self, efeito) -> mock.MagicMock:
        retorno = {"ok": True, "codigo": 0, "subtype": "success", "sessao": None, "texto": "feito"}

        def executar(*args, **kwargs):
            efeito()
            return retorno

        with mock.patch.object(c, "sessao_viva", return_value=None), mock.patch.object(
            c, "executar_retomada", side_effect=executar
        ) as chamada, mock.patch.object(c, "escrever"), mock.patch.object(c, "notificar"), mock.patch.object(
            c, "agora", return_value=RELOGIO
        ):
            c._tratar("df41", c.carregar_config(), seco=False)
        return chamada

    def estado(self) -> dict:
        return json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))

    def test_sem_registro_de_retomada_nao_conta_como_encaminhada(self):
        self.execucao("avatar-parser-evolution")
        self.preparar()
        chamada = self.tratar(lambda: None)  # a sessão terminou "ok" sem reabrir o subagente
        self.assertEqual([x["slug"] for x in chamada.call_args.args[1]["_execucoes"]], ["avatar-parser-evolution"])
        s = self.estado()["sessoes"]["df41"]
        self.assertEqual(s["situacao"], "limite")  # volta para a fila
        self.assertEqual(s["janela_execucoes_desde"], c.iso(DETECTADO))  # mesma janela
        self.assertEqual(s["limite"]["detectado_em"], c.iso(RELOGIO))  # não vira "retomada_por_outro"
        avisos = [a["texto"] for a in self.estado()["avisos"]]
        self.assertTrue(any("NÃO encaminhou" in a and "avatar-parser-evolution" in a for a in avisos))
        self.assertNotIn("_execucoes", s)

    def test_nova_tentativa_reenvia_so_quem_nao_confirmou(self):
        confirmou = self.execucao("vigia-servicos-vps")
        self.execucao("avatar-parser-evolution")
        self.preparar()

        def so_o_vigia_confirma():
            with mock.patch.object(e, "agora", return_value=c.iso(RELOGIO + timedelta(minutes=1))):
                e.gravar(e.registrar_retomada(confirmou, especialista="Devops Specialist", modelo="opus"))

        self.tratar(so_o_vigia_confirma)
        s = self.estado()["sessoes"]["df41"]
        slugs = [x["slug"] for x in c.execucoes_para_retomar(s)]
        self.assertEqual(slugs, ["avatar-parser-evolution"])
        # Na segunda passada (15 min depois) a retomada roda de novo, com o transcript avançado.
        with mock.patch.object(c, "transcript_avancou", return_value=False) as avancou, mock.patch.object(
            c, "sessao_viva", return_value=None
        ), mock.patch.object(c, "executar_retomada", return_value={"ok": True, "sessao": None, "texto": ""}) as ex, \
                mock.patch.object(c, "escrever"), mock.patch.object(c, "notificar"), mock.patch.object(
                    c, "agora", return_value=RELOGIO + timedelta(minutes=16)):
            c._tratar("df41", c.carregar_config(), seco=False)
        self.assertEqual(avancou.call_args.args[1], RELOGIO + timedelta(minutes=2))
        self.assertEqual([x["slug"] for x in ex.call_args.args[1]["_execucoes"]], ["avatar-parser-evolution"])

    def test_com_registro_de_retomada_conclui(self):
        est = self.execucao("avatar-parser-evolution")
        self.preparar()

        def subagente_confirma():
            with mock.patch.object(e, "agora", return_value=c.iso(RELOGIO + timedelta(minutes=1))):
                e.gravar(e.registrar_retomada(est, especialista="Architect Specialist", modelo="opus"))

        self.tratar(subagente_confirma)
        s = self.estado()["sessoes"]["df41"]
        self.assertEqual(s["situacao"], "concluida")
        avisos = [a["texto"] for a in self.estado()["avisos"]]
        self.assertTrue(any("terminou às" in a for a in avisos))
        # Confirmou e não avançou nenhum passo (subagente morto cedo?): o dono é avisado.
        self.assertTrue(any("não avançaram nenhum passo" in a for a in avisos))

    def test_confirmou_e_avancou_sem_alerta(self):
        est = self.execucao("avatar-parser-evolution")
        self.preparar()

        def subagente_avanca():
            with mock.patch.object(e, "agora", return_value=c.iso(RELOGIO + timedelta(minutes=1))):
                e.registrar_retomada(est, especialista="Architect Specialist", modelo="opus")
                e.aplicar_passo(est, "ci_branch")
                e.gravar(est)

        self.tratar(subagente_avanca)
        self.assertFalse(any("não avançaram" in a["texto"] for a in self.estado()["avisos"]))

    def test_sem_execucoes_pendentes_segue_como_antes(self):
        self.preparar()
        self.tratar(lambda: None)
        self.assertEqual(self.estado()["sessoes"]["df41"]["situacao"], "concluida")


class CliRetomada(_Base):
    def test_cli_registra_retomada_e_grupo(self):
        self.execucao("avatar-windows-contatos", passo="planejado")
        with mock.patch("sys.stdout"):
            self.assertEqual(e.main(["grupo", "avatar-windows-contatos", "avatares-contatos-e-beta-windows",
                                     "--especialista", "Architect Specialist", "--modelo", "opus"]), 0)
            self.assertEqual(e.main(["retomada", "avatar-windows-contatos", "--especialista",
                                     "Architect Specialist", "--modelo", "opus", "--sessao", "59f74e93"]), 0)
        est = e.ler("avatar-windows-contatos")
        self.assertEqual(est["grupo"]["slug"], "avatares-contatos-e-beta-windows")
        self.assertEqual(est["retomada"]["sessao"], "59f74e93")
        self.assertEqual(est["subagente"]["tipo"], "Architect Specialist")
        self.assertEqual(est["passo_concluido"], "planejado")  # não mexe no pipeline
        log = (Path(self._exec.name) / "log.jsonl").read_text(encoding="utf-8")
        self.assertIn('"retomada_enviada"', log)


if __name__ == "__main__":
    unittest.main()
