---
type: skill
name: Entrega Continua
description: Pipeline ponta a ponta de mudança de código, do pedido ao merge na dev e ao relatório de aprovação para prod, sem paradas manuais e com retomada; anexada pelo roteador, fora do Jev.
skillSlug: entrega-continua
phases: [E, V, C]
trigger: roteador
generated: 2026-12-06
status: filled
---

# Entrega contínua (ponta a ponta)

Fonte: plano 41, seção 12 (`doc_dev/planejamento/41-plano-roteamento-skills-ferramentas-externas.md`).
O roteador anexa esta skill quando o entregável é código (modo `on`) ou quando já
há execução em andamento. Ela **não substitui** a skill escolhida pelo Jev (bug,
teste, planejamento…): é o trilho por onde essa skill entrega.

## Regra de ouro

Do pedido ao merge na `dev`, **nada de parar para pedir validação ao dono**. A única
decisão humana é a aprovação para prod, depois do merge na `dev`. Dúvida técnica vai a
um subagente de pesquisa (general-purpose): adote a opção mais robusta e registre o
motivo em uma linha.

**Proibido em qualquer passo** (os guardrails negam e você não contorna): deploy de
prod, aprovar o environment `prod`, criar/enviar tag `vX.Y.Z`, `gh workflow run`
de `deploy-prod`/`rollback-prod`/`deploy-infra`, apagar dados de produção, contratar
recurso pago, `push --force` em `main`/`dev`. Sem `cargo`/`flutter` local: **o ciclo
de validação é o CI**.

## Estado e retomada

Toda execução tem um slug (kebab-case) e um arquivo de estado. Todos os comandos
partem de `smart-agent-config/` (no Windows, `py -3` no lugar de `python3`):

```bash
X=.claude/hooks/execucao.py
python3 $X iniciar <slug> --pedido "<pedido>" --branch feature/<slug> --especialista "<tipo>" --modelo <modelo> --session-id <sessão>
python3 $X passo <slug> <passo> [--sha <head>] [--merge-sha <sha>] [--run-ci-branch <id>] ...
python3 $X verificar <slug>    # antes de agir numa retomada: confere git/GitHub e avança o que já aconteceu
python3 $X pendentes
python3 $X grupo <slug> <grupo> --especialista "<tipo>" --modelo <modelo>   # entregas de um mesmo subagente
python3 $X retomada <slug> --especialista "<tipo>" --modelo <modelo> --sessao <id>   # 1ª ação do subagente reaberto
```

- **Um slug por branch.** Plano com fatias em branches separadas: um `iniciar` por fatia
  (`<plano>-f1`, `<plano>-f2`…) e o mesmo `grupo` em todas. Um registro só para o plano
  inteiro fica preso na primeira fatia e esconde o andamento das outras.
- Grave o passo **logo depois de concluí-lo e antes de começar o próximo**.
- Numa retomada (mensagem `[continuidade]`, sessão nova, subagente novo): rode
  `pendentes` e `verificar <slug>` e continue do `proximo_passo`. **Nunca** refaça
  push, merge ou espera de deploy já comprovados.
- Subagente aberto por uma retomada automática: a **primeira** ação é `retomada <slug>`
  para cada slug que conduz; sem esse registro a continuidade considera a execução não
  encaminhada e tenta de novo. Quem conduz várias entregas de um plano registra o `grupo`
  ao iniciar, para a retomada abrir um subagente só.
- A fonte da verdade é o git e o GitHub; o arquivo é o índice.

## Pipeline

| # | Passo (`passo`) | O que fazer | Antes de agir (idempotência) |
|---|---|---|---|
| 1 | `planejado` | Plano pela skill indicada (`feature-breakdown`; grande: `plan-restructuring` + PREVC) | plano já existe? |
| 2 | `branch_criada` | `git checkout -b feature/<slug>` (ou `fix/`, `docs/`) a partir da `dev` atualizada | `git ls-remote --heads origin <branch>`; `git rev-parse --verify <branch>` |
| 3 | `implementado` | Código + testes; commits em pt-br, sem autorreferência; comentários em pt-br | `git log dev..HEAD` |
| 4 | `push` (`--sha`) | `git push -u origin <branch>` | `git rev-parse origin/<branch>` = head |
| 5 | `ci_branch` (`--run-ci-branch`) | Esperar o `ci.yml` da branch em background (`gh run watch <id>`) | `gh run list --branch <branch> --commit <sha>` |
| 6 | `review` (`--review-sha --achados-abertos`) | Review do diff com `.context/skills/code-review/SKILL.md` (não a `/code-review` nativa); corrigir os achados verificados e voltar ao passo 4 | review do head atual já feito? |
| 7 | `merge` (`--merge-sha`) | `git checkout dev && git pull --ff-only && git merge --no-ff <branch> && git push origin dev` | `git merge-base --is-ancestor <head> origin/dev` (já mesclado: pule) |
| 8 | `ci_dev` (`--run-ci-dev`) | Esperar o `ci.yml` da `dev` | run do merge ou de um descendente |
| 9 | `deploy_dev` (`--run-deploy-dev`, `--beta-tag`) | Esperar o `deploy-dev.yml` (deploy, smoke, tag `vX.Y.Z-beta.N`) | `execucao.py verificar` registra run, beta e se o deploy implantou |
| 10 | `relatorio` | Relatório final (abaixo); a situação vira `aguardando_dono` | já entregue? |

### CI vermelho (passos 5 e 8)

1. Leia `gh run view <id> --log-failed` (só as linhas relevantes; mascare segredos).
2. Corrija na mesma branch (bug: siga `.context/skills/bug-investigation/SKILL.md`),
   registre `python3 $X passo <slug> push --sha <novo> --tentativa-ci` e volte ao passo 5.
3. **No máximo 3 tentativas.** Na quarta falha o estado vira `bloqueado`: pare a
   tarefa e relate ao dono com o log resumido e mascarado, o que foi tentado e a
   hipótese atual.
4. **Nunca** desligue teste, use `#[ignore]`, baixe cobertura nem pule passo do CI.

### Run cancelado não é falha

O `ci.yml` cancela o run anterior da mesma branch quando chega um push mais novo, e o
`deploy-dev.yml` substitui a beta pendente. `cancelled` não conta como tentativa: vale o
run **verde de um commit descendente** (`git merge-base --is-ancestor <nosso> <dele>`).
Sem descendente verde, `gh run rerun <id>`.

### Smoke da dev reprovado

O `deploy-dev.yml` volta sozinho para o bundle anterior. A correção segue numa
`fix/<slug>` pelo mesmo pipeline e conta como tentativa.

### Deploy da dev sem implantar

Se só ferramental ou docs mudou, o `deploy-dev.yml` fica verde com o job
"Deploy DEV …" `skipped` (o `verificar` grava `deploy_implantou: false`). Não há beta
nova nem nada a levar para prod: diga isso no relatório.

## Relatório final (passo 10)

**Pronto para aprovar prod** exige as quatro condições:

1. CI verde na `dev` para o `merge_sha` ou um descendente;
2. `Deploy → DEV` verde (deploy e smoke) para o mesmo commit;
3. tag `vX.Y.Z-beta.N` que contém o `merge_sha`;
4. code-review do último head sem achados verificados abertos.

O relatório traz: o que mudou (arquivos), SHAs (head e merge), links dos runs de CI e
deploy, a beta, riscos e o que o dono deve testar na dev. Termina com **uma única
pergunta**: aprovar para prod? A tag `vX.Y.Z` é criada só pelo dono, a partir da beta.

Se alguma condição não se aplica (deploy sem implantar), diga qual e por quê. Se
alguma falhou, o relatório é de bloqueio, não de aprovação.
