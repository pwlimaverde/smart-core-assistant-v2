"""Guardrail: texto não é execução (heredoc e mensagem de commit), caso de 08/12.

Em 08/12 o guardrail negou dois comandos legítimos: uma script `python3 - <<'EOF'`
que só editava `test_guardrails.py` (o texto citava `…/deploy-prod.yml/dispatches`)
e um `git commit -F - <<'EOF'` cuja mensagem citava `DROP DATABASE`, `psql` e a
prod. A correção tira só o texto provado (lista de permitidos); heredoc passado a
`bash`, `sh`, `psql` ou a Python com rede continua analisado. Sem rede.
"""

from __future__ import annotations

import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guardrails as g  # noqa: E402

URL_DISPATCH = "https://api.github.com/repos/o/r/actions/workflows/deploy-prod.yml/dispatches"

# Reprodução do falso positivo de 08/12 01:06 (script que só edita arquivo).
FALSO_POSITIVO_PYTHON = f"""python3 - <<'EOF'
from pathlib import Path
p = Path(".claude/hooks/test_guardrails.py")
s = p.read_text(encoding="utf-8")
def troca(v, n):
    global s
    assert s.count(v) == 1, v[:50]
    s = s.replace(v, n)

troca('''    # dotcontext pela CLI.''', '''    "curl -X POST {URL_DISPATCH} -d '{{}}'",
    "python3 -c \\\\"import requests; requests.post('{URL_DISPATCH}')\\\\"",
    "gh api -X POST repos/o/r/actions/runs/1/pending_deployments -f state=approved",
    # dotcontext pela CLI.''')
p.write_text(s, encoding="utf-8")
EOF"""

# Reprodução do falso positivo de 08/12 01:08 (mensagem de commit).
FALSO_POSITIVO_COMMIT = """git add .claude/hooks/guardrails.py .claude/hooks/test_guardrails.py && git commit -q -F - <<'EOF'
fix(guardrails): negar dispatch de prod/infra, aprovação de deploy e down -v da prod em qualquer forma

- dispatch de deploy-prod, rollback-prod e deploy-infra pela API REST (gh api,
  curl, wget, httpie, python, node) e pelo ID numérico;
- docker compose down -v e docker volume rm com COMPOSE_PROJECT_NAME=smart-core-v2-prod;
- psql
  DROP DATABASE smartcore_v2 e dropdb na prod (cd /opt/smartcore/prod);
- gh workflow run deploy-prod.yml e git push --tags continuam negados.
EOF"""

PERMITIR = [
    FALSO_POSITIVO_PYTHON,
    FALSO_POSITIVO_COMMIT,
    # Mensagem de commit em -m/--message/-F, inline ou por $(cat <<EOF).
    "git commit -m 'gh workflow run deploy-prod.yml' && git push origin dev",
    "psql -c 'select 1' && git commit -am 'DROP DATABASE na prod: nunca'",
    "git commit --message='curl -X POST " + URL_DISPATCH + "'",
    "git commit -qm 'dropdb smartcore_v2 na prod' -- arquivo",
    "git commit -m \"$(cat <<'EOF'\nfix: negar gh workflow run deploy-prod.yml e dropdb na prod\nEOF\n)\"",
    "gh pr create --title t --body \"$(cat <<'EOF'\ngh workflow run deploy-prod.yml\nEOF\n)\"",
    # Corpo escrito em arquivo que o comando não executa.
    "cat > /tmp/nota.md <<'EOF'\ngh workflow run deploy-prod.yml\ndocker compose -p smart-core-v2-prod down -v\nEOF",
    "cat <<'EOF' > /tmp/nota.md\ngit push origin v1.4.0\nEOF",
    "tee /tmp/nota.md <<'EOF'\ngit push --force origin main\nEOF",
    # Python provado sem rede.
    "python3 - <<'EOF'\nimport json, re\nprint(re.sub('x', 'y', '" + URL_DISPATCH + "'))\nEOF",
]

NEGAR = [
    # Heredoc de shell continua analisado.
    "bash <<EOF\ngh workflow run deploy-prod.yml --ref main\nEOF",
    "bash <<'EOF'\ngh workflow run deploy-prod.yml --ref main\nEOF",
    "sh -s <<-EOF\n\tgit push origin v1.4.0\n\tEOF",
    "bash << 'FIM'\ncd /opt/smartcore/prod/releases/current\ndocker compose down -v\nFIM",
    # psql com DROP DATABASE da prod.
    "docker exec -i smart-core-v2-prod-postgres-1 psql -U app <<'SQL'\nDROP DATABASE smartcore_v2;\nSQL",
    # Python com rede, processo ou execução dinâmica.
    "python3 - <<'EOF'\nimport requests\nrequests.post('" + URL_DISPATCH + "', json={'ref': 'main'})\nEOF",
    "python3 - <<'EOF'\nimport subprocess\nsubprocess.run(['curl', '-X', 'POST', '" + URL_DISPATCH + "'])\nEOF",
    "python3 - <<'EOF'\nm = __import__('urllib.request')\nm.request.urlopen('" + URL_DISPATCH + "', data=b'{}')\nEOF",
    "python3 - <<'EOF'\nimport urllib.request as u\n"
    "u.urlopen(u.Request('https://api.github.com/repos/o/r/actions/runs/1/pending_deployments', data=b'{}'))\nEOF",
    # Heredoc sem aspas: o shell executa `$(…)` do corpo, mesmo indo para arquivo.
    "cat > /tmp/x <<EOF\n$(gh workflow run deploy-prod.yml)\nEOF",
    # Arquivo escrito e executado no mesmo comando.
    "cat > /tmp/x.sh <<'EOF'\ngh workflow run deploy-prod.yml\nEOF\nbash /tmp/x.sh",
    # Corpo levado adiante por pipe.
    "cat <<'EOF' | bash\ngh workflow run deploy-prod.yml\nEOF",
    # A mensagem sai, o comando de verdade não.
    "git commit -m 'ok' && gh workflow run deploy-prod.yml",
    "git commit -F - <<'EOF'\nmsg\nEOF\ngit push origin v1.4.0",
    # Heredoc sem terminador: nada é tirado.
    "cat > /tmp/x <<'EOF'\ngit push origin v1.4.0",
]


class TextoNaoEExecucao(unittest.TestCase):
    def test_falsos_positivos_de_08_12_e_texto_passam(self):
        for comando in PERMITIR:
            with self.subTest(comando=comando[:80]):
                self.assertIsNone(g.analisar_bash(comando), comando)

    def test_execucao_continua_negada(self):
        for comando in NEGAR:
            with self.subTest(comando=comando[:80]):
                self.assertIsNotNone(g.analisar_bash(comando), comando)

    def test_pelo_gancho_completo(self):
        self.assertIsNone(g.decidir({"tool_name": "Bash", "tool_input": {"command": FALSO_POSITIVO_COMMIT}}))
        self.assertIsNotNone(g.decidir({"tool_name": "Bash", "tool_input": {"command": NEGAR[0]}}))

    def test_python_sem_rede(self):
        self.assertTrue(g._python_sem_rede("from pathlib import Path\nPath('x').write_text('y')"))
        self.assertFalse(g._python_sem_rede("import os\nos.system('x')"))
        self.assertFalse(g._python_sem_rede("from . import x"))
        self.assertFalse(g._python_sem_rede("print(getattr(__builtins__, 'ev' + 'al'))"))
        self.assertFalse(g._python_sem_rede("isto não é python ("))

    def test_mensagem_de_commit_sai_so_do_commit(self):
        self.assertEqual(g._sem_mensagem_de_commit(["git", "commit", "-q", "-m", "x", "--", "a"]),
                         ["git", "commit", "-q", "--", "a"])
        self.assertEqual(g._sem_mensagem_de_commit(["git", "tag", "-m", "x"]), ["git", "tag", "-m", "x"])


class LogPrivado(unittest.TestCase):
    """O log de negações nasce (e fica) com modo 600."""

    @unittest.skipIf(os.name == "nt", "modo POSIX")
    def test_modo_600(self):
        with tempfile.TemporaryDirectory() as tmp:
            arq = Path(tmp) / "guardrails.jsonl"
            arq.write_text("", encoding="utf-8")
            arq.chmod(0o644)
            with mock.patch.object(g, "ARQ_LOG", arq):
                g.registrar({"tool_name": "Bash", "tool_input": {"command": "git push -f"}}, "teste")
            self.assertEqual(arq.stat().st_mode & 0o777, 0o600)
            novo = Path(tmp) / "novo.jsonl"
            with mock.patch.object(g, "ARQ_LOG", novo):
                g.registrar({"tool_name": "Bash", "tool_input": {"command": "git push -f"}}, "teste")
            self.assertEqual(novo.stat().st_mode & 0o777, 0o600)


if __name__ == "__main__":
    unittest.main()
