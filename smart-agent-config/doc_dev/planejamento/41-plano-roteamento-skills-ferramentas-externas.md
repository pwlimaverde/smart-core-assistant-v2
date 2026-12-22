# Plano final: ferramentas coordenadas pelo roteador e Jev

> Data: 2026-12-06
> Status: em uso na `dev`; marcações conferidas em 2026-12-22
> Fluxo explicado com exemplo: [41-fluxo-coordenacao-roteador-exemplo-feature.md](./41-fluxo-coordenacao-roteador-exemplo-feature.md)
> Slug para a canonização dotcontext (na abertura da F0): `roteamento-skills-ferramentas-externas`

**Como li o pedido:** toda a orquestração passa pelo roteador e pelo Jev. Ele
decide qual skill (procedimento adaptado de cada ferramenta), qual especialista
e qual modelo atuam em cada tarefa. Nenhuma ferramenta externa roda sozinha. A
única exceção são os guardrails de produção, que são travas determinísticas e
não fazem roteamento.

**Fontes lidas** (somente leitura, SHAs fixos):

| Ferramenta | Versão lida | Licença |
|---|---|---|
| Graphify | `v8@da1245e` (0.9.127) | Apache-2.0 |
| ECC | `main@4adeee6` | MIT |
| Hallmark | `main` | MIT |
| Ponytail | `main@ebd8654` | MIT |
| Impeccable | `main@2c8eadf` | Apache-2.0 |
| Matt Pocock skills | `main@3e16bfa` | MIT |
| Cloudflare security-audit-skill | `main@c1c8a8c` | MIT |
| AgentShield | `main@b089130` | não registrada |

---

## 1. Diagnóstico (2026-12-06)

### Como o roteador funciona hoje
- O `.claude/hooks/roteador.py` roda como gancho `UserPromptSubmit`, registrado no `~/.claude/settings.json` do servidor.
- Faz uma chamada ao Jev (`jev-1.13.0`, timeout de 4 s) por mensagem. A política de decisão fica em código (`decidir`).
- Injeta só o caminho da skill e as regras do dono.

### Uso real, em agregado (`decisoes.jsonl`, 227 decisões de 01/10 a 06/12)
- **Jev:** nenhuma falha; latência p50 de 295 ms e p90 de 401 ms.
- **Skills aplicadas:** só 60.

| Skill | Vezes aplicada |
|---|---|
| bug-investigation | 36 |
| plan-restructuring | 18 |
| documentation | 3 |
| code-review | 2 |
| test-rust | 1 |

- **Nunca escolhidas:** api-design, commit-message, feature-breakdown, pr-review, refactoring, security-audit e test-generation.
- **Especialistas no modo `on`:** Devops Specialist em 54% das decisões, general-purpose em 30%.
- **Fase PREVC:** nunca esteve ativa no período.

### Lacunas
1. Skills rasas e genéricas: a `code-review` tem 37 linhas e é obrigatória ao fim de toda tarefa; a `security-audit` tem 35.
2. As proibições de produção existem só como texto.
3. Nenhum job de CI testa os ganchos.
4. O parser de frontmatter não entende descrição em bloco (`>`).
5. Instaladores externos criariam `.claude/skills` e um segundo seletor de skills.
6. Os gatilhos dos pares casam por substring (`pr` casa com `prod`).
7. A regra de autonomia diz "skill code-review", nome que colide com a `/code-review` nativa do Claude Code.

---

## 2. Princípio de coordenação

1. **Uma ferramenta incorporada é uma skill** em `.context/skills/<slug>/`, a fonte única. O Jev escolhe a skill, o `skill_para_especialista` liga a skill ao especialista e o nível define o modelo.
2. **Nada entra na lista nativa de skills.** Proibido `/plugin install`, `npx skills add`, `graphify install`, `npx impeccable install` e qualquer instalador de ferramenta. O validador da F0 detecta e reprova.
3. **Uma chamada ao Jev por mensagem**, sem pergunta nova. Melhora a qualidade das opções (descrições, pares) e a política em `decidir()`.
4. **Nenhum texto novo injetado por mensagem.**
5. **Guardrails são PreToolUse determinísticos**, fora do roteador. Não escolhem nada, só negam ações proibidas de produção.

---

## 3. Ferramentas: o que entra e o que é cortado

Critério de corte: só entra o que tem ganho mensurável nas stacks do projeto.
As stacks são Rust no backend, Python no `ia_engine`, Flutter nos clients e
Docker/infra.

### Entram (só conteúdo, adaptado)

**1. Ponytail**
- **Ganho:** menos código e diff menor; atua no review que é obrigatório ao fim de toda tarefa.
- **Stack:** Rust, Python e Dart.
- **Destino:** checklist em `code-review`; diff mínimo em `refactoring` e `prevc-execution`.
- **Como o Jev roteia:** pela skill `code-review`; a `prevc-execution` pela fase.
- **Aceite:** no máximo 200 linhas, `origem` + LICENSE, nada sempre ligado.

**2. ECC, só conteúdo**
- **Ganho:** checklists de review por stack.
- **Stack:** Rust, Python e Dart.
- **Destino:** seções em `code-review`, ligadas a `doc_dev/padroes_linguagens/`.
- **Como o Jev roteia:** pela skill `code-review`.
- **Aceite:** cada item cita a regra do projeto correspondente.

**3. Matt Pocock, `diagnosing-bugs`**
- **Ganho:** a skill mais usada passa a exigir um ciclo de feedback antes de qualquer hipótese.
- **Stack:** Rust, Python e infra.
- **Destino:** `bug-investigation`.
- **Como o Jev roteia:** pela skill atual, recalibrada na F8.
- **Aceite:** o ciclo só usa CI, `curl` na dev, Loki/Tempo ou replay na dev.

**4. Matt Pocock, `tdd`**
- **Ganho:** vermelho-verde validado pelo CI.
- **Stack:** Rust e Python.
- **Destino:** `test-rust` e `test-generation`.
- **Como o Jev roteia:** pelas skills atuais e pelo par que já existe.
- **Aceite:** o vermelho é demonstrado por um job do CI.

**5. Matt Pocock, `grilling` → autoarguição**
- **Ganho:** menos decisões tomadas em silêncio, sem perguntar ao dono.
- **Stack:** todas.
- **Destino:** `feature-breakdown` e `prevc-planning`.
- **Como o Jev roteia:** pelas skills atuais; a `prevc-planning` pela fase.
- **Aceite:** grep negativo por "pergunte ao usuário".

**6. Cloudflare security-audit-skill**
- **Ganho:** auditoria adversarial com trilha de evidência; cobre tenant, RPC, webhooks, LLM e cadeia de suprimentos.
- **Stack:** Rust, Python e infra.
- **Destino:** substitui `security-audit`, mantendo o slug; inclui `PROJETO.md` e os validadores `.cjs`.
- **Como o Jev roteia:** skill elegível; par com `code-review` usando gatilhos estritos; nível mínimo `dificil`; especialista Security Auditor.
- **Aceite:** `node --test` dos validadores no CI; modo guidance como padrão; saída fora do repositório.

**7. Impeccable, só a auditoria nativa**
- **Ganho:** auditoria de UI Flutter lendo o código-fonte (Material 3, Semantics, P0 a P3).
- **Stack:** Flutter.
- **Destino:** skill nova `ui-flutter-audit`, com `references/` e `NOTICE`.
- **Como o Jev roteia:** skill elegível; par com `code-review`; especialista Frontend Specialist.
- **Aceite:** payload do Jev em até 2.600 caracteres; acerto de pelo menos 80% nos casos de UI.

### Cortadas

- **ECC como plugin, Instincts e GateGuard.** Traria 28 hooks em Node (dois em UserPromptSubmit e oito em Stop) que concorrem com o roteador; também injeta instincts e troca o modelo padrão.
- **AgentShield.** São 268 regras sobre a configuração de agentes, e não as "1.280 regras OWASP" que o guia cita. Não melhora o desenvolvimento das stacks.
- **Hallmark.** Só gera HTML/CSS e precisa de Puppeteer e Chrome; o projeto não tem front-end HTML.
- **Graphify.** Exigiria instalação no servidor e manutenção do grafo. Não lê `.proto` nem `.fbs`, e o hook oficial nega Read e Grep. Ganho não medido; pode ser reavaliado depois da F8.
- **Plugins de Ponytail, Impeccable e Matt Pocock.** Hooks próprios, telemetria, binário baixado e descrições na lista nativa.
- **Detector, modo `live` e `init` do Impeccable.** Só funcionam para web e têm telemetria ligada por padrão.
- **Issue tracker e `to-spec` do Matt Pocock.** O projeto usa `.context/plans` e o dotcontext.
- **`git-guardrails` original do Matt Pocock.** Bloqueia todo `git push`, contrariando a autorização do dono; é substituído pelo guardrail da F2.

---

## 4. Revisão em relação à versão anterior do plano

1. **Removido o par `bug-investigation` × `security-audit`.** O gatilho "vazamento" capturaria "vazamento de memória".
2. **Gatilhos casam por início de palavra** (F1), corrigindo o bug de substring (`pr` × `prod`).
3. **Gatilhos de `code-review` × `security-audit` sem `tenant` e `rls`.** Esses termos aparecem em quase todo pedido.
4. **Removido o par `feature-breakdown` × `plan-restructuring`.** Não há confusão entre os dois no log.
5. **Removida a skill `ops-servidor`.** Está fora das 7 ferramentas. A lacuna (Devops com 54% das delegações) fica para um plano próprio.
6. **Removidos o piloto Graphify e o AgentShield no CI.**
7. **Novo: o especialista segue a skill** quando o Jev devolve `general-purpose`.
8. **Novo (2026-12-06, depois da explicação do fluxo): troca de especialista na continuação.** Na continuação, um especialista indicado pelo Jev com confiança ≥ 0,8 vence a herança, para o pedido explícito de troca funcionar.
9. **Caminho explícito da `code-review`** na regra de autonomia.
10. **Validador aceita os dois formatos de frontmatter** e não normaliza as `dotcontext-*`.
11. **Calibração do Jev por último.**

---

## 5. Ordem de execução

| Fase | Entrega | Tipo |
|---|---|---|
| F0 | Validador de skills, `--check` dos stubs e job `agent-config` no CI | código + CI |
| F1 | Correções de coordenação no roteador | código + configuração |
| F2 | Guardrails de produção (PreToolUse) | código + configuração |
| F3 | `code-review`, `refactoring`, `prevc-execution` (Ponytail + ECC) | conteúdo |
| F4 | `bug-investigation`, `test-rust`, `test-generation` (Matt Pocock) | conteúdo |
| F5 | `security-audit` (Cloudflare) + par + `skill_nivel_minimo` | conteúdo + configuração + código pequeno |
| F6 | Autoarguição em `feature-breakdown` e `prevc-planning` | conteúdo |
| F7 | `ui-flutter-audit` (Impeccable) | conteúdo + configuração |
| F8 | Calibração do Jev: descrições finais e `avaliar_casos.json` | configuração |

Cada fase é uma branch `feature/*` a partir da `dev`, com merge `--no-ff` na
`dev`, commits em pt-br e sem autorreferência. Nenhuma fase compila Rust nem
Flutter.

---

## 6. F0: fundação de validação

**Branch:** `feature/roteador-validacao-skills`.

### Criar `smart-agent-config/.claude/hooks/validar_skills.py`
Só biblioteca padrão; reutiliza `_frontmatter`, `DIR_SKILLS` e `ARQ_CONFIG` do `roteador.py`. Verifica:
- [x] todo `.context/skills/*/SKILL.md` tem `name` e `description`;
  *Conferido em 22/12: `validar_skills.py`; roda na CI (job `agent-config`); `test_sem_descricao_reprovada`.*
- [x] a descrição é de uma linha, não começa com `>` nem com `|` e não está vazia;
  *Conferido em 22/12: `validar_skills.py`; roda na CI (job `agent-config`); `test_descricao_em_bloco_reprovada`.*
- [ ] a descrição das skills elegíveis tem no máximo 400 caracteres (cai para 280 na F8);
  *Em 22/12: aberto: duas descrições passam de 400 (plan-restructuring 722, test-rust 530); o script avisa e trunca, não reprova.*
- [x] `skillSlug` ou `name` (formato simples) é igual ao nome da pasta;
  *Conferido em 22/12: `validar_skills.py`; roda na CI (job `agent-config`); `test_slug_diferente_da_pasta_reprovado`.*
- [x] todo slug citado em `pares_concorrentes`, `skill_para_especialista`, `skills_manuais` e `fase_para_skill` existe;
  *Conferido em 22/12: `validar_skills.py`; roda na CI (job `agent-config`); `test_slug_inexistente_em_manuais_e_fase_reprovado`.*
- [x] todo especialista do mapa existe em `.context/agents/*.md` (`type: agent`) ou é `general-purpose`;
  *Conferido em 22/12: `validar_skills.py`; roda na CI (job `agent-config`); `test_especialista_inexistente_reprovado`.*
- [x] não existem `.claude/skills` nem `.agents/skills`;
  *Conferido em 22/12: `validar_skills.py`; roda na CI (job `agent-config`); `test_copia_da_biblioteca_reprovada`.*
- [x] imprime o payload do Jev (soma das descrições elegíveis) e falha acima de `--teto-payload` (padrão 2.700).
  *Conferido em 22/12: `validar_skills.py`; roda na CI (job `agent-config`); hoje 2.661 de 2.700.*

### Criar `smart-agent-config/.claude/hooks/test_validar_skills.py`
unittest com uma biblioteca falsa em diretório temporário e `mock.patch` nos caminhos. Casos:
- [x] descrição multilinha é reprovada;
  *Conferido em 22/12: `test_descricao_em_bloco_reprovada`.*
- [x] slug inexistente em par é reprovado;
  *Conferido em 22/12: `test_slug_inexistente_em_par_reprovado`.*
- [x] `.claude/skills` presente é reprovado;
  *Conferido em 22/12: `test_copia_da_biblioteca_reprovada`.*
- [x] biblioteca válida passa;
  *Conferido em 22/12: `test_biblioteca_valida_passa`.*
- [x] o teto de payload é aplicado.
  *Conferido em 22/12: `test_teto_de_payload`.*

### Alterar `smart-agent-config/.claude/hooks/gerar_stubs_skills.py`
Novo modo `--check`: compara o que geraria com `.claude/commands/` e sai com 1 se houver diferença ou stub órfão, sem escrever nada.

### Alterar `.github/workflows/ci.yml` (job novo)

```yaml
  # Ferramental do agente (roteador, seletor de skills, guardrails): só biblioteca padrão.
  agent-config:
    name: Agente — roteador, skills e guardrails
    runs-on: ubuntu-latest
    defaults:
      run:
        working-directory: smart-agent-config
    steps:
      - uses: actions/checkout@v5
      - name: Testes dos ganchos (unittest)
        run: python3 -m unittest discover -s .claude/hooks -p 'test_*.py' -v
      - name: Validação da biblioteca de skills
        run: python3 .claude/hooks/validar_skills.py
      - name: Stubs de comando em sincronia
        run: python3 .claude/hooks/gerar_stubs_skills.py --check
```

### Alterar a documentação
- **`.context/docs/tooling.md`:** documentar o validador, o `--check` e o job.
- **`.context/skills/README.md`:** citar o validador e os comandos `python3` e `py -3`.
- **`test_contexto_roteador.py`:** atualizar a docstring, que hoje diz que o CI não roda.

### Aceite e validação
- Job `agent-config` verde.
- Payload ≤ 2.661 caracteres e 25 skills no catálogo.
- Review com `.context/skills/code-review/SKILL.md`.
- Observabilidade: sem efeito em runtime; **sem evento de auditoria** (é ferramental).

---

## 7. F1: correções de coordenação no roteador

**Branch:** `feature/roteador-coordenacao`.

### Alterar `.claude/hooks/roteador.py`

**`_resolver_par`:** o gatilho passa a casar por palavra.
- Gatilho de até 3 letras (por exemplo `pr`) exige a palavra inteira: `(?<!\w)pr(?!\w)`.
- Gatilho mais longo vale como prefixo: `(?<!\w)refator`.

**`decidir`, especialista:**
1. Na continuação, se o Jev indicar outro especialista com confiança ≥ 0,8, ele vence a herança.
2. Se o resultado for `general-purpose`, houver skill e o `skill_para_especialista` tiver essa skill, usar o mapeamento.
3. Registrar `especialista_motivo` com um destes valores: `continuacao`, `jev`, `skill` ou `fallback`.

**`REGRA_AUTONOMIA`:** citar `.context/skills/code-review/SKILL.md` e deixar claro que não é a `/code-review` nativa.

### Alterar `.claude/roteador.config.json`
Chave nova `limiares.troca_especialista_continuacao: 0.8`.

### Criar `.claude/hooks/test_decidir_roteador.py`
Testes puros, sem Jev:
- [x] "problema no prod" não ativa `pr-review`;
  *Conferido em 22/12: `test_pr_nao_casa_com_prod_nem_problema`.*
- [x] "revisa o PR 42" ativa `pr-review`;
  *Conferido em 22/12: `test_pr_como_palavra_ativa_pr_review`.*
- [x] "refatorar o handler" ativa `refactoring`;
  *Conferido em 22/12: `test_prefixo_longo_no_inicio_da_palavra`.*
- [x] Jev devolve `general-purpose` com `bug-investigation` → `Bug Fixer`;
  *Conferido em 22/12: `test_general_purpose_segue_a_skill`.*
- [x] especialista específico do Jev com confiança ≥ 0,5 é mantido;
  *Conferido em 22/12: `test_jev_especifico_e_mantido`.*
- [x] continuação herda o especialista;
  *Conferido em 22/12: `test_continuacao_herda`.*
- [x] continuação com troca de confiança ≥ 0,8 troca o especialista;
  *Conferido em 22/12: `test_continuacao_troca_com_confianca_alta`.*
- [x] a regra de autonomia contém o caminho da `code-review`.
  *Conferido em 22/12: `test_regra_autonomia_cita_o_caminho_da_code_review`.*

### Validação
- Job `agent-config` verde.
- `avaliar_roteador.py` em modo seco, uma vez (cerca de 30 chamadas ao Jev), sem regressão.

---

## 8. Fases F2 a F8

**F2 — Guardrails**
- Criar `.claude/hooks/guardrails.py` e `test_guardrails.py`.
- Registrar em `hooks.PreToolUse` no `.claude/settings.json` do projeto, com os matchers `Bash`, `mcp__dotcontext__sync` e `mcp__github__.*`.
- **Nega:**
  - `git tag vX.Y.Z` sem sufixo e o push dessa tag;
  - `gh workflow run deploy-prod|rollback-prod|deploy-infra`;
  - aprovação de `pending_deployments` do `prod`;
  - `git push --force|-f` em `main` ou `dev`;
  - `down -v` em `smart-core-v2-prod` e `docker volume rm` de volume da prod;
  - `DROP DATABASE` ou `dropdb` contra a prod;
  - `sync exportContext|exportAgents` sem `skipSkills: true`.
- **Permite:** push comum, tags `-beta` e `-rc` e `docker system prune`.
- Falha aberta (fail-open) e log mascarado em `.claude/roteador/guardrails.jsonl`.
- **Validação:** CI, mais `echo '<json>' | python3 guardrails.py`, que não executa nada.
- **Aceite:** 100% da tabela de casos passa e o gancho roda em menos de 50 ms.

**F3 — `code-review`, `refactoring`, `prevc-execution`**
- Checklist Ponytail: correto → seguro → aguenta carga → testado → rápido → enxuto; "sem caso concreto, sem achado".
- Seções Rust, Python e Dart (ECC × `doc_dev/padroes_linguagens`).
- Escada de diff mínimo que respeita as fronteiras (`data_*` por RPC).
- Nunca cortar `tenant_id`/RLS, `secrecy`, `tracing` e `audit_log`.
- Marcador `atalho: <limite>, <quando evoluir>`.
- **Validação:** CI (`validar_skills`).

**F4 — `bug-investigation`, `test-rust`, `test-generation`**
- Ciclo de feedback em ordem: teste vermelho no CI → `curl` na dev → Loki/Tempo por `trace_id` → replay mascarado na dev → `git bisect` pelo CI.
- Mascaramento obrigatório.
- **Validação:** CI, mais grep negativo por `cargo (build|test)` fora de contexto de CI.

**F5 — `security-audit` da Cloudflare**
- Vendorizar o SHA `c1c8a8c` com `LICENSE` e `origem`.
- `PROJETO.md` com as fronteiras do projeto: RLS e `tenant_id`, `data_*` via RPC, webhook do Evolution e `provider_edge`, `transport::bus`, presign do R2, `ia_engine`/prompt injection, JWT, cadeia CI→GHCR e Caddy.
- Saída em `~/security-audit-skill/<repo>/run-N`.
- Sem sandbox, o que exigiria execução vira `needs_validation`; proibido sondar a prod.
- Par com `code-review` usando os gatilhos `segurança, vulnerab, pentest, owasp, exploit, ataque, auditoria de segurança`.
- `skill_nivel_minimo: {"security-audit": "dificil"}` só no modo `on`, registrado como `escalada="skill"`, com teste.
- `node --test` dos `.cjs` no job `agent-config`.

**F6 — Autoarguição**
- Árvore de decisões em rodadas. Cada pergunta vai a um subagente de pesquisa, que adota a resposta recomendada e registra uma linha de motivo. Nunca pergunta ao dono.
- **Validação:** CI, mais grep negativo.

**F7 — `ui-flutter-audit`**
- Material 3, `Semantics`, escala de texto, alvos de toque, tema, gRPC-Web, P0 a P3.
- Lê `doc_dev/modelagem_frontend/` e inclui o `NOTICE`.
- Par com `code-review` usando os gatilhos `flutter, widget, tela, layout, acessibilidade, semantics`.
- Especialista Frontend Specialist.
- O `flutter analyze` fica no CI.

**F8 — Calibração do Jev**
- Descrições em pt-br, uma linha, até 280 caracteres, com "não use para…" nos pares.
- Teto de payload de 2.600 caracteres.
- `avaliar_casos.json` com pelo menos 3 casos por skill elegível, incluindo os 10 casos de bug barrados.
- **Aceite:**
  - acerto de skill ≥ 80%;
  - nenhuma regressão de nível;
  - p90 do Jev ≤ 500 ms;
  - limiares mexidos só se a matriz justificar.

---

## 9. Riscos residuais e reversão

- **Reversão.** Cada fase é um único merge `--no-ff`: `git revert -m 1 <merge>`. O roteador inteiro tem o interruptor `roteador.py --cli off`. A F2 também pode ser revertida removendo o bloco `hooks` do settings do projeto. O guardrail não terá interruptor por arquivo.
- **Jev.** Continua uma chamada por mensagem, com payload igual ou menor. Custo extra só na calibração (cerca de 50 chamadas).
- **Contexto.** Nada novo por mensagem. Uma skill carregada pode ficar maior (`security-audit` com cerca de 5,5 mil tokens), mas só quando o Jev a escolhe.
- **Falso positivo do guardrail.** Mitigado pela tabela de testes, pelo motivo claro no `deny` e pela reversão por commit.
- **Portabilidade.** O hook do settings do projeto usa `python3`. No Windows local pode ser preciso `py -3`.
- **Fontes.** Ficam fixas por SHA e só mudam por PR deliberado.
- **Licenças.** Apache-2.0 exige `NOTICE` e registro das alterações; MIT exige manter o copyright.

---

## 10. Decisões tomadas

1. **Ferramenta = skill escolhida pelo Jev:** garante um único coordenador.
2. **Guardrails como única exceção fora do roteador:** segurança de produção precisa ser determinística.
3. **Graphify cortado:** ganho não medido, sem `.proto`/`.fbs`, e o hook conflita com Read e Grep.
4. **AgentShield cortado:** não melhora o desenvolvimento das stacks.
5. **Hallmark cortado:** não existe front-end HTML.
6. **`ops-servidor` fora deste plano:** está fora das 7 ferramentas; vai para um plano próprio.
7. **Par `bug-investigation` × `security-audit` removido:** gatilho ambíguo que prejudicaria a skill mais usada.
8. **Gatilhos por palavra:** corrigem o bug de substring que já existe.
9. **Especialista segue a skill quando o Jev devolve `general-purpose`:** liga a ferramenta ao especialista certo.
10. **Troca de especialista na continuação com confiança ≥ 0,8:** o pedido explícito de troca não pode ser ignorado.
11. **Caminho explícito da `code-review`:** elimina a colisão com a `/code-review` nativa.
12. **Validador aceita dois formatos:** o dotcontext regeraria as `dotcontext-*`.
13. **Calibração por último:** as descrições só ficam finais depois do conteúdo.
14. **Slug `security-audit` mantido:** preserva configuração, stubs e histórico.
15. **Marcador `atalho:` em pt-br:** regra de comentários do projeto.
16. **Canonização dotcontext na abertura da F0:** a etapa de planejamento não editava arquivos.

---

## 11. O que não foi verificado

- Autoria e prêmio citados no guia: o "hackathon" do ECC e o autor do Hallmark.
- Benchmarks de Ponytail e Graphify: conferidos só como afirmações dos READMEs, não reproduzidos.
- Texto completo de `tdd`, `codebase-design` e `improve-codebase-architecture` (Matt Pocock) e das regras do ECC por stack: fica para F3 e F4.
- Registro dos ganchos na máquina local (Windows) e se o `python3` existe lá.
- Python do runner do GitHub: a sintaxe `str | None` exige 3.10 ou mais; confirmar no primeiro run da F0.
- Mensagens do `decisoes.jsonl`: analisadas só em agregado.

---

## 12. Execução ponta a ponta e retomada

> Acrescentado em 2026-12-06, por diretriz do dono: "a coordenação precisa ser
> de ponta a ponta; o único teste que farei é após o merge na dev para aprovar
> para prod; precisa retomar em caso de parada (ex.: limite de uso)".

**Como li a diretriz:** cada feature corre do pedido até o merge na `dev`, o
deploy da dev e o smoke, sem nenhuma validação manual no meio. A única decisão
humana é aprovar a ida para prod. Se a sessão parar (limite de uso, erro de
API, reinício), ela retoma do último passo concluído.

Marcações usadas nesta seção:
- **[hoje]**: já existe, conferido no código em 2026-12-06;
- **[a implementar]**: só existe neste plano.

### 12.1 O que já existe [hoje]

**Continuidade da sessão** (`.claude/hooks/continuidade.py`, ver `.context/docs/tooling.md`, seção "Continuidade após limite de uso"):
- **Detecção:** o gancho `StopFailure` com erro `rate_limit` ou `server_error` marca a sessão como parada e calcula o horário de retomada a partir do `resetsAt` ou do texto "resets …". Sem horário, usa backoff.
- **Agendador:** o `roteador-continuidade.timer` (systemd na VPS, a cada 15 min) roda `continuidade.py --verificar`. Quando chega a hora, executa `claude -p --resume <sessão>`, com `--fork-session` se a sessão estiver viva, passando a instrução `[continuidade] … Continue a tarefa pendente de onde parou, sem refazer o que já foi concluído … confira o estado real (git status, arquivos, tarefas e subagentes); subagentes parados por limite devem ser retomados com SendMessage`.
- **Limites:** até 6 tentativas, teto de 30 h e timeout de 4 h por retomada. Na VPS a retomada roda com `ROTEADOR_CONTINUIDADE_PERMISSAO=bypassPermissions`, ou seja, **sem humano para aprovar comandos**.
- **Estado:** `~/.claude/roteador-continuidade/estado.json`, `log.jsonl` e `status.txt`.

**O roteador** [hoje]:
- Uma mensagem de continuação herda nível, especialista e skill da última decisão da mesma sessão, dentro de uma janela de 120 min (`janela_tarefa_anterior_min`).
- Não trata a marca `[continuidade]` de forma especial: chama o Jev de novo.

**CI e deploy** [hoje]:
- `ci.yml` roda em push de qualquer branch, com `concurrency: cancel-in-progress: true` por ref. **Um push mais novo na mesma branch cancela o CI do commit anterior.** Isso aconteceu em 2026-12-06: o CI do merge `e7c93312` foi cancelado pelo merge seguinte, `3ef81a67`.
- `deploy-dev.yml` roda em push na `dev`, faz o deploy e o smoke, e só então cria a tag `vX.Y.Z-beta.N`. Se o smoke reprovar, volta sozinho para o bundle anterior. Um push novo substitui a beta **pendente** anterior.

**O que falta:**
- **Estado da tarefa.** A retomada [hoje] reabre a *conversa*, mas não existe registro da *tarefa*: branch, SHA, passo concluído, run do CI, tentativas. Se a conversa for compactada, bifurcada ou perdida, o agente tem de reconstruir tudo pelo histórico.
- **Idempotência.** Nada impede refazer um push, um merge ou uma espera de deploy que já aconteceram.
- **Retomada no modo `on`.** A mensagem `[continuidade]` passa pelo Jev como se fosse um pedido novo. Depois da janela de 120 min, a herança se perde e o roteador pode mandar abrir **outro** subagente em vez de retomar o que existia.
- **Guardrails.** As retomadas rodam com `bypassPermissions`, então hoje a única barreira contra uma ação de prod é o texto das regras.

### 12.2 Pipeline sem paradas manuais

| # | Passo | Quem executa | Verificação de idempotência antes de agir | Estado gravado depois |
|---|---|---|---|---|
| 0 | Pedido recebido, roteamento | gancho + Jev [hoje]; sessão principal delega [hoje] | — | `decisoes.jsonl` [hoje]; cria `execucao/<slug>.json` [a implementar] |
| 1 | Planejamento (`feature-breakdown`; plano grande: `plan-restructuring` + `workflow-init` PREVC) | subagente | plano já existe em `.context/plans/<slug>.md`? | `passo=planejado`, fase PREVC |
| 2 | Branch `feature/<slug>` a partir da `dev` | subagente | `git ls-remote --heads origin feature/<slug>` e `git rev-parse --verify` | `branch`, `base_sha` |
| 3 | Implementação + commits | subagente | `git log dev..HEAD` (commits já feitos não se refazem) | `head_sha`, `passo=implementado` |
| 4 | Push da branch | subagente | `git rev-parse origin/feature/<slug>` igual a `head_sha` | `passo=push` |
| 5 | CI da branch (aguardar) | subagente | `gh run list --branch feature/<slug> --workflow ci.yml --commit <sha>`; se `cancelled`, procurar run de commit descendente; se não houver, `gh run rerun` | `run_ci`, conclusão |
| 5a | CI vermelho: correção automática | subagente (`bug-investigation`) | conta `tentativas_ci` | `tentativas_ci+1`; **no máximo 3**, depois para em `bloqueado` |
| 6 | Code-review (`.context/skills/code-review/SKILL.md`) e correção dos achados verificados (volta ao 4 e 5) | subagente | review do `head_sha` atual já registrado? | `review={sha, achados_abertos}` |
| 7 | Merge `--no-ff` na `dev` e push | subagente | `git merge-base --is-ancestor <head_sha> origin/dev` (já mesclado: pula) | `merge_sha`, `passo=merge` |
| 8 | CI da `dev` | subagente | run do `merge_sha`; se `cancelled`, aceitar o run verde de um commit descendente (`git merge-base --is-ancestor merge_sha <sha_do_run>`) | `run_ci_dev` |
| 9 | Deploy dev + smoke + tag beta | GitHub Actions; subagente só observa | `gh run list --workflow deploy-dev.yml` do `merge_sha` ou de um descendente; `git tag --contains <merge_sha> 'v*-beta.*'` | `run_deploy_dev`, `beta_tag` |
| 10 | Relatório final com a **única pergunta**: aprovar para prod? | sessão principal (repassa o relatório do subagente) | `passo=relatorio` já gravado? | `passo=relatorio`, `situacao=aguardando_dono` |

**Pronto para aprovar prod** exige as quatro condições ao mesmo tempo:
1. CI verde na `dev` para o `merge_sha` ou um descendente dele;
2. `Deploy → DEV` verde (deploy e smoke) para o mesmo commit;
3. tag `vX.Y.Z-beta.N` que contém o `merge_sha`;
4. code-review do último `head_sha` sem achados verificados abertos.

O relatório traz: o que mudou, os SHAs, os links dos runs, a beta, os riscos e o que o dono deve testar na dev. A criação da tag `vX.Y.Z` continua sendo exclusiva do dono.

**Divisão de papéis:**
- A **sessão principal** só coordena: delega, acompanha por `SendMessage` e entrega o relatório.
- O **subagente** executa do passo 1 ao 9.
- Etapas longas (esperar o CI e o deploy) rodam em background (`gh run watch` com `run_in_background`), para não segurar o turno.

### 12.3 Estado persistente da tarefa [a implementar]

**Onde:** `smart-agent-config/.claude/roteador/execucao/<slug>.json`.
- A pasta já é ignorada pelo git, como o resto de `.claude/roteador/`.
- É local à máquina, que é a mesma onde a retomada roda (`--resume`).
- A versão do plano continua em `.context/plans/` e no PREVC (`status.yaml`), que é o artefato versionado.
- **Não** gravar campos próprios no `status.yaml`: ele pertence ao MCP dotcontext, que reescreve o arquivo.

**Formato** (JSON, gravação atômica: arquivo temporário + `os.replace`):

```json
{
  "slug": "provider-edge-metrica-recusas",
  "pedido": "<mascarado, até 400 caracteres>",
  "session_id": "…",
  "subagente": {"tipo": "Backend Specialist", "id": "…", "modelo": "opus"},
  "fase_prevc": "E",
  "branch": "feature/provider-edge-metrica-recusas",
  "base_sha": "…", "head_sha": "…", "merge_sha": null,
  "passo_concluido": "push",
  "proximo_passo": "ci_branch",
  "tentativas_ci": 1,
  "runs": {"ci_branch": 0, "ci_dev": 0, "deploy_dev": 0},
  "beta_tag": null,
  "review": {"sha": null, "achados_abertos": null},
  "pendencias": ["…"],
  "situacao": "em_andamento",
  "atualizado_em": "2026-12-06T21:30:00+00:00"
}
```

Valores de `situacao`: `em_andamento`, `bloqueado`, `aguardando_dono` e `concluido`.

**Quem grava:** um CLI só com biblioteca padrão, `.claude/hooks/execucao.py`:
- `iniciar <slug>`;
- `passo <slug> <passo> [--sha … --run …]`;
- `status [<slug>]`;
- `pendentes`;
- `verificar <slug>`, que confere o estado contra o git e o GitHub e corrige o arquivo se ele estiver atrasado.

O subagente chama o CLI **logo depois de concluir cada passo e antes de começar o próximo**. O log de cada mudança vai para `execucao/log.jsonl`, mascarado com o `mascarar()` do roteador.

**Fonte da verdade:** o git e o GitHub. O arquivo é um índice para retomar rápido; se divergir, o `verificar` reconcilia pela fonte externa.

### 12.4 Procedimento de retomada [a implementar sobre o que existe hoje]

1. **Disparo.**
   - [hoje] O timer reabre a sessão com `[continuidade]`.
   - [a implementar] Sessão nova ou reinício: o `SessionStart` do `continuidade.py`, que já injeta avisos, passa a listar também as execuções `em_andamento` (`execucao.py pendentes`).
2. **Roteador.** [a implementar] Uma mensagem que começa com `[continuidade]` **não chama o Jev**. O roteador recupera a última decisão da sessão sem limite de janela e injeta "é retomada: continue o subagente existente com SendMessage; leia `execucao/<slug>.json` e rode `execucao.py verificar <slug>` antes de agir".
   - Só a janela de 120 min **não basta**, porque um limite de uso costuma durar horas.
3. **Reconstrução.** O coordenador lê o estado. O subagente roda `verificar`, que consulta:
   - `git fetch`;
   - a existência da branch remota;
   - `git merge-base --is-ancestor`;
   - `gh run list`;
   - `git tag --contains`.
   Com isso ajusta `passo_concluido`.
4. **Continuação.** Segue do `proximo_passo`. Nenhum passo com efeito externo (push, merge, rerun, criação de branch) roda sem a verificação da tabela 12.2.
5. **Subagente perdido.** Se o subagente original não responde ao `SendMessage`, o coordenador abre um novo com o mesmo especialista e modelo, passando o arquivo de estado. O passo seguinte é idempotente, então não há duplicação.

**`send_later` / tarefa agendada:** **não adotado.** O timer do systemd [hoje] já sobrevive ao fim da sessão, não gasta API para verificar e tem trava contra execução dupla. Um segundo mecanismo de retomada criaria dois retomadores na mesma conversa, e duas escritas no mesmo transcript perdem mensagens (ver `tooling.md`). O caminho é reforçar o que existe.

### 12.5 Proteções que continuam valendo

- **Proibido, mesmo na execução contínua:** deploy de prod, aprovação do environment `prod`, criação de tag `vX.Y.Z`, apagar dados de produção e contratar recurso pago.
- **Os guardrails (F2) são pré-requisito do modo contínuo.** As retomadas já rodam sem humano e com `bypassPermissions`, então só texto não basta. O guardrail nega o comando antes de executar, de forma determinística.
- **Limite de 3 tentativas de correção de CI** por feature. Na quarta falha:
  - `situacao=bloqueado`;
  - relatório ao dono com `gh run view <id> --log-failed` resumido (as últimas linhas relevantes, mascaradas), o que foi tentado e a hipótese atual;
  - **nunca** desabilitar teste, marcar `#[ignore]`, baixar a cobertura nem pular passo do CI para ficar verde.
- **Run cancelado não é falha.** Aplicar a regra do descendente (12.2, passos 5 e 8); não conta como tentativa.
- **Smoke da dev reprovado:** o deploy já faz rollback sozinho. A correção segue numa `fix/<slug>` pelo mesmo pipeline (conta como tentativa).
- **Validação só pelo CI:** nada de `cargo` nem `flutter` local como ciclo de feedback.

### 12.6 Ordem mínima de implementação

Esta ordem **substitui a ordem da seção 5** para chegar ao modo contínuo. As fases de conteúdo (F3 a F8) seguem depois.

| Fase | Entrega | Tipo | Validação sem compilar |
|---|---|---|---|
| **E1 — Estado e retomada** | F0 completa (validador + job `agent-config` no CI); `.claude/hooks/execucao.py` + `test_execucao.py`; tratamento de `[continuidade]` no `roteador.py` (sem Jev, herança sem janela) + teste; `continuidade.py` listando execuções pendentes no `SessionStart` + teste | código + CI | job `agent-config` (unittest, biblioteca padrão; o `gh` e o git simulados com `unittest.mock`) |
| **E2 — Guardrails (F2)** | `guardrails.py` + `test_guardrails.py` + registro no `.claude/settings.json` do projeto | código + configuração | CI + `echo '<json>' \| python3 guardrails.py` (não executa nada) |
| **E3 — Ciclo automático** | skill `entrega-continua` (o pipeline 12.2, o limite de 3 tentativas, a regra do descendente, o relatório final), fora do Jev (prefixo `entrega-` em `skills_fora_do_jev_prefixos`); o roteador acrescenta o caminho dela quando o entregável **não** é texto; a F1 (correções de coordenação) vem junto | código + conteúdo + configuração | CI + **uma feature real pequena** passando pelo pipeline até o relatório |

- **Mudança na ordem sugerida** (estado → CI → guardrails): os guardrails passaram para antes do ciclo automático. Motivo: as retomadas já rodam hoje com `bypassPermissions`, e o ciclo automático aumenta o tempo sem humano.
- **Critério de ativação do modo contínuo:** E1 e E2 no ar, mais uma feature real concluída pelo pipeline com o relatório "pronto para aprovar prod".
