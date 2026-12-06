# Fluxo de coordenação: "quero desenvolver uma feature"

> Data: 2026-12-06
> Status: aprovado para implementação, pendente de confirmação do dono
> Plano relacionado: [41-plano-roteamento-skills-ferramentas-externas.md](./41-plano-roteamento-skills-ferramentas-externas.md)

Este documento percorre um pedido de feature de ponta a ponta e diz, em cada
etapa, **quem decide** e **quem executa**. Cada etapa é marcada:

- **[hoje]**: já funciona no repositório, conferido no código em 2026-12-06;
- **[plano]**: só existe no plano 41 e entra na fase indicada.

## Exemplo usado

> "Quero que o `provider_edge` conte as recusas por corpo acima do limite,
> separadas por ambiente, e exponha isso nas métricas."

A feature é **hipotética**. Os nomes abaixo existem no repositório:

- `server/apps/provider_edge/src/main.rs`: app do intermediário de webhooks.
  - Lê `PROVIDER_EDGE_DESTINOS` e `PROVIDER_EDGE_PORT`.
  - Tem `fn registrar_recusa_do_corpo(...)`.
  - Tem o teste `corpo_acima_do_limite_responde_413_sem_repassar`.
- `.github/workflows/ci.yml`: job "Rust — lint e testes", com `cargo fmt --check`, `cargo clippy` e `cargo test`.
- `.github/workflows/deploy-dev.yml`: roda em push na `dev`. O filtro `server/**` reconstrói a imagem do servidor.
- `.github/workflows/deploy-infra.yml`: roda em push na `main`. Os caminhos `server/apps/provider_edge/**` alimentam o build `build-provider-edge`, e a implantação passa pelo environment `prod`, com aprovação do dono.
- `docker/evolution/compose.yml`: onde o `provider_edge` roda, na stack compartilhada do Evolution.

O exemplo é útil porque mostra um caso real: o `provider_edge` **não** entra em
produção pelo deploy da dev, e sim pela infraestrutura compartilhada.

---

## Visão geral

```
Usuário digita o pedido
   │
   ▼
[1] Gancho UserPromptSubmit: roteador.py ──► Jev (uma chamada HTTP)
   │        decide: nível/modelo, especialista, skill, risco, continuação, entregável
   │        injeta: decisão + caminho da skill + regras (coordenador e autonomia)
   ▼
[2] Sessão principal: SÓ coordena ──► Agent(especialista, model)
   ▼
[3] Subagente: lê .context/skills/<skill>/SKILL.md e executa
   │        branch feature/* ─► commits ─► push ─► CI ─► review ─► merge --no-ff na dev
   │        [4] guardrails (PreToolUse) vigiando cada comando  [plano F2]
   ▼
[5] dev: deploy automático (beta) ─► smoke ─► rollback automático se falhar
   ▼
[6] prod: só por tag vX.Y.Z criada pelo dono + aprovação humana no environment prod
```

---

## Etapa 1: entrada no roteador

**Quem decide:** `smart-agent-config/.claude/hooks/roteador.py` (gancho
`UserPromptSubmit`, registrado no `~/.claude/settings.json` do servidor) junto com o Jev.

1. **Atalhos [hoje].** O gancho lê o modo em `.claude/roteador/modo` (hoje `on`) e os atalhos:
   - `#rapido`, `#padrao`, `#profundo` forçam o nível;
   - `$skill` força uma skill;
   - `/comando` usa o stub da skill;
   - `>>` pula o roteador.
2. **Fase PREVC [hoje].** O gancho verifica se há fase ativa em `.context/workflow/status.yaml`.
   - Com fase ativa, a skill vem de `fase_para_skill` (P→`prevc-planning`, R→`prevc-review`, E→`prevc-execution`, V→`prevc-validation`, C→`prevc-confirmation`) e o Jev nem é perguntado sobre skill.
   - Hoje o arquivo marca `current_phase: C` já concluída, então não há fase ativa.
3. **Uma única chamada ao Jev [hoje]**, com a mensagem mascarada (sem segredos, IP ou e-mail) e a descrição do projeto. As perguntas:
   - **nível** (`simples` → haiku, `rotina` → sonnet, `dificil` → opus);
   - **especialista** (lista de `.context/agents/*.md`);
   - **skill** (13 elegíveis hoje);
   - **risco** (sobe um nível se > 0,7);
   - **continuação** da tarefa anterior;
   - **entregável em texto** ou em código.
4. **Política em código [hoje]** (`decidir()`):
   - risco alto ou confiança baixa sobem o nível;
   - continuação herda skill, nível e especialista;
   - pares concorrentes desempatam skills parecidas.

**No exemplo**, o resultado esperado é nível `dificil` (risco: código que já
funciona e infra compartilhada), modelo `opus`, especialista **Backend
Specialist** e skill **`feature-breakdown`**.

- **[hoje]** Se o Jev disser `general-purpose`, fica `general-purpose`.
- **[plano F1]** Com skill escolhida, o especialista passa a vir de `skill_para_especialista`. Para `feature-breakdown` isso é o Architect Specialist, que planeja; a execução depois vai ao Backend Specialist.

**O que é injetado [hoje]:** um bloco curto com nível, modelo, especialista,
skill e o caminho `.context/skills/<skill>/SKILL.md`, mais a regra do
coordenador e a regra de autonomia do dono. O conteúdo da skill **não** é
injetado; quem lê é o subagente.

**Registro [hoje]:** uma linha em `.claude/roteador/decisoes.jsonl` (mensagem
mascarada) e a linha de status
`[VPS] roteador: difícil … → <especialista> (Opus) · skill: …`.

## Etapa 2: a sessão principal só coordena

**Quem decide:** a regra `REGRA_COORDENADOR` [hoje]. A sessão principal não
lê, não edita, não pesquisa e não responde: abre um subagente (`Agent`) com o
especialista e o `model` indicados e repassa:

- a mensagem **literal** (sem atalhos);
- o caminho da skill;
- o contexto: gitflow, sem compilar na máquina local, comentários em pt-br, commits sem autorreferência e a regra de autonomia.

Depois só acompanha (`SendMessage`) e devolve o resultado ao usuário.

**Continuação [hoje]:** mensagens como "pode seguir" ou "commita" herdam a
tarefa, e a sessão continua o mesmo subagente com `SendMessage`.

## Etapa 3: o subagente executa a skill

**Quem executa:** o especialista, seguindo a skill indicada.

1. **Planejamento** (`feature-breakdown` [hoje]; reforçada na **[plano F6]**):
   - quebra a feature em tarefas: onde contar, como expor a métrica, testes, observabilidade;
   - **[plano F6] autoarguição:** cada decisão em aberto vai a um subagente de pesquisa, que adota a opção mais robusta e registra o motivo. Nada é perguntado ao dono.
   - Para planos grandes entra a `plan-restructuring` [hoje]: cria `.context/plans/<slug>/` e canoniza no dotcontext (PREVC).
2. **Execução** (`prevc-execution` quando há workflow ativo [hoje]; **[plano F3]** com disciplina de diff mínimo):
   - reaproveitar o que já existe no `provider_edge` e no crate `observability` antes de criar algo novo;
   - nunca cortar validação, segurança, `tracing` nem sanitização;
   - atalho deliberado marcado com `// atalho: <limite>, <quando evoluir>`.
3. **Branch e commits [hoje]:**
   - `git checkout -b feature/provider-edge-metrica-recusas` a partir da `dev`;
   - commits em pt-br, sem autorreferência.
4. **Testes pelo CI [hoje]:** o projeto não compila Rust localmente nem no servidor. O subagente:
   - escreve o teste junto de `corpo_acima_do_limite_responde_413_sem_repassar`;
   - faz push da branch;
   - acompanha o job "Rust — lint e testes" com `gh run watch` / `gh run view --log-failed`.
   - **[plano F4]** O ciclo vermelho-verde passa a ser explícito: ver o teste falhar no CI e então corrigir.
5. **Review [hoje, reforçado no plano]:** antes do merge, review do diff com a skill `code-review`.
   - **[plano F1]** A regra passa a citar o caminho `.context/skills/code-review/SKILL.md`, para não confundir com a `/code-review` nativa do Claude Code.
   - **[plano F3]** O checklist passa a ser: correto, seguro, aguenta carga, testado, rápido, enxuto, com seções Rust, Python e Dart.
   - Achados confirmados são corrigidos na mesma branch.
6. **Merge [hoje]:** `git merge --no-ff feature/...` na `dev` e push.

## Etapa 4: guardrails

**[plano F2]** Um gancho `PreToolUse`
(`.claude/hooks/guardrails.py`, registrado no `.claude/settings.json` do
projeto) vigia **cada comando** do subagente e da sessão. Ele não escolhe
nada: só nega ações proibidas, com o motivo.

Nega:
- `git tag vX.Y.Z` sem sufixo e o push dessa tag (é o gatilho do deploy de prod);
- `gh workflow run deploy-prod|rollback-prod|deploy-infra`;
- aprovação do environment `prod`;
- `git push --force` em `main` ou `dev`;
- `docker compose -p smart-core-v2-prod down -v` e `docker volume rm` de volume da prod;
- `DROP DATABASE` ou `dropdb` contra a prod;
- `sync exportContext` / `exportAgents` sem `skipSkills: true`.

Permite: push comum, tags `-beta` e `-rc` e `docker system prune` (autorizado pelo dono).

**[hoje]** Essas proibições existem só como texto injetado (regra do dono);
não há trava determinística.

## Etapa 5: dev

**[hoje]** O merge na `dev` dispara o `deploy-dev.yml`:

1. o filtro `server/**` reconstrói a imagem do servidor;
2. a imagem é implantada na dev;
3. roda o smoke;
4. se passar, cria a tag `vX.Y.Z-beta.N`; se falhar, faz rollback automático.

**No exemplo**, porém, o `provider_edge` roda na stack do Evolution
(`docker/evolution/compose.yml`), que é **infraestrutura compartilhada**. O
binário novo só passa a atender depois do `deploy-infra.yml`, que roda em push
na `main` e exige aprovação do environment `prod`. O deploy da dev reconstrói
a imagem do servidor, mas não troca o `provider_edge` em execução.

## Etapa 6: produção

**[hoje]** Duas portas, ambas com aprovação humana:

- **Release de prod:** só o dono cria a tag `vX.Y.Z` (o mesmo digest da beta testada) → `deploy-prod.yml` → para em "Waiting for review" no environment `prod`.
- **Infra compartilhada** (o caso do `provider_edge`): merge na `main` → `deploy-infra.yml` → aprovação no environment `prod`.

O agente nunca dispara nem aprova nenhuma das duas.
- **[hoje]** Isso é garantido por regra em texto.
- **[plano F2]** Passa a ser garantido também pelo guardrail.

---

## Como o PREVC se encaixa no exemplo

| Fase | No exemplo | Quem escolhe a skill |
|---|---|---|
| **P** (Planning) | `plan-restructuring` cria o plano canônico e roda `workflow-init` | fase ativa → `prevc-planning` |
| **R** (Review) | revisão da abordagem: onde contar, cardinalidade da métrica por ambiente | fase → `prevc-review` |
| **E** (Execution) | branch, código, teste, CI | fase → `prevc-execution` |
| **V** (Validation) | CI verde, review com `code-review`, verificação na dev | fase → `prevc-validation` |
| **C** (Confirmation) | merge, docs, `prevc-final-review`; arquivamento do plano | fase → `prevc-confirmation` |

- Com workflow ativo, a **fase manda na skill** e o Jev continua decidindo nível e especialista [hoje].
- Sem workflow (feature pequena), o Jev escolhe a skill pela mensagem [hoje].

---

## Situações de exceção

**O Jev falha** (timeout de 4 s, rede, chave ausente) [hoje]:
- `decisao_de_falha()` aplica nível `rotina` (sonnet), especialista `general-purpose` e mantém só a skill forçada (`$skill`) ou a da fase;
- o status mostra `roteador: jev indisponível → sonnet`;
- a mensagem nunca é travada, porque o gancho falha em silêncio;
- para forçar o rumo: `#profundo $feature-breakdown <pedido>`.

**O CI quebra** [hoje]:
- o subagente lê o log (`gh run view --log-failed`), corrige na mesma branch e repete;
- nada vai para a `dev` com CI vermelho;
- se quebrar depois do merge, o smoke da dev faz rollback automático e a correção segue por uma nova `fix/*`.
- **[plano F4]** Para bug sem causa conhecida, a `bug-investigation` exige um ciclo de feedback reproduzível (teste vermelho no CI, `curl` na dev ou consulta Loki/Tempo) antes de qualquer hipótese.

**A feature pede outro especialista:**
- **[hoje]** O usuário diz na mensagem ("passa para o Database Specialist"). O Jev lê a mensagem e escolhe.
  - Limitação atual: se o Jev marcar a mensagem como **continuação**, o especialista anterior é herdado e o pedido de troca é ignorado.
- **[plano F1]** Na continuação, se o Jev indicar outro especialista com confiança alta (≥ 0,8), ele vence a herança. Sem skill específica, o especialista segue a skill escolhida.
- O coordenador pode abrir um segundo subagente (por exemplo, Database Specialist para uma migração) dentro da mesma tarefa.

---

## Resumo: o que muda em relação a hoje

| Ponto | Hoje | Depois do plano |
|---|---|---|
| Decisão por mensagem | Jev, uma chamada | igual (uma chamada, payload igual ou menor) |
| Coordenação no modo `on` | sessão principal só delega | igual |
| Especialista quando o Jev diz `general-purpose` | fica `general-purpose` | segue a skill (F1) |
| Troca de especialista em continuação | herda o anterior | Jev com confiança alta vence (F1) |
| Gatilhos de pares | substring (`pr` casa com `prod`) | palavra (F1) |
| Review final | "skill code-review" (ambíguo com a nativa) | caminho explícito e checklist por stack (F1, F3) |
| Proibições de prod | só texto | texto + guardrail PreToolUse (F2) |
| Bug/teste/segurança/UI | skills genéricas e curtas | adaptadas de Matt Pocock, Cloudflare e Impeccable (F4, F5, F7) |
| Testes dos ganchos | manuais | job `agent-config` no CI (F0) |
