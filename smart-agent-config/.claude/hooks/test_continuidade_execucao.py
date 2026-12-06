"""SessionStart do `continuidade.py` listando execuções ponta a ponta pendentes.

O estado da continuidade e o da execução vão para diretórios temporários
(nada em `~/.claude` nem em `.claude/roteador/` é tocado).
"""

from __future__ import annotations

import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import continuidade as c  # noqa: E402
import execucao as e  # noqa: E402

DENTRO = str(c.RAIZ_REPOSITORIO / "smart-agent-config")
FORA = os.path.join(tempfile.gettempdir(), "outro-projeto")


class SessionStartComPendentes(unittest.TestCase):
    def setUp(self):
        self._cont = tempfile.TemporaryDirectory()
        self._exec = tempfile.TemporaryDirectory()
        base = Path(self._cont.name)
        self._patches = [
            mock.patch.object(c, "DIR_ESTADO", base),
            mock.patch.object(c, "ARQ_ESTADO", base / "estado.json"),
            mock.patch.object(c, "ARQ_LOG", base / "log.jsonl"),
            mock.patch.object(c, "ARQ_STATUS", base / "status.txt"),
            mock.patch.object(c, "ARQ_CONFIG_LOCAL", base / "config.json"),
            mock.patch.object(c, "TRAVA_ESTADO", base / "estado.lock"),
            mock.patch.object(e, "DIR_EXECUCAO", Path(self._exec.name)),
        ]
        for p in self._patches:
            p.start()
        os.environ.pop(c.ENV_ORIGEM, None)

    def tearDown(self):
        for p in reversed(self._patches):
            p.stop()
        self._cont.cleanup()
        self._exec.cleanup()

    def evento(self, cwd: str, sid: str = "s1") -> str:
        return c.ao_evento({"hook_event_name": "SessionStart", "session_id": sid, "cwd": cwd, "source": "startup"})

    def test_lista_execucao_em_andamento(self):
        estado, _ = e.iniciar("minha-feature", "faz X", "feature/minha-feature")
        e.aplicar_passo(estado, "push")
        e.gravar(estado)
        contexto = self.evento(DENTRO)
        self.assertIn("[execução]", contexto)
        self.assertIn("`minha-feature`", contexto)
        self.assertIn("próximo `ci_branch`", contexto)
        self.assertIn("execucao.py verificar", contexto)

    def test_sem_pendentes_nao_injeta(self):
        estado, _ = e.iniciar("pronta", "p", "feature/pronta")
        e.aplicar_passo(estado, "relatorio", situacao="concluido")
        e.gravar(estado)
        self.assertEqual(self.evento(DENTRO), "")

    def test_sessao_de_outro_projeto_nao_recebe(self):
        e.iniciar("minha-feature", "faz X", "feature/minha-feature")
        self.assertEqual(self.evento(FORA), "")

    def test_execucoes_pendentes_falha_aberta(self):
        with mock.patch.object(e, "resumo_pendentes", side_effect=RuntimeError("quebrou")):
            self.assertEqual(c.execucoes_pendentes(DENTRO), "")

    def test_saida_do_gancho_no_sessionstart(self):
        e.iniciar("minha-feature", "faz X", "feature/minha-feature")
        entrada = '{"hook_event_name": "SessionStart", "session_id": "s2", "cwd": %r}' % DENTRO
        saida = []
        with mock.patch.object(sys, "argv", ["continuidade.py"]), \
                mock.patch.object(sys, "stdin") as stdin, \
                mock.patch.object(sys, "stdout") as stdout:
            stdin.buffer.read.return_value = entrada.replace("'", '"').encode("utf-8")
            stdout.buffer.write.side_effect = saida.append
            self.assertEqual(c.main(), 0)
        self.assertTrue(saida, "o gancho deveria escrever additionalContext")
        self.assertIn(b"additionalContext", saida[0])
        self.assertIn("minha-feature".encode(), saida[0])


if __name__ == "__main__":
    unittest.main()
