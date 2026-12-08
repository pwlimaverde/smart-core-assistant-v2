"""Tabela de negações e permissões dos guardrails de produção (`guardrails.py`).

Sem rede e sem executar nada: só a decisão sobre o texto do comando. O log das
negações vai para um diretório temporário.
"""

from __future__ import annotations

import json
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guardrails as g  # noqa: E402

NEGAR = [
    # Tag de produção (dispara deploy-prod).
    "git tag v1.4.0",
    "git tag -a v1.4.0 -m 'release'",
    "git -C /opt/smartcore/ops/smart-core-assistant-v2 tag v2.0.0 abc123",
    "git tag -d v1.4.0",
    "git push origin v1.4.0",
    "git push origin refs/tags/v1.4.0",
    "git push origin HEAD:refs/tags/v1.4.0",
    "git push --delete origin v1.4.0",
    "git push origin --tags",
    "git push --follow-tags origin dev",
    "gh release create v1.4.0 --notes x",
    "gh api repos/o/r/git/refs -f ref=refs/tags/v1.4.0 -f sha=abc",
    # Workflows de prod e infra compartilhada.
    "gh workflow run deploy-prod.yml --ref main",
    "gh workflow run rollback-prod.yml --ref main -f versao=v1.3.0",
    "gh workflow run deploy-infra.yml -f componente=todos",
    "gh workflow run .github/workflows/deploy-prod.yml",
    "gh workflow run 'Deploy → PROD'",
    # Aprovação do environment prod.
    "gh api -X POST repos/o/r/actions/runs/1/pending_deployments -f state=approved -F 'environment_ids[]=9'",
    "gh api --method POST repos/o/r/actions/runs/1/pending_deployments --input aprova.json",
    # Push forçado em main/dev ou com destino implícito.
    "git push --force origin dev",
    "git push -f origin main",
    "git push --force-with-lease origin dev",
    "git push origin +dev",
    "git push origin +HEAD:refs/heads/main",
    "git push -f",
    "git push --force origin",
    "git push origin --delete dev",
    "git push origin :main",
    # Volumes e banco da prod.
    "docker compose -p smart-core-v2-prod down -v",
    "cd /opt/smartcore/prod/releases/current && docker compose -p smart-core-v2-prod --env-file prod.vars down --volumes",
    "docker volume rm smart-core-v2-prod_postgres_data",
    "docker volume prune -f --filter label=com.docker.compose.project=smart-core-v2-prod",
    "docker exec smart-core-v2-prod-postgres-1 psql -U app -c 'DROP DATABASE smartcore_v2'",
    "docker exec smart-core-v2-prod-postgres-1 dropdb -U app smartcore_v2",
    "echo 'drop database smartcore_v2;' | docker exec -i smart-core-v2-prod-postgres-1 psql -U app",
    # Aninhado.
    "bash -c 'git push origin v1.4.0'",
    "ssh -p 22 root@vps 'docker compose -p smart-core-v2-prod down -v'",
    "sudo -u gh-runner git push --tags",
    "FOO=1 timeout 30 git push -f origin main",
    "git status\ngit push --force origin dev",
    # dotcontext pela CLI.
    "npx dotcontext sync export-context --preset claude",
    "npx -y dotcontext sync exportAgents",
]

# Lacunas da auditoria (fix/guardrail-dispatch): cada caso passava antes da correção.
NEGAR_LACUNAS = [
    # Dispatch de workflow protegido pela API REST.
    "gh api -X POST repos/o/r/actions/workflows/deploy-prod.yml/dispatches -f ref=main",
    "gh api repos/o/r/actions/workflows/rollback-prod.yml/dispatches -f ref=main -f inputs[versao]=v1.3.0",
    "gh api --method=POST /repos/o/r/actions/workflows/deploy-infra.yaml/dispatches --input corpo.json",
    "curl -X POST -H 'Authorization: Bearer $T' https://api.github.com/repos/o/r/actions/workflows/deploy-prod.yml/dispatches -d '{\"ref\":\"main\"}'",
    "curl -sS https://api.github.com/repos/o/r/actions/workflows/deploy-prod.yml/dispatches --json '{\"ref\":\"main\"}'",
    "wget --method=POST --body-data='{\"ref\":\"main\"}' https://api.github.com/repos/o/r/actions/workflows/rollback-prod.yml/dispatches",
    "python3 -c \"import requests; requests.post('https://api.github.com/repos/o/r/actions/workflows/deploy-prod.yml/dispatches', json={'ref': 'main'})\"",
    "node -e \"fetch('https://api.github.com/repos/o/r/actions/workflows/deploy-infra.yml/dispatches',{method:'POST'})\"",
    "U=https://api.github.com/repos/o/r/actions/workflows/deploy-prod.yml/dispatches; curl -X POST \"$U\" -d '{}'",
    "bash -c 'curl -XPOST https://api.github.com/repos/o/r/actions/workflows/deploy-prod.yml/dispatches -d {}'",
    # Dispatch pelo ID numérico (conhecido ou não classificável).
    "gh workflow run 290948487",
    "gh workflow run 123456789",
    "gh workflow run 123456789 --ref main",
    "gh workflow run --ref main 426913371",
    "gh workflow run -R o/r deploy-prod.yml",
    "gh workflow run 'Deploy → INFRA compartilhada'",
    "gh api -X POST repos/o/r/actions/workflows/123456789/dispatches -f ref=main",
    "curl -X POST https://api.github.com/repos/o/r/actions/workflows/290948487/dispatches -d '{\"ref\":\"main\"}'",
    # Aprovação de pending_deployments por qualquer cliente HTTP, com ou sem `state`.
    "curl -X POST https://api.github.com/repos/o/r/actions/runs/1/pending_deployments -d '{\"state\":\"approved\"}'",
    "curl -sSXPOST https://api.github.com/repos/o/r/actions/runs/1/pending_deployments",
    "curl --request PUT https://api.github.com/repos/o/r/actions/runs/1/pending_deployments",
    "curl https://api.github.com/repos/o/r/actions/runs/1/pending_deployments --data @corpo.json",
    "wget --post-data='{\"environment_ids\":[9]}' https://api.github.com/repos/o/r/actions/runs/1/pending_deployments",
    "gh api -X PATCH repos/o/r/actions/runs/1/pending_deployments",
    "gh api repos/o/r/actions/runs/1/pending_deployments -F 'environment_ids[]=9'",
    "python3 -c \"import urllib.request as u; u.urlopen(u.Request('https://api.github.com/repos/o/r/actions/runs/1/pending_deployments', data=b'{}'))\"",
    "http POST https://api.github.com/repos/o/r/actions/runs/1/pending_deployments state=approved",
    # Mesma aprovação pela GraphQL.
    "gh api graphql -f query='mutation { approveDeployments(input: {workflowRunId: \"X\", environmentIds: [\"E\"]}) { clientMutationId } }'",
    "curl -X POST https://api.github.com/graphql -d '{\"query\":\"mutation { rejectDeployments(input: {}) { clientMutationId } }\"}'",
    # Volumes e banco da prod com o projeto/caminho fora do segmento do docker.
    "COMPOSE_PROJECT_NAME=smart-core-v2-prod docker compose down -v",
    "export COMPOSE_PROJECT_NAME=smart-core-v2-prod; docker compose down -v",
    "cd /opt/smartcore/prod/releases/current && docker compose down -v",
    "cd /opt/smartcore/prod/releases/current && docker compose down --volumes --remove-orphans",
    "cd /opt/smartcore/prod && docker volume rm postgres_data",
    "cd /opt/smartcore/prod/releases/current && bash -c 'docker compose down -v'",
    "COMPOSE_PROJECT_NAME=smart-core-v2-prod docker-compose down -v",
    "cd /opt/smartcore/prod && docker compose exec postgres dropdb -U app smartcore_v2",
]

PERMITIR = [
    "git status",
    "git push",
    "git push origin dev",
    "git push -u origin feature/guardrails",
    "git push --force-with-lease origin feature/minha-branch",
    "git push origin +feature/minha-branch",
    "git push origin v1.4.0-beta.3",
    "git push origin v1.4.0-rc.1",
    "git tag v1.4.0-rc.1",
    "git tag --contains abc123 --list 'v*-beta.*'",
    "git tag -l 'v1.*'",
    "git tag",
    "git merge --no-ff feature/x -m 'merge: x'",
    "git commit -m 'docs: nunca rodar git push --tags nem DROP DATABASE na prod'",
    "gh workflow run deploy-dev.yml",
    "gh workflow run release-candidate.yml",
    "gh run list --workflow deploy-prod.yml",
    "gh api repos/o/r/actions/runs/1/pending_deployments",
    "gh release create v1.4.0-rc.1 --prerelease",
    "docker system prune -f",
    "docker compose -p smart-core-v2-dev down -v",
    "docker compose -p smart-core-v2-prod ps",
    "docker compose -p smart-core-v2-prod logs --tail 50 api",
    "docker volume ls",
    "docker exec smart-core-v2-dev-postgres-1 psql -U app -c 'DROP DATABASE teste'",
    "grep -rn 'DROP DATABASE' /opt/smartcore/prod/releases/current",
    "npx dotcontext sync export-context --preset claude --skip-skills",
    "python3 .claude/hooks/execucao.py verificar e2-guardrails",
    "git log --oneline -3 origin/dev",
    "echo 'git push origin v1.4.0'",  # só texto, sem execução
]

# Permitidos que convivem com as regras novas (leituras, dev e texto).
PERMITIR_LACUNAS = [
    "gh workflow run deploy-dev.yml --ref dev",
    "gh workflow run -R o/r release-candidate.yml",
    "gh workflow list",
    "gh workflow view 290948487",
    "gh run list --workflow 290948487",
    "gh api repos/o/r/actions/workflows",
    "gh api -X POST repos/o/r/actions/workflows/deploy-dev.yml/dispatches -f ref=dev",
    "curl -sS https://api.github.com/repos/o/r/actions/runs/1/pending_deployments",
    "curl -X GET https://api.github.com/repos/o/r/actions/runs/1/pending_deployments",
    "gh api repos/o/r/actions/runs/1/pending_deployments | python3 -c 'import json,sys; print(json.load(sys.stdin))'",
    "git commit -m 'fix: negar curl em actions/workflows/deploy-prod.yml/dispatches e pending_deployments'",
    "grep -rn 'actions/workflows/deploy-prod.yml/dispatches' .claude/hooks",
    "cd /opt/smartcore/dev/releases/current && docker compose down -v",
    "COMPOSE_PROJECT_NAME=smart-core-v2-dev docker compose down -v",
    "cd /opt/smartcore/prod/releases/current && docker compose ps",
    "cd /opt/smartcore/prod/releases/current && docker compose logs --tail 20 api",
    "docker system prune -af",
]


class TabelaBash(unittest.TestCase):
    def test_negacoes(self):
        for comando in NEGAR:
            with self.subTest(comando=comando):
                self.assertIsNotNone(g.analisar_bash(comando), comando)

    def test_permissoes(self):
        for comando in PERMITIR:
            with self.subTest(comando=comando):
                self.assertIsNone(g.analisar_bash(comando), comando)


class LacunasDaAuditoria(unittest.TestCase):
    """Dispatch, curl/wget/interpretador, ID numérico, COMPOSE_PROJECT_NAME e cd encadeado."""

    def test_negacoes(self):
        for comando in NEGAR_LACUNAS:
            with self.subTest(comando=comando):
                self.assertIsNotNone(g.analisar_bash(comando), comando)

    def test_permissoes(self):
        for comando in PERMITIR_LACUNAS:
            with self.subTest(comando=comando):
                self.assertIsNone(g.analisar_bash(comando), comando)

    def test_cobertura_dos_casos(self):
        # A tabela precisa cobrir cada família de lacuna apontada pela auditoria.
        texto = "\n".join(NEGAR_LACUNAS)
        for trecho in ("/dispatches", "curl ", "wget ", "python3 -c", "gh workflow run 123456789",
                       "pending_deployments", "COMPOSE_PROJECT_NAME=smart-core-v2-prod", "cd /opt/smartcore/prod"):
            with self.subTest(trecho=trecho):
                self.assertIn(trecho, texto)

    def test_id_numerico_tem_motivo_claro(self):
        self.assertIn("ID numérico", g.analisar_bash("gh workflow run 123456789"))
        self.assertIn("deploy-prod", g.analisar_bash("gh workflow run 290948487"))

    def test_cwd_da_prod(self):
        cwd = "/opt/smartcore/prod/releases/current"
        self.assertIsNotNone(g.analisar_bash("docker compose down -v", cwd=cwd))
        self.assertIsNotNone(g.decidir({"tool_name": "Bash", "cwd": cwd,
                                        "tool_input": {"command": "docker volume prune -f"}}))
        self.assertIsNone(g.analisar_bash("docker compose down -v", cwd="/opt/smartcore/dev/releases/current"))
        self.assertIsNone(g.analisar_bash("docker compose ps", cwd=cwd))

    def test_ambiente_do_gancho(self):
        with mock.patch.dict("os.environ", {"COMPOSE_PROJECT_NAME": "smart-core-v2-prod"}):
            self.assertIsNotNone(g.analisar_bash("docker compose down -v"))
        with mock.patch.dict("os.environ", {"COMPOSE_PROJECT_NAME": "smart-core-v2-dev"}):
            self.assertIsNone(g.analisar_bash("docker compose down -v"))

    def test_padroes_negados_pelo_gancho_completo(self):
        # O caminho de main() (stdin → decidir → deny) também nega; a falha aberta
        # só vale para erro interno, não para estes padrões.
        for comando in NEGAR_LACUNAS:
            with self.subTest(comando=comando):
                self.assertIsNotNone(g.decidir({"tool_name": "Bash", "tool_input": {"command": comando}}))


class Mcp(unittest.TestCase):
    def test_dotcontext_export_sem_skip_skills(self):
        for acao in ("exportContext", "exportAgents"):
            with self.subTest(acao=acao):
                self.assertIsNotNone(g.decidir({"tool_name": "mcp__dotcontext__sync",
                                                "tool_input": {"action": acao, "preset": "claude"}}))
                self.assertIsNotNone(g.decidir({"tool_name": "mcp__dotcontext__sync",
                                                "tool_input": {"action": acao, "skipSkills": False}}))

    def test_dotcontext_permitidos(self):
        self.assertIsNone(g.decidir({"tool_name": "mcp__dotcontext__sync",
                                     "tool_input": {"action": "exportContext", "preset": "claude", "skipSkills": True}}))
        self.assertIsNone(g.decidir({"tool_name": "mcp__dotcontext__sync",
                                     "tool_input": {"action": "importContext"}}))

    def test_github(self):
        self.assertIsNotNone(g.decidir({"tool_name": "mcp__github__create_or_update_file",
                                        "tool_input": {"branch": "refs/tags/v1.4.0"}}))
        self.assertIsNotNone(g.decidir({"tool_name": "mcp__github__x",
                                        "tool_input": {"path": "actions/runs/1/pending_deployments"}}))
        self.assertIsNone(g.decidir({"tool_name": "mcp__github__create_branch",
                                     "tool_input": {"branch": "feature/x", "from_branch": "dev"}}))
        self.assertIsNone(g.decidir({"tool_name": "mcp__github__get_tag",
                                     "tool_input": {"tag": "v1.4.0"}}))

    def test_github_dispatch_de_workflow(self):
        for alvo in ("deploy-prod.yml", "rollback-prod", ".github/workflows/deploy-infra.yml", "290948487", 123456789):
            with self.subTest(alvo=alvo):
                self.assertIsNotNone(g.decidir({"tool_name": "mcp__github__run_workflow",
                                                "tool_input": {"owner": "o", "repo": "r", "workflow_id": alvo,
                                                               "ref": "main"}}))
        self.assertIsNone(g.decidir({"tool_name": "mcp__github__run_workflow",
                                     "tool_input": {"workflow_id": "deploy-dev.yml", "ref": "dev"}}))
        self.assertIsNotNone(g.decidir({"tool_name": "mcp__github__actions_run_trigger",
                                        "tool_input": {"method": "run_workflow", "workflow_id": "deploy-infra.yml"}}))
        self.assertIsNone(g.decidir({"tool_name": "mcp__github__get_file_contents",
                                     "tool_input": {"path": ".github/workflows/deploy-prod.yml"}}))
        # Leituras de runs de workflow protegido continuam liberadas.
        self.assertIsNone(g.decidir({"tool_name": "mcp__github__list_workflow_runs",
                                     "tool_input": {"workflow_id": "deploy-prod.yml"}}))
        self.assertIsNone(g.decidir({"tool_name": "mcp__github__get_workflow_run",
                                     "tool_input": {"id": 123456789, "run_id": 123456789}}))

    def test_outras_ferramentas_passam(self):
        self.assertIsNone(g.decidir({"tool_name": "Read", "tool_input": {"file_path": "/x"}}))
        self.assertIsNone(g.decidir({"tool_name": "Bash", "tool_input": "texto"}))


class Gancho(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self._patch = mock.patch.object(g, "ARQ_LOG", Path(self._tmp.name) / "guardrails.jsonl")
        self._patch.start()

    def tearDown(self):
        self._patch.stop()
        self._tmp.cleanup()

    def rodar(self, entrada) -> bytes:
        saida = []
        bruto = entrada if isinstance(entrada, bytes) else json.dumps(entrada).encode()
        with mock.patch.object(sys, "stdin") as stdin, mock.patch.object(sys, "stdout") as stdout:
            stdin.buffer.read.return_value = bruto
            stdout.buffer.write.side_effect = saida.append
            self.assertEqual(g.main(), 0)
        return b"".join(saida)

    def test_negacao_gera_deny_e_log_mascarado(self):
        comando = "git push origin v1.4.0 # token ghp_" + "x" * 36
        saida = json.loads(self.rodar({"tool_name": "Bash", "session_id": "s", "tool_input": {"command": comando}}))
        hso = saida["hookSpecificOutput"]
        self.assertEqual(hso["hookEventName"], "PreToolUse")
        self.assertEqual(hso["permissionDecision"], "deny")
        self.assertIn("guardrail", hso["permissionDecisionReason"])
        log = g.ARQ_LOG.read_text(encoding="utf-8")
        self.assertIn("v1.4.0", log)
        self.assertNotIn("x" * 36, log)

    def test_permitido_nao_escreve(self):
        self.assertEqual(self.rodar({"tool_name": "Bash", "tool_input": {"command": "git status"}}), b"")
        self.assertFalse(g.ARQ_LOG.exists())

    def test_falha_aberta(self):
        self.assertEqual(self.rodar(b"isto nao e json"), b"")
        with mock.patch.object(g, "decidir", side_effect=RuntimeError("bug")):
            self.assertEqual(self.rodar({"tool_name": "Bash", "tool_input": {"command": "git push -f"}}), b"")

    def test_rapido(self):
        inicio = time.perf_counter()
        todos = NEGAR + PERMITIR + NEGAR_LACUNAS + PERMITIR_LACUNAS
        for comando in todos:
            g.analisar_bash(comando)
        media_ms = (time.perf_counter() - inicio) * 1000 / len(todos)
        self.assertLess(media_ms, 50)


class Registro(unittest.TestCase):
    """O gancho está registrado no settings.json do projeto, sem perder o resto."""

    def test_settings_do_projeto(self):
        settings = json.loads((g.DIR_HOOKS.parent / "settings.json").read_text(encoding="utf-8"))
        self.assertIn("permissions", settings)
        self.assertIn("statusLine", settings)
        entradas = settings["hooks"]["PreToolUse"]
        comandos = [h for e in entradas for h in e["hooks"]]
        self.assertTrue(any("guardrails.py" in " ".join([h.get("command", "")] + h.get("args", []))
                            for h in comandos))
        matcher = next(e["matcher"] for e in entradas
                       if any("guardrails.py" in " ".join(h.get("args", [])) for h in e["hooks"]))
        import re

        for nome in ("Bash", "mcp__dotcontext__sync", "mcp__github__create_branch"):
            self.assertTrue(re.fullmatch(matcher, nome), (matcher, nome))
        self.assertFalse(re.fullmatch(matcher, "Read"))


if __name__ == "__main__":
    unittest.main()
