"""Testes do estado da execução ponta a ponta (`execucao.py`).

Sem rede: o git e o `gh` são simulados por um executor falso. O estado vai
para um diretório temporário (o real, `.claude/roteador/execucao/`, não é tocado).
"""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import execucao as e  # noqa: E402

HEAD = "a" * 40
MERGE = "b" * 40
DEV_NOVO = "c" * 40


class ComDiretorio(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self._patch = mock.patch.object(e, "DIR_EXECUCAO", Path(self._tmp.name))
        self._patch.start()

    def tearDown(self):
        self._patch.stop()
        self._tmp.cleanup()


class Gravacao(ComDiretorio):
    def test_iniciar_cria_e_e_idempotente(self):
        estado, criado = e.iniciar("minha-feature", "faz X", "feature/minha-feature")
        self.assertTrue(criado)
        self.assertEqual(estado["proximo_passo"], "planejado")
        e.aplicar_passo(estado, "planejado")
        e.gravar(estado)
        de_novo, criado = e.iniciar("minha-feature", "outro pedido", "feature/outra")
        self.assertFalse(criado)
        self.assertEqual(de_novo["passo_concluido"], "planejado")
        self.assertEqual(de_novo["branch"], "feature/minha-feature")

    def test_slug_invalido(self):
        with self.assertRaises(ValueError):
            e.arquivo("../fora")
        with self.assertRaises(ValueError):
            e.arquivo("Maiusculo")

    def test_gravacao_atomica_sem_sobras(self):
        estado, _ = e.iniciar("f", "p", "feature/f")
        for passo in e.PASSOS[:4]:
            e.aplicar_passo(estado, passo, head_sha=HEAD)
            e.gravar(estado)
        arquivos = sorted(p.name for p in Path(self._tmp.name).iterdir())
        self.assertEqual(arquivos, ["f.json", "log.jsonl"])
        self.assertEqual(json.loads((Path(self._tmp.name) / "f.json").read_text())["passo_concluido"], "push")

    def test_pedido_e_log_mascarados(self):
        estado, _ = e.iniciar("f", "use a senha=abc123 e o token ghp_" + "x" * 30, "feature/f")
        self.assertNotIn("abc123", estado["pedido"])
        self.assertNotIn("ghp_" + "x" * 30, estado["pedido"])
        log = (Path(self._tmp.name) / "log.jsonl").read_text(encoding="utf-8")
        self.assertNotIn("abc123", log)


class Passos(ComDiretorio):
    def novo(self):
        return e.novo_estado("f", "p", "feature/f")

    def test_proximo_passo_segue_a_ordem(self):
        estado = self.novo()
        for i, passo in enumerate(e.PASSOS):
            e.aplicar_passo(estado, passo)
            esperado = e.PASSOS[i + 1] if i + 1 < len(e.PASSOS) else None
            self.assertEqual(estado["proximo_passo"], esperado)

    def test_nao_regride(self):
        estado = self.novo()
        e.aplicar_passo(estado, "ci_branch", head_sha=HEAD)
        e.aplicar_passo(estado, "push", head_sha=MERGE)  # novo push depois de corrigir o CI
        self.assertEqual(estado["passo_concluido"], "ci_branch")
        self.assertEqual(estado["head_sha"], MERGE)

    def test_relatorio_vira_aguardando_dono(self):
        estado = self.novo()
        e.aplicar_passo(estado, "relatorio")
        self.assertEqual(estado["situacao"], "aguardando_dono")

    def test_quarta_tentativa_de_ci_bloqueia(self):
        estado = self.novo()
        for _ in range(e.MAX_TENTATIVAS_CI):
            e.aplicar_passo(estado, "push", tentativa_ci=True)
        self.assertEqual(estado["situacao"], "em_andamento")
        e.aplicar_passo(estado, "push", tentativa_ci=True)
        self.assertEqual(estado["situacao"], "bloqueado")

    def test_limpar_pendencias_mantem_a_nova(self):
        estado = self.novo()
        e.aplicar_passo(estado, "deploy_dev", pendencias=["antiga"])
        e.aplicar_passo(estado, "relatorio", pendencias=["nova"], limpar_pendencias=True)
        self.assertEqual(estado["pendencias"], ["nova"])

    def test_passo_e_situacao_invalidos(self):
        with self.assertRaises(ValueError):
            e.aplicar_passo(self.novo(), "deploy_prod")
        with self.assertRaises(ValueError):
            e.aplicar_passo(self.novo(), "push", situacao="aprovado")

    def test_pendentes_ignora_concluidas(self):
        a, _ = e.iniciar("a", "p", "feature/a")
        b, _ = e.iniciar("b", "p", "feature/b")
        e.aplicar_passo(b, "relatorio", situacao="concluido")
        e.gravar(b)
        self.assertEqual([x["slug"] for x in e.pendentes()], ["a"])
        texto = e.resumo_pendentes()
        self.assertIn("`a`", texto)
        self.assertNotIn("`b`", texto)
        self.assertIn("execucao.py verificar", texto)

    def test_em_andamento_vem_primeiro_e_nunca_e_cortada(self):
        # Caso de 23/12: 50 esperando o dono e a execução em curso, no fim do alfabeto, sumia.
        for i in range(8):
            espera, _ = e.iniciar(f"a{i}", "p", f"feature/a{i}")
            e.gravar(e.aplicar_passo(espera, "relatorio"))
        e.iniciar("z-em-curso", "p", "feature/z")
        curto = e.resumo_pendentes(limite=5)
        self.assertLess(curto.index("`z-em-curso`"), curto.index("8 aguardando o dono"))
        self.assertIn("e mais 4", curto)
        self.assertIn("`z-em-curso`", e.resumo_pendentes(limite=0))
        completo = e.resumo_pendentes(limite=None)
        self.assertNotIn("e mais", completo)
        self.assertTrue(all(f"`a{i}`" in completo for i in range(8)))

    def test_sem_pendentes_texto_vazio(self):
        self.assertEqual(e.resumo_pendentes(), "")


class Executor:
    """Simula git e gh: respostas por prefixo do comando."""

    def __init__(self, respostas: dict[tuple, tuple[int, str]]):
        self.respostas = respostas
        self.chamadas: list[list[str]] = []

    def __call__(self, comando, cwd, timeout=60):
        self.chamadas.append(comando)
        for prefixo, resposta in self.respostas.items():
            if tuple(comando[: len(prefixo)]) == prefixo:
                return resposta
        return 1, ""


def runs(*itens):
    return 0, json.dumps([
        {"databaseId": i, "headSha": sha, "status": "completed", "conclusion": c} for i, sha, c in itens
    ])


class Verificar(ComDiretorio):
    def preparar(self, **campos):
        estado, _ = e.iniciar("f", "p", "feature/f")
        estado.update(campos)
        e.gravar(estado)

    def test_estado_atrasado_avanca_ate_o_deploy(self):
        # Estado parou em `push`, mas no GitHub o merge, o CI e o deploy da dev já aconteceram.
        self.preparar(passo_concluido="push", head_sha=HEAD)
        ex = Executor({
            ("git", "rev-parse", "--show-toplevel"): (0, "/repo"),
            ("git", "ls-remote"): (0, ""),  # branch apagada depois do merge
            ("git", "merge-base", "--is-ancestor", HEAD, "origin/dev"): (0, ""),
            ("git", "merge-base", "--is-ancestor", MERGE, "origin/dev"): (0, ""),
            ("git", "merge-base", "--is-ancestor", MERGE, DEV_NOVO): (0, ""),
            ("git", "log", "origin/dev"): (0, MERGE + "\n" + DEV_NOVO),
            ("gh", "run", "list", "--workflow", "ci.yml", "--limit", "30",
             "--json", "databaseId,headSha,status,conclusion", "--branch", "dev"):
                runs((11, MERGE, "cancelled"), (12, DEV_NOVO, "success")),
            ("gh", "run", "list", "--workflow", "deploy-dev.yml"): runs((21, DEV_NOVO, "success")),
            ("git", "tag", "--contains", MERGE): (0, "v1.2.0-beta.10\nv1.2.0-beta.9"),
            ("gh", "run", "view", "21"): (0, json.dumps({"jobs": [
                {"name": "Detecta mudanças", "conclusion": "success"},
                {"name": "Deploy DEV (bundle vX.Y.Z-beta.N)", "conclusion": "success"},
            ]})),
        })
        estado, obs = e.verificar("f", rodar=ex)
        self.assertEqual(estado["merge_sha"], MERGE)
        self.assertEqual(estado["passo_concluido"], "deploy_dev")
        self.assertEqual(estado["proximo_passo"], "relatorio")
        # Regra do run cancelado: vale o run verde do commit descendente.
        self.assertEqual(estado["runs"]["ci_dev"], 12)
        self.assertEqual(estado["runs"]["deploy_dev"], 21)
        self.assertEqual(estado["beta_tag"], "v1.2.0-beta.9")
        self.assertTrue(estado["deploy_implantou"])
        self.assertTrue(any("estado atrasado" in o for o in obs))

    def test_deploy_pulado_e_registrado(self):
        self.preparar(passo_concluido="merge", head_sha=HEAD, merge_sha=MERGE)
        ex = Executor({
            ("git", "rev-parse", "--show-toplevel"): (0, "/repo"),
            ("git", "merge-base", "--is-ancestor", MERGE, "origin/dev"): (0, ""),
            ("gh", "run", "list", "--workflow", "ci.yml"): runs((12, MERGE, "success")),
            ("gh", "run", "list", "--workflow", "deploy-dev.yml"): runs((21, MERGE, "success")),
            ("gh", "run", "view", "21"): (0, json.dumps({"jobs": [
                {"name": "Deploy DEV (bundle vX.Y.Z-beta.N)", "conclusion": "skipped"},
            ]})),
        })
        estado, obs = e.verificar("f", rodar=ex)
        self.assertEqual(estado["passo_concluido"], "deploy_dev")
        self.assertIs(estado["deploy_implantou"], False)
        self.assertTrue(any("sem implantar" in o for o in obs), obs)

    def test_prefere_run_do_proprio_commit_e_depois_o_descendente_mais_antigo(self):
        outro = "d" * 40
        lista = [  # mais novo primeiro, como o gh run list
            {"databaseId": 30, "headSha": outro, "status": "completed", "conclusion": "success"},
            {"databaseId": 20, "headSha": DEV_NOVO, "status": "completed", "conclusion": "success"},
            {"databaseId": 10, "headSha": MERGE, "status": "completed", "conclusion": "cancelled"},
        ]
        ex = Executor({
            ("git", "merge-base", "--is-ancestor", MERGE, outro): (0, ""),
            ("git", "merge-base", "--is-ancestor", MERGE, DEV_NOVO): (0, ""),
        })
        self.assertEqual(e._run_verde_que_contem(ex, Path("/repo"), lista, MERGE)["databaseId"], 20)
        lista.append({"databaseId": 5, "headSha": MERGE, "status": "completed", "conclusion": "success"})
        self.assertEqual(e._run_verde_que_contem(ex, Path("/repo"), lista, MERGE)["databaseId"], 5)

    def test_push_e_ci_da_branch(self):
        self.preparar(passo_concluido="implementado", head_sha=HEAD)
        ex = Executor({
            ("git", "rev-parse", "--show-toplevel"): (0, "/repo"),
            ("git", "ls-remote"): (0, f"{HEAD}\trefs/heads/feature/f"),
            ("gh", "run", "list", "--workflow", "ci.yml"): runs((5, HEAD, "success")),
        })
        estado, _ = e.verificar("f", rodar=ex)
        self.assertEqual(estado["passo_concluido"], "ci_branch")
        self.assertEqual(estado["runs"]["ci_branch"], 5)
        self.assertEqual(estado["proximo_passo"], "review")

    def test_ci_vermelho_nao_avanca(self):
        self.preparar(passo_concluido="push", head_sha=HEAD)
        ex = Executor({
            ("git", "rev-parse", "--show-toplevel"): (0, "/repo"),
            ("git", "ls-remote"): (0, f"{HEAD}\trefs/heads/feature/f"),
            ("gh", "run", "list", "--workflow", "ci.yml"): runs((5, HEAD, "failure")),
        })
        estado, _ = e.verificar("f", rodar=ex)
        self.assertEqual(estado["passo_concluido"], "push")
        self.assertEqual(estado["proximo_passo"], "ci_branch")

    def test_divergencia_quando_merge_some(self):
        self.preparar(passo_concluido="ci_dev", head_sha=HEAD, merge_sha=MERGE)
        ex = Executor({
            ("git", "rev-parse", "--show-toplevel"): (0, "/repo"),
            ("git", "ls-remote"): (0, f"{HEAD}\trefs/heads/feature/f"),
        })
        estado, obs = e.verificar("f", rodar=ex)
        self.assertEqual(estado["passo_concluido"], "ci_dev")  # não regride sozinho
        self.assertTrue(any("DIVERGÊNCIA" in o for o in obs), obs)

    def test_sem_estado(self):
        with self.assertRaises(FileNotFoundError):
            e.verificar("inexistente", rodar=Executor({}))

    def test_nada_e_executado_alem_de_consultas(self):
        self.preparar(passo_concluido="push", head_sha=HEAD)
        ex = Executor({("git", "rev-parse", "--show-toplevel"): (0, "/repo")})
        e.verificar("f", rodar=ex)
        escrita_git = {"push", "merge", "commit", "checkout", "reset", "rebase"}
        for comando in ex.chamadas:
            if comando[0] == "git":
                self.assertNotIn(comando[1], escrita_git, comando)
                if comando[1] == "tag":
                    self.assertIn("--contains", comando)  # só leitura de tags
            elif comando[0] == "gh":
                self.assertIn(comando[1:3], (["run", "list"], ["run", "view"]), comando)


class Cli(ComDiretorio):
    def test_fluxo_pela_linha_de_comando(self):
        with mock.patch("sys.stdout"):
            self.assertEqual(e.main(["iniciar", "cli", "--pedido", "x", "--branch", "feature/cli"]), 0)
            self.assertEqual(e.main(["passo", "cli", "planejado"]), 0)
            self.assertEqual(e.main(["passo", "cli", "push", "--sha", HEAD, "--pendencia", "algo"]), 0)
            self.assertEqual(e.main(["pendentes"]), 0)
            self.assertEqual(e.main(["status", "cli"]), 0)
        estado = e.ler("cli")
        self.assertEqual(estado["passo_concluido"], "push")
        self.assertEqual(estado["head_sha"], HEAD)
        self.assertEqual(estado["pendencias"], ["algo"])

    def test_passo_sem_iniciar_falha(self):
        with mock.patch("sys.stderr"), mock.patch("sys.stdout"):
            self.assertEqual(e.main(["passo", "nada", "planejado"]), 1)


if __name__ == "__main__":
    unittest.main()
