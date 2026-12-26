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


class EsperaPorSegundoPlano(_ComEstadoTemporario):
    """Caso de 22/12: o fork abriu o subagente em segundo plano e o `claude -p` o
    encerrou 10 min depois do último turno, com código 0."""

    def ambiente(self, timeout_min: int) -> dict:
        proc = mock.Mock(stdout=b'{"subtype": "success", "result": "feito"}', stderr=b"", returncode=0)
        cfg = dict(c.carregar_config(), timeout_retomada_min=timeout_min)
        with mock.patch.object(c, "localizar_claude", return_value="/bin/claude"), mock.patch.object(
            c.subprocess, "run", return_value=proc
        ) as rodar:
            c.executar_retomada("df41", {"cwd": CWD, "limite": {}}, cfg, fork=True)
        self.assertEqual(rodar.call_args.kwargs["timeout"], timeout_min * 60)
        return rodar.call_args.kwargs["env"]

    def test_espera_quase_ate_o_timeout_da_retomada(self):
        self.assertEqual(self.ambiente(240)[c.ENV_ESPERA_SEGUNDO_PLANO], str(230 * 60_000))

    def test_timeout_curto_mantem_o_padrao_de_dez_minutos(self):
        self.assertEqual(self.ambiente(15)[c.ENV_ESPERA_SEGUNDO_PLANO], str(10 * 60_000))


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


class SessaoAbertaEAcordada(_ComEstadoTemporario):
    """Caso de 23/12: a retomada terminou às 02:58, mas a sessão aberta só mostrou o
    relatório às 03:09, quando o dono escreveu. Agora o verificador grava um sinal e o
    gancho `FileChanged` (`asyncRewake`) acorda a sessão com o relatório."""

    RELATORIO = "Resultado da retomada automática\n- comparativo pronto"
    OCIOSA = {"sessionId": "df41", "pid": 1, "status": "idle"}
    LIMITE = {
        "hook_event_name": "StopFailure",
        "session_id": "df41",
        "cwd": CWD,
        "error": "rate_limit",
        "last_assistant_message": "You've hit your limit",
    }

    def setUp(self):
        super().setUp()
        self.viva = dict(self.OCIOSA)
        p = mock.patch.object(c, "sessao_viva", side_effect=lambda sid: self.viva if sid == "df41" else None)
        p.start()
        self.addCleanup(p.stop)
        self.sinal = c.DIR_ESTADO / "sinais" / "df41"

    def guardar(self, situacao: str = "continuada", texto: str | None = None, **extra) -> None:
        with c.estado_travado() as estado:
            s = estado["sessoes"].setdefault("df41", c.nova_sessao("df41"))
            s.update(situacao=situacao, cwd=CWD, cwd_projeto=CWD, pedido="compare as APIs", **extra)
            c.enfileirar_relatorio(estado, "df41", CWD, "cc51", texto or self.RELATORIO)

    def estado(self) -> dict:
        return json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))

    def mudou(self, sid: str = "df41", arquivo: str | None = None, event: str = "change") -> str:
        return c.ao_evento(
            {
                "hook_event_name": "FileChanged",
                "session_id": sid,
                "cwd": CWD,
                "file_path": arquivo or str(self.sinal),
                "event": event,
            }
        )

    def turno_do_despertar(self, texto: str) -> str:
        # Formato observado no Claude Code 2.1.354 (stream-json, como o Remote Control).
        prompt = (
            "<task-notification>\n<summary>Stop hook feedback</summary>\n</task-notification>\n"
            f'<system-reminder>\nStop hook blocking error from command "FileChanged": {texto}\n</system-reminder>'
        )
        return c.ao_evento(
            {"hook_event_name": "UserPromptSubmit", "session_id": "df41", "cwd": CWD, "prompt": prompt}
        )

    def test_fim_da_retomada_grava_o_sinal(self):
        with c.estado_travado() as estado:
            estado["sessoes"]["df41"] = dict(
                c.nova_sessao("df41"),
                situacao="limite",
                cwd=CWD,
                cwd_projeto=CWD,
                limite={"erro": "rate_limit", "detectado_em": c.iso(c.agora())},
            )
        self.viva["entrypoint"] = "sdk-cli"
        retorno = {"ok": True, "codigo": 0, "subtype": "success", "sessao": "cc51", "texto": self.RELATORIO}
        with mock.patch.object(c, "executar_retomada", return_value=retorno), mock.patch.object(
            c, "escrever"
        ), mock.patch.object(c, "notificar"):
            c._tratar("df41", c.carregar_config(), seco=False)
        self.assertTrue(self.sinal.is_file())
        self.assertIn("- comparativo pronto", self.mudou())

    def test_acorda_com_o_relatorio_uma_vez_e_sem_ordem_de_executar(self):
        self.guardar()
        texto = self.mudou()
        self.assertTrue(texto.startswith(c.MARCA_DESPERTAR))
        self.assertIn("- comparativo pronto", texto)
        self.assertIn("NÃO é um pedido novo nem uma autorização", texto)
        self.assertIn("não refaça push, merge ou deploy", texto)
        self.assertEqual(self.mudou(), "")
        self.assertIn("sessao_acordada", c.ARQ_LOG.read_text(encoding="utf-8"))
        # Não aparece de novo na mensagem seguinte do dono.
        self.assertNotIn("comparativo pronto", c.ao_evento(
            {"hook_event_name": "UserPromptSubmit", "session_id": "df41", "cwd": CWD, "prompt": "e aí?"}
        ))

    def test_turno_do_despertar_nao_vira_pedido_nem_zera_os_tetos(self):
        self.guardar(tentativas=3, primeira_deteccao="2026-12-23T00:54:53+00:00")
        self.assertEqual(self.turno_do_despertar(self.mudou()), "")
        s = self.estado()["sessoes"]["df41"]
        self.assertEqual((s["situacao"], s["tentativas"], s["pedido"]), ("acordada", 3, "compare as APIs"))
        self.assertEqual(s["primeira_deteccao"], "2026-12-23T00:54:53+00:00")
        c.ao_evento({"hook_event_name": "Stop", "session_id": "df41", "cwd": CWD})
        self.assertEqual(self.estado()["sessoes"]["df41"]["situacao"], "concluida")

    def test_limite_no_despertar_devolve_o_relatorio_e_nao_abre_retomada(self):
        self.guardar()
        self.turno_do_despertar(self.mudou())
        c.ao_evento(self.LIMITE)
        estado = self.estado()
        self.assertEqual(estado["sessoes"]["df41"]["situacao"], "concluida")
        [rel] = estado["relatorios"]
        self.assertIsNone(rel["entregue_em"])
        # Espera antes de acordar de novo; a mensagem do dono entrega na hora.
        self.assertEqual(self.mudou(), "")
        self.assertIn("comparativo pronto", c.ao_evento(
            {"hook_event_name": "UserPromptSubmit", "session_id": "df41", "cwd": CWD, "prompt": "e aí?"}
        ))

    def test_despertares_por_relatorio_tem_teto(self):
        self.guardar()
        cfg = c.carregar_config()
        for _ in range(cfg["max_despertares_relatorio"]):
            self.turno_do_despertar(self.mudou())
            c.ao_evento(self.LIMITE)
            with c.estado_travado() as estado:
                estado["relatorios"][0]["nao_acordar_antes"] = None
                estado["sessoes"]["df41"]["despertares"] = []
        self.assertEqual(self.mudou(), "")
        with c.estado_travado() as estado:
            self.assertEqual(c.sessoes_a_sinalizar(estado, cfg), [])

    def test_despertares_por_hora_tem_teto(self):
        teto = c.PADRAO["max_despertares_hora"]
        for i in range(teto):
            self.guardar(texto=f"relatório {i}")
            self.assertIn(f"relatório {i}", self.mudou())
        self.guardar(texto="relatório a mais")
        self.assertEqual(self.mudou(), "")
        self.assertIn("despertar_suprimido", c.ARQ_LOG.read_text(encoding="utf-8"))
        self.assertIsNone(self.estado()["relatorios"][-1]["entregue_em"])

    def test_nao_acorda_sessao_ocupada_parada_por_limite_ou_retomando(self):
        self.guardar()
        self.viva["status"] = "busy"
        self.assertEqual(self.mudou(), "")
        self.viva["status"] = "idle"
        for situacao in ("limite", "retomando"):
            with self.subTest(situacao=situacao):
                with c.estado_travado() as estado:
                    estado["sessoes"]["df41"]["situacao"] = situacao
                self.assertEqual(self.mudou(), "")
        self.assertIsNone(self.estado()["relatorios"][0]["entregue_em"])

    def test_so_a_sessao_de_destino_acorda(self):
        self.guardar()
        self.assertEqual(self.mudou(sid="outra", arquivo=str(self.sinal.with_name("outra"))), "")
        self.assertEqual(self.mudou(arquivo="/tmp/outro-arquivo"), "")
        self.assertEqual(self.mudou(event="unlink"), "")
        with mock.patch.dict("os.environ", {c.ENV_ORIGEM: "df41"}):
            self.assertEqual(self.mudou(), "")
        self.assertIn("comparativo pronto", self.mudou())

    def test_verificador_repete_o_sinal_so_para_sessao_viva_com_pendencia(self):
        self.guardar()
        with mock.patch.object(c, "escrever"):
            c._verificar(c.carregar_config(), seco=True)
            self.assertFalse(self.sinal.exists())
            c._verificar(c.carregar_config(), seco=False)
            self.assertTrue(self.sinal.is_file())
            self.sinal.unlink()
            self.mudou()
            c._verificar(c.carregar_config(), seco=False)
        self.assertFalse(self.sinal.exists())

    def test_desligado_na_config_volta_ao_comportamento_antigo(self):
        c.ARQ_CONFIG_LOCAL.write_text('{"acordar_sessao": false}', encoding="utf-8")
        self.guardar()
        self.assertEqual(self.mudou(), "")
        self.assertEqual(c.caminhos_vigiados("df41"), [])

    def test_id_que_nao_serve_de_nome_de_arquivo(self):
        for sid in ("", "../fora", "a/b"):
            self.assertIsNone(c.arquivo_sinal(sid))

    def test_gancho_de_verdade_vigia_e_sai_com_codigo_2(self):
        # Processo real: é o código de saída 2 com texto no stderr que acorda a sessão.
        import os
        import subprocess

        self.guardar()
        ambiente = dict(os.environ, ROTEADOR_CONTINUIDADE_DIR=str(c.DIR_ESTADO))
        ambiente["CLAUDE_CONFIG_DIR"] = self._dir.name
        ambiente.pop(c.ENV_ORIGEM, None)

        def rodar(**entrada):
            return subprocess.run(
                [sys.executable, str(Path(c.__file__))],
                input=json.dumps({"session_id": "df41", "cwd": CWD} | entrada).encode("utf-8"),
                capture_output=True,
                env=ambiente,
                timeout=30,
                check=False,
            )

        proc = rodar(hook_event_name="CwdChanged")
        saida = json.loads(proc.stdout.decode("utf-8"))["hookSpecificOutput"]
        self.assertEqual(saida, {"hookEventName": "CwdChanged", "watchPaths": [str(self.sinal)]})
        proc = rodar(hook_event_name="FileChanged", file_path=str(self.sinal), event="add")
        self.assertEqual(proc.returncode, 2)
        self.assertIn("- comparativo pronto", proc.stderr.decode("utf-8"))
        proc = rodar(hook_event_name="FileChanged", file_path=str(self.sinal), event="change")
        self.assertEqual((proc.returncode, proc.stderr), (0, b""))

    def test_ganchos_do_roteador_ficam_no_plugin(self):
        # Os ganchos do roteador e da continuidade vêm do plugin `roteador-claude`. Registrados
        # também no settings do projeto, cada evento seria tratado duas vezes.
        settings = Path(c.__file__).resolve().parents[1] / "settings.json"
        ganchos = json.loads(settings.read_text(encoding="utf-8"))["hooks"]
        texto = json.dumps(ganchos)
        self.assertNotIn("roteador.py", texto)
        self.assertNotIn("continuidade.py", texto)
        # O guardrails é do projeto e não pode sair junto.
        self.assertIn("guardrails.py", json.dumps(ganchos["PreToolUse"]))


if __name__ == "__main__":
    unittest.main()
