"""Testes da política do roteador (`roteador.py`) sem Jev, sem rede e sem estado real.

Cobre a retomada `[continuidade]` (plano 41 §12.4): não chama o Jev, herda a
última decisão da sessão sem limite de janela e manda rodar `execucao.py
verificar` antes de agir. O log e o status vão para um diretório temporário.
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
import roteador as r  # noqa: E402

CONFIG = json.loads(r.ARQ_CONFIG.read_text(encoding="utf-8"))


class ComEstadoTemporario(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        base = Path(self._tmp.name)
        self._patches = [
            mock.patch.object(r, "DIR_ESTADO", base),
            mock.patch.object(r, "ARQ_LOG", base / "decisoes.jsonl"),
            mock.patch.object(r, "ARQ_MODO", base / "modo"),
            mock.patch.object(r, "ARQ_STATUS", base / "status.txt"),
            mock.patch.object(r, "ARQ_CATALOGO", base / "catalogo.json"),
            mock.patch.object(r, "ARQ_WORKFLOW", base / "status.yaml"),
            mock.patch.dict(os.environ, {"TYPESAFE_API_KEY": "teste"}),
        ]
        for p in self._patches:
            p.start()
        os.environ.pop("ROTEADOR_CONTINUIDADE_ORIGEM", None)

    def tearDown(self):
        for p in reversed(self._patches):
            p.stop()
        self._tmp.cleanup()

    def modo(self, valor: str):
        r.ARQ_MODO.write_text(valor + "\n", encoding="utf-8")

    def gravar_decisao(self, session_id: str, horas_atras: float, **campos):
        quando = datetime.now(timezone.utc) - timedelta(hours=horas_atras)
        d = {"horario": quando.isoformat(timespec="seconds"), "session_id": session_id, "modo": "on"}
        d.update(campos)
        with r.ARQ_LOG.open("a", encoding="utf-8") as arq:
            arq.write(json.dumps(d, ensure_ascii=False) + "\n")


class Continuidade(ComEstadoTemporario):
    ANTERIOR = {
        "nivel_final": "dificil",
        "especialista": "Backend Specialist",
        "skill": "bug-investigation",
        "entregavel_texto": False,
    }

    def processar(self, prompt: str, session_id: str = "s1"):
        with mock.patch.object(r, "consultar_jev", side_effect=AssertionError("não pode chamar o Jev")):
            return r.processar({"prompt": prompt, "session_id": session_id}, CONFIG)

    def test_nao_chama_jev_e_herda_depois_da_janela(self):
        self.modo("on")
        # 5 h atrás: bem além da janela de 120 min da continuação comum.
        self.gravar_decisao("s1", 5, **self.ANTERIOR)
        registro, contexto = self.processar("[continuidade] Retomada automática: ...")
        self.assertEqual(registro["atalho"], "continuidade")
        self.assertEqual(registro["especialista"], "Backend Specialist")
        self.assertEqual(registro["nivel_final"], "dificil")
        self.assertEqual(registro["modelo"], "opus")
        self.assertEqual(registro["skill"], "bug-investigation")
        self.assertTrue(registro["retomar"])
        self.assertIn(r.INSTRUCAO_RETOMADA, contexto)
        self.assertIn("execucao.py verificar", contexto)
        self.assertIn(r.REGRA_COORDENADOR, contexto)
        self.assertIn("SendMessage", contexto)

    def test_sessao_bifurcada_herda_da_origem(self):
        self.modo("on")
        self.gravar_decisao("original", 3, **self.ANTERIOR)
        with mock.patch.dict(os.environ, {"ROTEADOR_CONTINUIDADE_ORIGEM": "original"}):
            registro, _ = self.processar("[continuidade] x", session_id="bifurcada")
        self.assertEqual(registro["especialista"], "Backend Specialist")
        self.assertIsNotNone(registro["herdou_de"])

    def test_pula_atalhos_sem_nivel(self):
        self.modo("on")
        self.gravar_decisao("s1", 6, **self.ANTERIOR)
        self.gravar_decisao("s1", 5, atalho="direto")  # `>>` depois da tarefa
        registro, _ = self.processar("[continuidade] x")
        self.assertEqual(registro["especialista"], "Backend Specialist")

    def test_sem_decisao_anterior_usa_nivel_de_falha(self):
        self.modo("on")
        registro, contexto = self.processar("[continuidade] x", session_id="nova")
        self.assertEqual(registro["nivel_final"], CONFIG["nivel_em_falha"])
        self.assertEqual(registro["especialista"], "general-purpose")
        self.assertIsNone(registro["skill"])
        self.assertIn(r.INSTRUCAO_RETOMADA, contexto)

    def test_modo_skills_sem_regra_do_coordenador(self):
        self.modo("skills")
        self.gravar_decisao("s1", 4, **self.ANTERIOR)
        registro, contexto = self.processar("[continuidade] x")
        self.assertNotIn(r.REGRA_COORDENADOR, contexto)
        self.assertIn(r.INSTRUCAO_RETOMADA, contexto)
        self.assertIn(r.REGRA_AUTONOMIA, contexto)
        self.assertIn(".context/skills/bug-investigation/SKILL.md", contexto)

    def test_modo_off_nao_injeta(self):
        self.modo("off")
        registro, contexto = self.processar("[continuidade] x")
        self.assertEqual(registro["atalho"], "off")
        self.assertEqual(contexto, "")

    def test_mensagem_comum_ainda_consulta_o_jev(self):
        self.modo("skills")
        respostas = {"skill": {"choice": "nenhuma", "probabilities": {"nenhuma": 1.0}, "confidence": 0.9}}
        with mock.patch.object(r, "consultar_jev", return_value=(respostas, 10)) as jev:
            registro, _ = r.processar({"prompt": "explica o que é RLS", "session_id": "s1"}, CONFIG)
        jev.assert_called_once()
        self.assertIsNone(registro["atalho"])

    def test_status_da_retomada(self):
        d = r.decisao_de_continuidade(CONFIG, self.ANTERIOR) | {"atalho": "continuidade"}
        texto = r.texto_status(CONFIG, d, "on")
        self.assertIn("retomada [continuidade]", texto)
        self.assertIn("Backend Specialist", texto)

    def test_marca_igual_a_do_continuidade(self):
        import continuidade

        self.assertEqual(r.MARCA_CONTINUIDADE, continuidade.MARCA)


if __name__ == "__main__":
    unittest.main()
