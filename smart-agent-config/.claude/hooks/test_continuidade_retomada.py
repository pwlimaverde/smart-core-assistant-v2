"""Retomada automática: pedido preservado e instrução do fork (caso de 07/12).

Em 07/12 a sessão df41a785 (Remote Control, viva) parou por limite; a retomada
rodou em fork (3045479b), mas (1) o "último pedido" era um `<task-notification>`
de falha, não a pergunta do dono, e (2) o resultado ficou só no fork, que o dono
não vê. Estado em diretório temporário; nada em `~/.claude` é tocado. Sem rede.
"""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from datetime import datetime, timezone
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import continuidade as c  # noqa: E402
import execucao as e  # noqa: E402
import roteador as r  # noqa: E402

CWD = str(c.RAIZ_REPOSITORIO / "smart-agent-config")


class _ComEstadoTemporario(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        base = Path(self._dir.name)
        (base / "execucao").mkdir()
        self._patches = [
            # Execuções reais do checkout não entram na instrução nem na confirmação.
            mock.patch.object(e, "DIR_EXECUCAO", base / "execucao"),
            mock.patch.object(c, "DIR_ESTADO", base),
            mock.patch.object(c, "ARQ_ESTADO", base / "estado.json"),
            mock.patch.object(c, "ARQ_LOG", base / "log.jsonl"),
            mock.patch.object(c, "ARQ_STATUS", base / "status.txt"),
            mock.patch.object(c, "ARQ_CONFIG_LOCAL", base / "config.json"),
            mock.patch.object(c, "TRAVA_ESTADO", base / "estado.lock"),
            mock.patch.object(c, "TRAVA_VERIFICACAO", base / "verificar.lock"),
            mock.patch.dict("os.environ", {}, clear=False),
        ]
        for p in self._patches:
            p.start()
        import os

        os.environ.pop(c.ENV_ORIGEM, None)

    def tearDown(self):
        for p in reversed(self._patches):
            p.stop()
        self._dir.cleanup()

    def prompt(self, texto: str, sid: str = "s1") -> None:
        c.ao_evento({"hook_event_name": "UserPromptSubmit", "session_id": sid, "cwd": CWD, "prompt": texto})

    def pedido(self, sid: str = "s1") -> str | None:
        return json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))["sessoes"][sid].get("pedido")


class PedidoNaoViraRetornoInterno(_ComEstadoTemporario):
    def test_notificacao_de_tarefa_nao_substitui_pedido_do_dono(self):
        self.prompt("ok. falta alguma coisa?")
        self.prompt(
            "<task-notification>\n<task-id>a4f00784be958d3aa</task-id>\n<status>failed</status>\n"
            "<summary>Agent failed: You've hit your 5-hour limit</summary>"
        )
        self.assertEqual(self.pedido(), "ok. falta alguma coisa?")

    def test_retorno_de_subagente_e_mensagem_de_outra_sessao_tambem_nao(self):
        self.prompt("Faça a implementação de ponta a ponta")
        self.prompt('<agent-message from="a4f00784be958d3aa">\n[Subagent hand-back] relatório longo')
        self.prompt('<cross-session-message from="outra">\nresultado da retomada automática')
        self.assertEqual(self.pedido(), "Faça a implementação de ponta a ponta")

    def test_pedido_curto_continua_nao_substituindo(self):
        self.prompt("Faça a implementação de ponta a ponta")
        self.prompt("ok")
        self.assertEqual(self.pedido(), "Faça a implementação de ponta a ponta")

    def test_prefixos_iguais_no_roteador(self):
        # A mesma lista decide o atalho `retorno_interno` do roteador.
        self.assertIs(c.PREFIXOS_RETORNO_INTERNO, r.PREFIXOS_RETORNO_INTERNO)
        self.assertIn("<cross-session-message", r.PREFIXOS_RETORNO_INTERNO)


class InstrucaoDaRetomada(unittest.TestCase):
    cfg = dict(c.PADRAO)
    s = {
        "pedido": "ok. falta alguma coisa?",
        "tentativas": 1,
        "limite": {"erro": "rate_limit", "detectado_em": "2026-12-07T00:14:46+00:00"},
        "transcript": "/tmp/proj/df41a785.jsonl",
    }

    def test_no_lugar_mantem_retomada_de_subagente(self):
        texto = c.instrucao(self.s, self.cfg)
        self.assertTrue(texto.startswith(c.MARCA))
        self.assertIn("retomados com SendMessage", texto)
        self.assertNotIn("fork", texto)

    def test_fork_manda_relatorio_para_a_sessao_original(self):
        texto = c.instrucao(self.s, self.cfg, origem="df41a785-85bc", nome="Smart vps")
        self.assertTrue(texto.startswith(c.MARCA))
        # A sessão par é alcançada pelo nome (ListAgents), não pelo ID (caso de 16/12).
        self.assertIn('SendMessage (to: "Smart vps")', texto)
        self.assertNotIn('to: "df41a785-85bc"', texto)
        self.assertIn("(df41a785-85bc)", texto)
        self.assertIn("ListAgents", texto)
        self.assertIn("não os subagentes", texto)
        self.assertIn('(nome "Smart vps")', texto)
        self.assertIn("não são retomáveis daqui", texto)
        self.assertIn(str(Path("/tmp/proj/df41a785") / "subagents"), texto)
        self.assertIn('"ok. falta alguma coisa?"', texto)

    def test_fork_sem_nome_nem_transcript(self):
        s = {k: v for k, v in self.s.items() if k != "transcript"}
        texto = c.instrucao(s, self.cfg, origem="abc")
        self.assertIn('SendMessage (to: "abc")', texto)
        self.assertNotIn("nome", texto.split("fork")[1].split(",")[0])
        self.assertNotIn("subagents", texto)


class TratarPassaForkENome(_ComEstadoTemporario):
    def test_sessao_sdk_viva_vai_em_fork_com_nome(self):
        estado = {
            "versao": 1,
            "avisos": [],
            "sessoes": {
                "df41": {
                    "sid": "df41",
                    "situacao": "limite",
                    "tentativas": 0,
                    "historico": [],
                    "cwd": CWD,
                    "cwd_projeto": CWD,
                    "transcript": None,
                    "pedido": "ok. falta alguma coisa?",
                    "limite": {"erro": "rate_limit", "detectado_em": "2026-12-07T00:14:46+00:00"},
                    "proxima_verificacao": "2026-12-07T03:23:00+00:00",
                }
            },
        }
        c.ARQ_ESTADO.write_text(json.dumps(estado), encoding="utf-8")
        viva = {"sessionId": "df41", "entrypoint": "sdk-cli", "name": "Smart vps"}
        retorno = {"ok": True, "codigo": 0, "subtype": "success", "sessao": None, "texto": "feito"}
        # Relógio congelado na hora da retomada de 07/12: com o relógio real o teto
        # de 30 h passava em 08/12 06:14 UTC e o teste virava "abandonar".
        relogio = datetime(2026, 12, 7, 3, 30, tzinfo=timezone.utc)
        with mock.patch.object(c, "sessao_viva", return_value=viva), mock.patch.object(
            c, "executar_retomada", return_value=retorno
        ) as executar, mock.patch.object(c, "escrever"), mock.patch.object(c, "notificar"), mock.patch.object(
            c, "agora", return_value=relogio
        ):
            c._tratar("df41", c.carregar_config(), seco=False)
        args, _ = executar.call_args
        self.assertEqual(args[0], "df41")
        self.assertTrue(args[3])  # fork
        self.assertEqual(args[4], "Smart vps")


class RelatorioChegaASessaoOriginal(_ComEstadoTemporario):
    """Caso de 16/12: o fork d198e0fe mandou o relatório com `to: "<id>"` e o
    SendMessage recusou três vezes ("No agent named ... is reachable"); a sessão
    df41a785 só era alcançável pelo nome `smart-agent-config-ae`."""

    RELOGIO = datetime(2026, 12, 16, 21, 55, tzinfo=timezone.utc)

    def preparar(self, transcript: str | None) -> None:
        estado = {
            "versao": 1,
            "avisos": [],
            "sessoes": {
                "df41": {
                    "sid": "df41",
                    "situacao": "limite",
                    "tentativas": 0,
                    "historico": [],
                    "cwd": CWD,
                    "cwd_projeto": CWD,
                    "transcript": transcript,
                    "pedido": "implemente os contatos e clientes de ponta a ponta",
                    "limite": {"erro": "rate_limit", "detectado_em": "2026-12-16T18:44:06+00:00"},
                    "proxima_verificacao": "2026-12-16T21:53:00+00:00",
                }
            },
        }
        c.ARQ_ESTADO.write_text(json.dumps(estado), encoding="utf-8")

    def tratar(self, transcript: str | None = None) -> dict:
        self.preparar(transcript)
        viva = {"sessionId": "df41", "entrypoint": "sdk-cli", "name": "smart-agent-config-ae"}
        retorno = {"ok": True, "codigo": 0, "subtype": "success", "sessao": None, "texto": "feito"}
        with mock.patch.object(c, "sessao_viva", return_value=viva), mock.patch.object(
            c, "executar_retomada", return_value=retorno
        ), mock.patch.object(c, "escrever"), mock.patch.object(c, "notificar"), mock.patch.object(
            c, "agora", return_value=self.RELOGIO
        ), mock.patch.object(c, "transcript_avancou", wraps=c.transcript_avancou) as avancou:
            # A primeira consulta (retomada_por_outro) vê o transcript parado no limite.
            avancou.side_effect = [False, *(self._chegou,)]
            c._tratar("df41", c.carregar_config(), seco=False)
        return json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))

    def test_grava_o_nome_da_sessao_viva(self):
        self._chegou = True
        estado = self.tratar("/tmp/inexistente.jsonl")
        self.assertEqual(estado["sessoes"]["df41"]["nome"], "smart-agent-config-ae")

    def test_aviso_diz_que_o_relatorio_nao_chegou(self):
        self._chegou = False
        estado = self.tratar("/tmp/inexistente.jsonl")
        texto = estado["avisos"][-1]["texto"]
        self.assertIn("NÃO chegou à sessão original", texto)
        log = c.ARQ_LOG.read_text(encoding="utf-8")
        self.assertIn("relatorio_nao_entregue", log)

    def test_relatorio_entregue_nao_gera_alerta(self):
        self._chegou = True
        estado = self.tratar("/tmp/inexistente.jsonl")
        self.assertNotIn("NÃO chegou", estado["avisos"][-1]["texto"])

    def test_transcript_real_com_mensagem_da_retomada_conta_como_entrega(self):
        caminho = Path(self._dir.name) / "df41.jsonl"
        linhas = [
            {"type": "assistant", "timestamp": "2026-12-16T18:44:08Z", "isApiErrorMessage": True},
            {"type": "user", "timestamp": "2026-12-16T22:44:30Z", "message": {"content": "resultado"}},
        ]
        caminho.write_text("\n".join(json.dumps(x) for x in linhas), encoding="utf-8")
        self.assertTrue(c.transcript_avancou(str(caminho), self.RELOGIO))
        caminho.write_text(json.dumps(linhas[0]), encoding="utf-8")
        self.assertFalse(c.transcript_avancou(str(caminho), self.RELOGIO))

    def test_fork_herda_o_nome_e_a_nova_tentativa_usa(self):
        self.preparar(None)
        estado = json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))
        estado["sessoes"]["df41"]["nome"] = "smart-agent-config-ae"
        c.ARQ_ESTADO.write_text(json.dumps(estado), encoding="utf-8")
        with mock.patch.dict("os.environ", {c.ENV_ORIGEM: "df41"}):
            c.ao_evento({"hook_event_name": "SessionStart", "session_id": "d198", "cwd": CWD, "source": "resume"})
        filha = json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))["sessoes"]["d198"]
        self.assertEqual(filha["origem_nome"], "smart-agent-config-ae")
        texto = c.instrucao(dict(filha, limite={"erro": "rate_limit"}), dict(c.PADRAO))
        self.assertIn('SendMessage (to: "smart-agent-config-ae")', texto)
        self.assertIn("(df41)", texto)


if __name__ == "__main__":
    unittest.main()
