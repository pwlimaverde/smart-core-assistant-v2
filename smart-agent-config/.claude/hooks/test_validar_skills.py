"""Testes do validador da biblioteca de skills (`validar_skills.py`).

Monta bibliotecas falsas em diretório temporário: não lê nem grava a real.
Execução: `python3 -m unittest discover -s .claude/hooks -p 'test_*.py'`
(a partir de `smart-agent-config/`; roda no job `agent-config` do CI).
"""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import validar_skills as v  # noqa: E402

AGENTE = "---\ntype: agent\nname: Bug Fixer\ndescription: Corrige bugs\n---\n"


def skill(nome: str, descricao: str, *, scaffold: bool = True) -> str:
    if scaffold:
        return f"---\ntype: skill\nname: {nome.title()}\ndescription: {descricao}\nskillSlug: {nome}\n---\n# x\n"
    return f"---\nname: {nome}\ndescription: {descricao}\n---\n# x\n"


class Biblioteca:
    """Raiz falsa com `.context/skills` e `.context/agents`."""

    def __init__(self, skills: dict[str, str]):
        self._tmp = tempfile.TemporaryDirectory()
        self.raiz = Path(self._tmp.name)
        self.skills = self.raiz / ".context" / "skills"
        self.agentes = self.raiz / ".context" / "agents"
        self.agentes.mkdir(parents=True)
        (self.agentes / "bug-fixer.md").write_text(AGENTE, encoding="utf-8")
        for pasta, conteudo in skills.items():
            (self.skills / pasta).mkdir(parents=True)
            (self.skills / pasta / "SKILL.md").write_text(conteudo, encoding="utf-8")

    def validar(self, config: dict, teto: int = v.TETO_PAYLOAD_PADRAO):
        return v.validar(self.skills, config, self.agentes, self.raiz, teto)

    def fechar(self):
        self._tmp.cleanup()


CONFIG_OK = {
    "skills_fora_do_jev_prefixos": ["prevc-"],
    "pares_concorrentes": [{"par": ["code-review", "bug-investigation"], "especializada": "bug-investigation"}],
    "skill_para_especialista": {"bug-investigation": "Bug Fixer", "code-review": "general-purpose"},
    "skills_manuais": ["code-review"],
    "fase_para_skill": {"E": "prevc-execution"},
}


def biblioteca_valida(**extra) -> Biblioteca:
    skills = {
        "code-review": skill("code-review", "Revisa código"),
        "bug-investigation": skill("bug-investigation", "Investiga bugs", scaffold=False),
        "prevc-execution": skill("prevc-execution", "Fase E"),
    }
    skills.update(extra)
    return Biblioteca(skills)


class ValidarSkills(unittest.TestCase):
    def setUp(self):
        self.bib = biblioteca_valida()

    def tearDown(self):
        self.bib.fechar()

    def test_biblioteca_valida_passa(self):
        erros, avisos, payload = self.bib.validar(CONFIG_OK)
        self.assertEqual(erros, [])
        self.assertEqual(avisos, [])
        # prevc-* fica fora do payload do Jev.
        self.assertEqual(payload, len("Revisa código") + len("Investiga bugs"))

    def test_descricao_em_bloco_reprovada(self):
        bib = biblioteca_valida(**{"nova": "---\nname: nova\ndescription: >\n  texto\n---\n"})
        try:
            erros, _, _ = bib.validar(CONFIG_OK)
        finally:
            bib.fechar()
        self.assertTrue(any("bloco YAML" in e for e in erros), erros)

    def test_sem_descricao_reprovada(self):
        bib = biblioteca_valida(**{"nova": "---\nname: nova\n---\n"})
        try:
            erros, _, _ = bib.validar(CONFIG_OK)
        finally:
            bib.fechar()
        self.assertTrue(any("sem `description`" in e for e in erros), erros)

    def test_slug_diferente_da_pasta_reprovado(self):
        bib = biblioteca_valida(**{"nova": skill("outra", "x")})
        try:
            erros, _, _ = bib.validar(CONFIG_OK)
        finally:
            bib.fechar()
        self.assertTrue(any("diferente do nome da pasta" in e for e in erros), erros)

    def test_slug_inexistente_em_par_reprovado(self):
        config = dict(CONFIG_OK, pares_concorrentes=[{"par": ["code-review", "fantasma"], "especializada": "fantasma"}])
        erros, _, _ = self.bib.validar(config)
        self.assertEqual(sum("`fantasma`" in e for e in erros), 2, erros)

    def test_slug_inexistente_em_manuais_e_fase_reprovado(self):
        config = dict(CONFIG_OK, skills_manuais=["sumida"], fase_para_skill={"P": "prevc-planning"})
        erros, _, _ = self.bib.validar(config)
        self.assertTrue(any("`sumida`" in e for e in erros), erros)
        self.assertTrue(any("`prevc-planning`" in e for e in erros), erros)

    def test_especialista_inexistente_reprovado(self):
        config = dict(CONFIG_OK, skill_para_especialista={"code-review": "Revisor Fantasma"})
        erros, _, _ = self.bib.validar(config)
        self.assertTrue(any("Revisor Fantasma" in e for e in erros), erros)

    def test_copia_da_biblioteca_reprovada(self):
        (self.bib.raiz / ".claude" / "skills").mkdir(parents=True)
        erros, _, _ = self.bib.validar(CONFIG_OK)
        self.assertTrue(any("cópia da biblioteca" in e for e in erros), erros)

    def test_teto_de_payload(self):
        erros, _, payload = self.bib.validar(CONFIG_OK, teto=10)
        self.assertGreater(payload, 10)
        self.assertTrue(any("acima do teto" in e for e in erros), erros)

    def test_descricao_longa_e_aviso_e_payload_truncado(self):
        longa = "x" * (v.LIMITE_DESCRICAO + 50)
        bib = biblioteca_valida(**{"longa": skill("longa", longa)})
        try:
            erros, avisos, payload = bib.validar(CONFIG_OK)
        finally:
            bib.fechar()
        self.assertEqual(erros, [])
        self.assertTrue(any("longa" in a for a in avisos), avisos)
        self.assertEqual(payload, len("Revisa código") + len("Investiga bugs") + v.LIMITE_DESCRICAO)


class EntregaContinua(unittest.TestCase):
    def test_precisa_ficar_fora_do_jev(self):
        bib = biblioteca_valida(**{"entrega-continua": skill("entrega-continua", "Pipeline")})
        try:
            erros, _, _ = bib.validar(CONFIG_OK)
            self.assertTrue(any("fora do Jev" in e for e in erros), erros)
            config = dict(CONFIG_OK, skills_fora_do_jev_prefixos=["prevc-", "entrega-"])
            erros, _, payload = bib.validar(config)
            self.assertEqual(erros, [])
            self.assertEqual(payload, len("Revisa código") + len("Investiga bugs"))
        finally:
            bib.fechar()


class BibliotecaReal(unittest.TestCase):
    """A biblioteca do repositório precisa passar (é o que o CI exige)."""

    def test_biblioteca_do_repositorio(self):
        import json

        import roteador as r

        config = json.loads(r.ARQ_CONFIG.read_text(encoding="utf-8"))
        erros, _, _ = v.validar(r.DIR_SKILLS, config, r.DIR_AGENTES, r.RAIZ)
        self.assertEqual(erros, [])


if __name__ == "__main__":
    unittest.main()
