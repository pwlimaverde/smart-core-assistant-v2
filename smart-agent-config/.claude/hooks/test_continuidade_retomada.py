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

    def test_fork_nao_usa_sendmessage_e_entrega_pela_fila(self):
        texto = c.instrucao(self.s, self.cfg, origem="df41a785-85bc", nome="Smart vps")
        self.assertTrue(texto.startswith(c.MARCA))
        # Casos de 16/12 e 17/12: o SendMessage entre sessões não entrega; a última
        # resposta do fork é guardada e injetada na original pelo gancho.
        self.assertIn("NÃO use SendMessage para a sessão original", texto)
        self.assertIn("SUA ÚLTIMA RESPOSTA", texto)
        self.assertIn("Resultado da retomada automática", texto)
        self.assertNotIn("ListAgents", texto)
        self.assertIn('df41a785-85bc ("Smart vps")', texto)
        self.assertIn('(nome "Smart vps")', texto)
        self.assertIn("não são retomáveis daqui", texto)
        self.assertIn(str(Path("/tmp/proj/df41a785") / "subagents"), texto)
        self.assertIn('"ok. falta alguma coisa?"', texto)

    def test_fork_sem_nome_nem_transcript(self):
        s = {k: v for k, v in self.s.items() if k != "transcript"}
        texto = c.instrucao(s, self.cfg, origem="abc")
        self.assertIn("sessão original abc sozinho", texto)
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
    """Casos de 16/12 e 17/12: o fork mandou o relatório à sessão original com
    SendMessage. Em 16/12 o envio pelo ID foi recusado; em 17/12, pelo nome
    (`smart-agent-config-ae`), voltou `success: true`, mas a mensagem ficou na caixa
    de entrada e nunca apareceu no transcript da original. A entrega agora é pela
    fila do gancho: independe do que o SendMessage fizer."""

    RELOGIO = datetime(2026, 12, 17, 14, 45, tzinfo=timezone.utc)
    RELATORIO = (
        "Resultado da retomada automática\n"
        "- merge 6aa1a121 na dev, CI e deploy verdes\n"
        "- beta v0.2.5-beta.40"
    )

    def preparar(self, transcript: str | None = None, **extra) -> None:
        sessao = {
            "sid": "df41",
            "situacao": "limite",
            "tentativas": 0,
            "historico": [],
            "cwd": CWD,
            "cwd_projeto": CWD,
            "transcript": transcript,
            "pedido": "implemente os contatos e clientes de ponta a ponta",
            "limite": {"erro": "rate_limit", "detectado_em": "2026-12-17T12:16:24+00:00"},
            "proxima_verificacao": "2026-12-17T14:43:00+00:00",
        }
        sessao.update(extra)
        estado = {"versao": 1, "avisos": [], "sessoes": {"df41": sessao}}
        c.ARQ_ESTADO.write_text(json.dumps(estado), encoding="utf-8")

    def tratar(self, retorno: dict | None = None, *, viva: bool = True, **extra) -> dict:
        self.preparar("/tmp/inexistente.jsonl", **extra)
        registro = {"sessionId": "df41", "entrypoint": "sdk-cli", "name": "smart-agent-config-ae"}
        retorno = retorno or {
            "ok": True,
            "codigo": 0,
            "subtype": "success",
            "sessao": "154c",
            "texto": self.RELATORIO,
        }
        with mock.patch.object(c, "sessao_viva", return_value=registro if viva else None), mock.patch.object(
            c, "executar_retomada", return_value=retorno
        ), mock.patch.object(c, "escrever"), mock.patch.object(c, "notificar"), mock.patch.object(
            c, "agora", return_value=self.RELOGIO
        ), mock.patch.object(c, "transcript_avancou", return_value=False):
            c._tratar("df41", c.carregar_config(), seco=False)
        return json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))

    def contexto(self, sid: str = "df41", evento: str = "UserPromptSubmit", viva: dict | None = None) -> str:
        entrada = {"hook_event_name": evento, "session_id": sid, "cwd": CWD, "prompt": "e aí, como ficou?"}
        with mock.patch.object(c, "sessao_viva", return_value=viva):
            return c.ao_evento(entrada)

    def test_grava_o_nome_da_sessao_viva(self):
        estado = self.tratar()
        self.assertEqual(estado["sessoes"]["df41"]["nome"], "smart-agent-config-ae")

    def test_fork_guarda_o_relatorio_completo_para_a_original(self):
        estado = self.tratar()
        [rel] = estado["relatorios"]
        self.assertEqual(rel["destino"], "df41")
        self.assertEqual(rel["fork"], "154c")
        self.assertEqual(rel["nome"], "smart-agent-config-ae")
        self.assertEqual(rel["texto"], self.RELATORIO)  # quebras de linha preservadas
        self.assertIsNone(rel["entregue_em"])
        aviso = estado["avisos"][-1]["texto"]
        self.assertIn("relatório completo foi guardado", aviso)
        self.assertNotIn("NÃO chegou", aviso)
        self.assertIn("relatorio_enfileirado", c.ARQ_LOG.read_text(encoding="utf-8"))

    def test_envio_por_sendmessage_com_falha_ou_preso_na_caixa_nao_muda_a_entrega(self):
        # Falha (16/12, "No agent named ... is reachable") ou sucesso que não aparece
        # (17/12, "in that session's inbox, not yet read"): para o verificador os dois
        # casos são iguais, o transcript da original não anda. Em ambos o relatório
        # chega na próxima mensagem do dono.
        for resposta_do_fork in ("No agent named df41 is reachable", '{"success":true}'):
            with self.subTest(resposta_do_fork=resposta_do_fork):
                self.tratar()
                contexto = self.contexto()
                self.assertIn("[continuidade] Resultado da retomada automática", contexto)
                self.assertIn("- beta v0.2.5-beta.40", contexto)
                # O relatório vem antes dos avisos: acima de 10.000 caracteres o
                # Claude Code só mostra a prévia do começo.
                self.assertLess(contexto.index("relatório de"), contexto.index("Eventos de limite"))

    def test_entrega_uma_vez_so(self):
        self.tratar()
        self.assertIn("beta v0.2.5-beta.40", self.contexto())
        self.assertNotIn("beta v0.2.5-beta.40", self.contexto())
        estado = json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))
        self.assertEqual(estado["relatorios"][0]["entregue_a"], "df41")
        self.assertIn("relatorio_entregue", c.ARQ_LOG.read_text(encoding="utf-8"))

    def test_sessao_start_da_original_tambem_entrega(self):
        self.tratar()
        self.assertIn("beta v0.2.5-beta.40", self.contexto(evento="SessionStart"))

    def test_o_proprio_fork_e_outra_sessao_viva_nao_recebem(self):
        self.tratar()
        # O aviso curto vai para qualquer sessão do projeto; o relatório, só para a original.
        with mock.patch.dict("os.environ", {c.ENV_ORIGEM: "df41"}):
            self.assertNotIn("--- relatório de", self.contexto(sid="154c"))
        viva = {"sessionId": "df41", "pid": 1}
        self.assertNotIn("--- relatório de", self.contexto(sid="outra", viva=viva))
        # A original segue com o relatório pendente.
        self.assertIn("--- relatório de", self.contexto())

    def test_original_fechada_entrega_a_proxima_sessao_do_projeto(self):
        self.tratar()
        self.assertIn("beta v0.2.5-beta.40", self.contexto(sid="nova", viva=None))

    def test_retomada_que_esbarra_no_limite_nao_guarda_relatorio(self):
        retorno = {"ok": False, "codigo": 1, "subtype": None, "sessao": None, "texto": "rate limit", "limite": True}
        estado = self.tratar(retorno)
        self.assertEqual(estado.get("relatorios", []), [])

    def test_nova_tentativa_no_lugar_guarda_para_a_original_do_fork(self):
        estado = self.tratar(viva=False, origem="orig", origem_nome="smart-agent-config-ae")
        [rel] = estado["relatorios"]
        self.assertEqual(rel["destino"], "orig")
        self.assertEqual(rel["fork"], "154c")

    def test_retomada_no_lugar_sem_origem_nao_guarda(self):
        # O relatório fica no próprio transcript, que é a sessão do dono.
        estado = self.tratar(viva=False)
        self.assertEqual(estado.get("relatorios", []), [])

    def test_relatorio_e_mascarado_e_limitado(self):
        segredo = "A" * 40
        texto = "Resultado\nchave " + segredo + "\n" + "x" * (c.LIMITE_RELATORIO * 2)
        corpo = c.texto_relatorio(texto)
        self.assertNotIn(segredo, corpo)
        self.assertLessEqual(len(corpo), c.LIMITE_RELATORIO)
        self.assertTrue(corpo.startswith("Resultado\n"))

    def test_varios_relatorios_respeitam_o_orcamento(self):
        self.preparar()
        grande = "linha do relatório " * ((c.LIMITE_RELATORIO - 20) // 18)
        with c.estado_travado() as estado:
            c.enfileirar_relatorio(estado, "df41", CWD, "f1", "primeiro " + grande)
            c.enfileirar_relatorio(estado, "df41", CWD, "f2", "segundo " + grande)
        primeiro = self.contexto()
        self.assertIn("primeiro", primeiro)
        self.assertNotIn("segundo", primeiro)
        self.assertLess(len(primeiro), 10_000)
        self.assertIn("segundo", self.contexto())

    def test_reenvio_manual(self):
        self.preparar(nome="smart-agent-config-ae")
        arquivo = Path(self._dir.name) / "rel.md"
        arquivo.write_text(self.RELATORIO, encoding="utf-8")
        with mock.patch.object(c, "escrever"):
            self.assertEqual(c.entregar_relatorio_manual("df41", arquivo, "154c"), 0)
            self.assertEqual(c.entregar_relatorio_manual("df41", Path(self._dir.name) / "nao-existe"), 1)
        self.assertIn("beta v0.2.5-beta.40", self.contexto())

    def test_poda_mantem_pendente_e_remove_entregue_antigo(self):
        estado = {"sessoes": {}, "avisos": [], "relatorios": [
            {"id": "velho", "em": "2026-11-01T00:00:00+00:00", "entregue_em": "2026-11-01T00:00:00+00:00"},
            {"id": "pendente", "em": "2026-12-10T00:00:00+00:00", "entregue_em": None},
        ]}
        with mock.patch.object(c, "agora", return_value=self.RELOGIO):
            c.podar(estado)
        self.assertEqual([r["id"] for r in estado["relatorios"]], ["pendente"])

    def test_gancho_de_verdade_devolve_o_relatorio_no_json(self):
        # Processo real do gancho (stdin/stdout), com estado em pasta temporária.
        import os
        import subprocess

        self.preparar()
        with c.estado_travado() as estado:
            c.enfileirar_relatorio(estado, "df41", CWD, "154c", self.RELATORIO)
        entrada = {"hook_event_name": "UserPromptSubmit", "session_id": "df41", "cwd": CWD, "prompt": "e aí?"}
        ambiente = dict(os.environ, ROTEADOR_CONTINUIDADE_DIR=str(c.DIR_ESTADO))
        ambiente.pop(c.ENV_ORIGEM, None)
        proc = subprocess.run(
            [sys.executable, str(Path(c.__file__))],
            input=json.dumps(entrada).encode("utf-8"),
            capture_output=True,
            env=ambiente,
            timeout=30,
            check=True,
        )
        saida = json.loads(proc.stdout.decode("utf-8"))["hookSpecificOutput"]
        self.assertEqual(saida["hookEventName"], "UserPromptSubmit")
        self.assertIn("- beta v0.2.5-beta.40", saida["additionalContext"])

    def test_fork_herda_o_nome_e_a_nova_tentativa_usa(self):
        self.preparar(None, nome="smart-agent-config-ae")
        with mock.patch.dict("os.environ", {c.ENV_ORIGEM: "df41"}):
            c.ao_evento({"hook_event_name": "SessionStart", "session_id": "d198", "cwd": CWD, "source": "resume"})
        filha = json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))["sessoes"]["d198"]
        self.assertEqual(filha["origem_nome"], "smart-agent-config-ae")
        texto = c.instrucao(dict(filha, limite={"erro": "rate_limit"}), dict(c.PADRAO))
        self.assertIn('sessão original df41 ("smart-agent-config-ae")', texto)
        self.assertIn("NÃO use SendMessage para a sessão original", texto)

if __name__ == "__main__":
    unittest.main()
