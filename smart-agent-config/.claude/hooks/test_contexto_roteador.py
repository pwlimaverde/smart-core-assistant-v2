"""Regressão do texto injetado pelo roteador (sem Jev, sem rede, sem estado).

Cobre a regra de que, no modo `on`, a sessão principal é só coordenadora em
TODA decisão (nível, skill, entregável, continuação e falha do Jev), e de que
o modo `skills`, que não delega, não recebe essa regra.

Testa só `contexto_para_claude`, função pura: não lê nem grava
`.claude/roteador/*`. Roda no CI, no job `agent-config` do `ci.yml`, com os
demais testes dos ganchos: `python3 -m unittest discover -s .claude/hooks -p
'test_*.py'` (a partir de `smart-agent-config/`). Avulso:
`python3 .claude/hooks/test_contexto_roteador.py` (o arquivo chama
`unittest.main()`); com `-m unittest` e caminho, o nome do módulo começaria por
`.` e o import falharia.
"""

from __future__ import annotations

import itertools
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import roteador as r  # noqa: E402

NIVEIS = {"simples": "haiku", "rotina": "sonnet", "dificil": "opus"}


def decisoes():
    """Todas as combinações relevantes de decisão do modo `on`."""
    for (nivel, modelo), skill, texto, retomar, falha in itertools.product(
        NIVEIS.items(), (None, "bug-investigation"), (True, False), (True, False), (None, "timeout")
    ):
        d = {
            "nivel_final": nivel,
            "modelo": modelo,
            "especialista": "general-purpose",
            "skill": skill,
            "entregavel_texto": texto,
            "retomar": retomar,
        }
        if falha:
            d["falha"] = falha
        yield d


class ContextoModoOn(unittest.TestCase):
    def test_regra_do_coordenador_em_toda_decisao(self):
        for d in decisoes():
            with self.subTest(d=d):
                texto = r.contexto_para_claude("on", d, False)
                self.assertIn(r.REGRA_COORDENADOR, texto)
                # A regra vem antes da instrução de delegação.
                self.assertLess(texto.index(r.REGRA_COORDENADOR), texto.index("Delegue ao subagente"))
                self.assertIn(f"`model: {d['modelo']}`", texto)
                self.assertIn(r.REGRA_AUTONOMIA, texto)

    def test_regras_existentes_mantidas(self):
        d = {"nivel_final": "dificil", "modelo": "opus", "especialista": "x",
             "skill": "code-review", "entregavel_texto": False, "retomar": True}
        texto = r.contexto_para_claude("on", d, False)
        for trecho in ("LITERAL", "SendMessage", "2 cobranças", "limite de", "code-review/SKILL.md"):
            self.assertIn(trecho, texto)

    def test_regra_proibe_resposta_direta(self):
        for trecho in ("SÓ coordenadora", "não responda", "inclusive pergunta curta",
                       "não o repasse ao subagente"):
            self.assertIn(trecho, r.REGRA_COORDENADOR)


class ContextoModoSkills(unittest.TestCase):
    def test_skills_nao_recebe_regra_do_coordenador(self):
        for d in decisoes():
            for ja in (True, False):
                with self.subTest(d=d, ja=ja):
                    texto = r.contexto_para_claude("skills", d, ja)
                    self.assertNotIn(r.REGRA_COORDENADOR, texto)
                    self.assertIn(r.REGRA_AUTONOMIA, texto)


if __name__ == "__main__":
    unittest.main()
