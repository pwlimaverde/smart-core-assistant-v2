# Plano final: ferramentas coordenadas pelo roteador e Jev

> Data: 2026-12-06
> Status: aprovado para implementação, pendente de confirmação do dono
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
- [ ] todo `.context/skills/*/SKILL.md` tem `name` e `description`;
- [ ] a descrição é de uma linha, não começa com `>` nem com `|` e não está vazia;
- [ ] a descrição das skills elegíveis tem no máximo 400 caracteres (cai para 280 na F8);
- [ ] `skillSlug` ou `name` (formato simples) é igual ao nome da pasta;
- [ ] todo slug citado em `pares_concorrentes`, `skill_para_especialista`, `skills_manuais` e `fase_para_skill` existe;
- [ ] todo especialista do mapa existe em `.context/agents/*.md` (`type: agent`) ou é `general-purpose`;
- [ ] não existem `.claude/skills` nem `.agents/skills`;
- [ ] imprime o payload do Jev (soma das descrições elegíveis) e falha acima de `--teto-payload` (padrão 2.700).

### Criar `smart-agent-config/.claude/hooks/test_validar_skills.py`
unittest com uma biblioteca falsa em diretório temporário e `mock.patch` nos caminhos. Casos:
- [ ] descrição multilinha é reprovada;
- [ ] slug inexistente em par é reprovado;
- [ ] `.claude/skills` presente é reprovado;
- [ ] biblioteca válida passa;
- [ ] o teto de payload é aplicado.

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
- [ ] "problema no prod" não ativa `pr-review`;
- [ ] "revisa o PR 42" ativa `pr-review`;
- [ ] "refatorar o handler" ativa `refactoring`;
- [ ] Jev devolve `general-purpose` com `bug-investigation` → `Bug Fixer`;
- [ ] especialista específico do Jev com confiança ≥ 0,5 é mantido;
- [ ] continuação herda o especialista;
- [ ] continuação com troca de confiança ≥ 0,8 troca o especialista;
- [ ] a regra de autonomia contém o caminho da `code-review`.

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
