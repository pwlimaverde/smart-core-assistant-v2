"""Testes do gerador de stubs de comando (`gerar_stubs_skills.py`), inclusive `--check`.

Os stubs vão para um diretório temporário: `.claude/commands/` real não é tocado.
"""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gerar_stubs_skills as gs  # noqa: E402

CONFIG = json.loads(gs.ARQ_CONFIG.read_text(encoding="utf-8"))


class Stubs(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)
        self._patch = mock.patch.object(gs, "DIR_COMANDOS", self.dir)
        self._patch.start()
        self._saida = mock.patch("sys.stdout")
        self._saida.start()

    def tearDown(self):
        self._saida.stop()
        self._patch.stop()
        self._tmp.cleanup()

    def test_gerar_e_checar_em_sincronia(self):
        self.assertEqual(gs.main([]), 0)
        nomes = sorted(p.name for p in self.dir.glob("*.md"))
        self.assertEqual(nomes, sorted(f"{s}.md" for s in CONFIG["skills_manuais"]))
        self.assertEqual(gs.checar(CONFIG), [])
        self.assertEqual(gs.main(["--check"]), 0)

    def test_check_nao_grava(self):
        self.assertEqual(gs.main(["--check"]), 1)  # diretório vazio: faltam todos
        self.assertEqual(list(self.dir.iterdir()), [])

    def test_stub_editado_a_mao_e_detectado(self):
        gs.main([])
        alvo = self.dir / f"{CONFIG['skills_manuais'][0]}.md"
        alvo.write_text(alvo.read_text(encoding="utf-8") + "\nedição manual\n", encoding="utf-8")
        problemas = gs.checar(CONFIG)
        self.assertEqual(problemas, [f"stub {alvo.name} desatualizado"])
        self.assertEqual(gs.main(["--check"]), 1)

    def test_stub_orfao_e_detectado_e_removido(self):
        gs.main([])
        orfao = self.dir / "skill-que-saiu.md"
        orfao.write_text(gs.stub("skill-que-saiu", "x"), encoding="utf-8")
        manual = self.dir / "roteador.md"  # comando escrito à mão, sem a marca do gerador
        manual.write_text("comando manual\n", encoding="utf-8")
        self.assertEqual(gs.checar(CONFIG), ["stub órfão skill-que-saiu.md"])
        gs.main([])
        self.assertFalse(orfao.exists())
        self.assertTrue(manual.exists())

    def test_stub_aponta_para_a_biblioteca_unica(self):
        texto = gs.stub("minha-skill", "d" * 300)
        self.assertIn(".context/skills/minha-skill/SKILL.md", texto)
        self.assertIn("disable-model-invocation: true", texto)
        self.assertIn("<!-- stub-skill:minha-skill -->", texto)
        descricao = json.loads(texto.splitlines()[1].removeprefix("description: "))
        self.assertLessEqual(len(descricao), 250)


if __name__ == "__main__":
    unittest.main()
