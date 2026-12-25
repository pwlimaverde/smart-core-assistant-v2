# 49 — Plano: roteador modular, identidade de tarefa e motor em Rust

> **Status:** implementado (2026-12-25) no repositório `roteador-claude`, versão `v0.5.0`, já só em Rust. O texto abaixo é o plano original, mantido como registro.
> **Canonização:** depois da aprovação, seguir a etapa 5 da skill `plan-restructuring`
> (`.context/plans/roteador-modular.md` + `.context/plans/roteador-modular/`). Ficou para
> depois porque o pedido é "trazer o projeto para análise" e a regra desta rodada era gravar só
> um rascunho em `doc_dev/`.
> **Base:** `dev` em `73f9037c`. Ganchos em `smart-agent-config/.claude/hooks/`.
> **Escopo:** ferramenta de desenvolvimento (ganchos do Claude Code). Não toca produção,
> banco nem dados de tenant.

---

## 1. Resumo executivo

**O que fazer, em ordem:**

1. **Fase 1 (Python, 1 a 2 dias):** corrigir os defeitos de maior impacto e menor custo.
   São eles: retomada com o especialista errado (1), retorno interno que zera a trava
   anti-loop (2), gancho que bloqueia o prompt em outro projeto (N1), decisão falsa sem
   `--cli` (5), `stub-skill` em qualquer ponto (8) e despertar com formato presumido (15/N2).
   Todos são remendos pequenos, cobertos pelos testes que já rodam no CI.
2. **Fase 2 (Python):** desbloquear o verificador (3), corrigir a política de nível (4),
   tirar as regras fixas de cada mensagem (6), criar o estado por sessão (10, 12) e
   unificar o caminho dos ganchos (11).
3. **Fase 3 (Python):** criar a **identidade de tarefa** (`T-AAAAMMDD-NNNN`). O
   `agentId` vem do gancho `PostToolUse` do `Agent`: a documentação confirma que
   `tool_response.agentId` existe até no lançamento em segundo plano. A pergunta de
   continuação vira uma escolha entre as tarefas abertas. Entram o comando `/tarefas` e o
   atalho `@T-…`.
4. **Fase 4 (Python):** **modularizar** em núcleo, portas, adaptadores e extensões de
   projeto. O pacote sai como **plugin do Claude Code** (`hooks/hooks.json` com
   `${CLAUDE_PLUGIN_ROOT}` e estado em `${CLAUDE_PLUGIN_DATA}`), com um marketplace
   próprio. Também nasce um corpus de entradas registradas que serve de contrato
   executável.
5. **Fase 5 (Rust):** portar o motor para um **binário único `roteador`**, com
   subcomandos `hook`, `tarefa`, `execucao`, `verificar` e `instalar`. O binário lê e grava
   os mesmos arquivos e o mesmo JSON do Python. A troca é uma linha no `hooks.json` e só
   acontece quando o CI provar paridade no corpus.
6. **Fase 6:** adotar em um segundo projeto e aposentar o Python.

**Recomendação de linguagem: híbrida no tempo, Rust no destino.** As falhas 1 a 3 são de
design e se corrigem em Python agora. O motor só vai para Rust depois que o design estiver
estável e coberto por corpus.

O Rust **não** se justifica pela partida. Medido aqui, o Python custa cerca de 40 ms
(interpretador e imports) mais cerca de 40 ms de `urllib`, contra cerca de 258 ms do Jev;
o ganho fica perto de 80 ms por mensagem, imperceptível perto do turno do modelo. O Rust
se justifica por três outros motivos:

- **Distribuição:** um binário por plataforma, sem `python3` × `py -3`. Hoje essa
  diferença obriga o gancho a ficar no settings global de cada máquina, e é ela que causa
  o defeito N1.
- **Robustez do estado:** a máquina de estados vira enums tipados com `serde`, no lugar de
  dicionários com strings (`situacao`, sete estados finais).
- **Instalação em outros projetos:** um comando só.

A equipe já mantém Rust no backend e o CI já compila Rust, então o custo marginal é
pequeno.

---

## 2. Diagnóstico confirmado (verificado agora, em 2026-12-24)

### 2.1 Defeitos já relatados, conferidos no código

| # | Defeito | Evidência (arquivo:linha) | Situação |
|---|---|---|---|
| 1 | A retomada herda a última decisão **roteada** da sessão, não a tarefa que parou | `roteador.py:747-760` (`decisao_de_continuidade`) e `:850-853` | **Confirmado.** No log, a retomada de 22/12 21:55:23 (sessão `eb1e87d7`, fork de `df41a785`) herdou `Documentation Writer` da decisão das 18:17:42. Depois disso a sessão teve só retornos internos (20:31, 20:43) de subagentes cujo tipo o log não guarda. Nada liga a retomada ao trabalho que parou. |
| 2 | O retorno interno zera o estado de limite e as travas | `continuidade.py:1004-1014`. Na linha 1007, `s.update(situacao="em_andamento", tentativas=0, limite=None, primeira_deteccao=None)` roda **antes** do teste `interno` (1012), e esse teste só protege o `pedido` | **Confirmado.** Há 11 eventos `aviso_repetido_suprimido` no `log.jsonl`. |
| 3 | O verificador é serial e bloqueante | `continuidade.py:1224` (trava global `verificar.lock`, espera 0), `:1256-1257` (laço serial) e `:1186-1195` (`subprocess.run` com timeout de até 240 min) | **Confirmado.** Enquanto uma retomada roda, as outras execuções do timer saem com "outra verificação em andamento", e `sessoes_a_sinalizar` (1251) também não roda. A unit tem `TimeoutStartSec=5h`. A citação `:1338` aponta só a chamada `executar_retomada`. |
| 4 | A escalada por confiança leva rotina para opus, e a continuação nunca desce | `roteador.py:544-552` | **Confirmado e atualizado:** 164 roteamentos no modo `on`. Nível final: opus 112 (68%), sonnet 28, haiku 24. Escaladas: confiança 31, continuação 15, risco 1. **Novo:** o Jev quase não usa `rotina` (dificil 91, simples 63, rotina 10). Dos 63 "simples", só 24 ficaram em haiku. |
| 5 | Chamada sem `--cli` grava decisão falsa e gasta Jev | `roteador.py:970-978` | **Confirmado.** Há duas linhas roteadas com mensagem vazia: 2026-10-03 20:40 e 2026-12-23 10:54:44 (esta sem `session_id`). |
| 6 | Regras fixas reinjetadas a cada mensagem | `roteador.py:637-664` e `:694`/`:717` | **Confirmado.** São 734 caracteres de `REGRA_AUTONOMIA` e 696 de `REGRA_COORDENADOR`, ou seja, 1.430 por mensagem no modo `on`, mais as linhas de delegação. |
| 7 | A continuação vê só 200 caracteres, e um comando ou `>>` corta a cadeia | `roteador.py:830` (`[:200]`), `:895` e `:877` (`anterior=None` quando o anterior é `direto`/`comando`/`off`) | **Confirmado.** |
| 8 | `stub-skill:` em qualquer ponto desliga o roteamento | `roteador.py:859-860` | **Confirmado.** O stub real é o comentário `<!-- stub-skill:slug -->` (`gerar_stubs_skills.py:39`), mas a busca aceita o termo solto em qualquer posição. Colar um arquivo de comando ou citar o marcador numa conversa desliga a decisão. |
| 9 | `skills_manuais` não exclui skills do Jev | `roteador.py:882-886` usa só `skills_fora_do_jev_prefixos`. `skills_manuais` só aparece em `gerar_stubs_skills.py:54` e `validar_skills.py:51` | **Confirmado, mas a intenção é ambígua.** O comentário em `:572-573` mostra que o Jev **deve** poder escolher `commit-message`, que está em `skills_manuais`. Decisão na seção 10. |
| 10 | Um `status.txt` para todas as sessões | `roteador.py:40`, `:288` e o `statusLine` em `.claude/settings.json` | **Confirmado.** `--cli status` (`:962`) também lê a última decisão de qualquer sessão. |
| 11 | Caminhos diferentes nos ganchos | `/root/.claude/settings.json`: o roteador usa `${CLAUDE_PROJECT_DIR}/.claude/hooks/roteador.py` e a continuidade usa caminho absoluto | **Confirmado.** O efeito grave está em N1. |
| 12 | Janela de 64 KB no log | `roteador.py:179`, `:202` | **Confirmado.** O log tem 297 KB. Uma sessão com muitos retornos internos (31% das linhas) empurra a decisão anterior para fora da janela. |
| 13 | Nenhuma identidade de tarefa | `roteador.py:872-880` (compara só com a linha anterior da sessão em 120 min) | **Confirmado.** Há 77 arquivos em `.claude/roteador/execucao/` e nenhum campo liga uma execução a uma decisão. |
| 14 | O `agentId` só existe depois da criação | — | **Resolvido pela documentação:** o `PostToolUse` do `Agent` recebe `tool_response.agentId` tanto em `status: "completed"` quanto em `"async_launched"`. `SubagentStart` e `SubagentStop` recebem `agent_id` e `agent_type`, e o `SubagentStop` recebe também `agent_transcript_path` e `last_assistant_message`. |
| 15 | O despertar (`asyncRewake`) nunca rodou e o formato é suposição | `continuidade.py:89-91`, `:999` | **Confirmado, e agravado (N2).** O `log.jsonl` (91 eventos) não tem nenhum `sessao_acordada`, `despertar_*` ou `sinal_falhou`. |
| 16 | O relatório pode se perder se o `asyncRewake` estourar 15 s | `continuidade.py:933-937` e `_retirar_relatorios` (`:810-830`) marcam `entregue_em` antes de o texto sair. O estado é gravado ao sair do `with` e o stderr com saída 2 vem depois (`main`) | **Confirmado como possível, não observado.** A documentação diz que o Claude Code **aplica** o `timeout` aos ganchos `asyncRewake`. |

### 2.2 Achados novos

| # | Achado | Evidência | Impacto |
|---|---|---|---|
| N1 | **O gancho global do roteador pode bloquear o prompt em outros projetos.** O `UserPromptSubmit` global aponta para `${CLAUDE_PROJECT_DIR}/.claude/hooks/roteador.py`. Em qualquer projeto sem esse arquivo (a raiz `/opt/smartcore/ops/smart-core-assistant-v2`, `/tmp`, `paulo-ecoprint`), o `python3` sai com **código 2** (conferido: `python3 /nao/existe.py` dá 2). Pela documentação, código 2 no `UserPromptSubmit` **bloqueia o prompt**. | `/root/.claude/settings.json`; `ls` confirma que `/opt/.../smart-core-assistant-v2/.claude` não existe; `~/.claude/projects/` tem sessões em `-opt-smartcore-ops-smart-core-assistant-v2` e `-tmp` | Alto, provável. Não reproduzido para não tocar a sessão viva. |
| N2 | **O texto do despertar não chega como `<task-notification>` em `UserPromptSubmit`.** A documentação diz que o stderr do `asyncRewake` é "mostrado ao Claude como system reminder". O teste de `continuidade.py:999` então nunca casa, a sessão nunca entra em `acordada` e um `StopFailure` nesse turno cai em `registrar_limite` (1038-1039). Isso abriria uma **retomada de um turno que só mostrava relatório**. | Documentação de hooks, seção Async hooks / campo `asyncRewake` | Médio. Inferência a validar na fase 1. |
| N3 | O `UserPromptSubmit` dispara também para relatórios de subagente em segundo plano, mensagens entre sessões e `/loop`, **sem campo que os diferencie**. O prefixo (`PREFIXOS_RETORNO_INTERNO`) é o único meio. | Documentação de hooks, seção UserPromptSubmit | A detecção tem que ficar numa função única do núcleo, testada com prompts registrados. |
| N4 | Retornos internos são 137 de 435 linhas do `decisoes.jsonl` (31%). | Contagem no log | Ruído. Junto com o 12, piora a continuação. |
| N5 | `gancho_ms` (p50 273 ms, p95 483) **não inclui** a partida do interpretador: `_INICIO` é medido depois dos imports (`roteador.py:31`). Sem Jev, o p50 é 4 ms. | Log e medição aqui (seção 6) | O custo real por mensagem é ~273 + ~40 ms. |
| N6 | No modo `skills`, `decidir` grava `nivel_final: "rotina"` e `especialista: general-purpose` sem ter perguntado nível. `ler_ultima_decisao(so_roteadas=True)` conta essas linhas como roteadas. | `roteador.py:539`, `:610`, `:901-903` | Uma retomada depois de trocar de `skills` para `on` herda nível e especialista fictícios. |
| N7 | O padrão `intervalo_min: 15` (base do backoff) não bate com o timer do VPS (5 min). Não existe `config.json` local em `~/.claude/roteador-continuidade/`. | `continuidade.py:94`; `systemctl cat roteador-continuidade.timer` | Baixo. O backoff fica mais lento que o previsto. |
| N8 | A rotação do log (`registrar`, `roteador.py:230-231`) não tem trava. Duas sessões em paralelo podem perder linhas na troca. | Código | Baixo. |
| N9 | Os dois ganchos de `UserPromptSubmit` rodam **em paralelo** (documentação: "matching hooks run in parallel"). A continuidade importa o `roteador.py` inteiro só por `mascarar` e prefixos. | `continuidade.py:50`; documentação | São dois interpretadores por mensagem. Um único ponto de entrada resolve. |

---

## 3. Pesquisa na web

| Fonte | O que diz | O que aproveitar | O que não se aplica |
|---|---|---|---|
| RouteLLM, Ong et al., ICLR 2025: <https://arxiv.org/abs/2406.18665>; projeto: <https://sky.cs.berkeley.edu/project/routellm/> | Um roteador treinado com preferências escolhe entre um modelo forte e um fraco antes de gerar, com limiar de custo × qualidade. O projeto relata mais de 2× de economia com perda mínima. | **Roteamento antes de gerar** (o nosso já é assim) e **limiar calibrado com dados, não chutado**. Calibrar `limiares` com o corpus da fase 4 e `avaliar_roteador.py`. | Treinar roteador próprio: não temos volume de preferências. O Jev cumpre esse papel. |
| FrugalGPT e cascatas (via levantamento): <https://arxiv.org/pdf/2603.04445> | Cascata: modelo barato primeiro, sobe se a nota de aceite for baixa. Uma cascata paga o modelo pequeno em toda consulta; um roteador antes da geração não paga. | Desistir de cascata no turno inteiro, que é caro. Manter a ideia de "subir" só onde há sinal **validado**. Equivale à regra atual de redespachar no sonnet quando o opus não entrega, invertida. | Executar o haiku e depois avaliar: dobra a latência de um turno de agente. |
| "Evaluating Escalation Signals for LLM Routing", Pishehvar et al., 2026-10: <https://arxiv.org/abs/2610.07354> | Um sinal de escalada precisa vencer uma linha de base só de dificuldade da pergunta. Resultados bons em um conjunto colapsam em outro. | **É o defeito 4.** A "confiança" do Jev é usada como sinal de escalada sem nunca ter sido comparada com a linha de base. A fase 2 tira a escalada por confiança de `rotina → dificil`, e o corpus mede se ela agrega. | Entropia semântica (amostrar várias respostas) custa chamadas extras. |
| LangGraph, persistência e checkpointers: <https://docs.langchain.com/oss/python/langgraph/persistence>; execução durável: <https://docs.langchain.com/oss/python/durable-execution> | `thread_id` é a chave primária do estado. Retomar com o mesmo `thread_id` continua de onde parou sem refazer os nós concluídos. Uma entrada nova não limpa a thread; uma thread nova começa vazia. | **A identidade de tarefa como chave da retomada** (fase 3): `T-…` faz o papel do `thread_id`, os passos do `execucao.py` fazem o dos nós concluídos, e checkpoint por passo. "Entrada nova não limpa a thread" corresponde a "mensagem curta não troca a tarefa". | O runtime do LangGraph: nosso executor é o próprio Claude Code. |
| Documentação de hooks do Claude Code: <https://code.claude.com/docs/en/hooks> | Ganchos que casam rodam em paralelo. `additionalContext` tem teto de 10.000 caracteres. `PostToolUse` do `Agent` traz `agentId`. `SubagentStop` traz `agent_id`, `agent_type`, `agent_transcript_path` e `last_assistant_message`. `StopFailure` traz `error`, `error_details` e `last_assistant_message`, e a saída é ignorada. O stderr do `asyncRewake` vira system reminder e o timeout vale. `SessionStart` tem `source` (`startup`, `resume`, `clear`, `compact`, `fork`). `async` é encerrado no teardown do `claude -p`. | Fase 1 (N2), fase 2 (regras no `SessionStart`, inclusive `compact`), fase 3 (`PostToolUse`/`SubagentStop`) e fase 5 (forma exec com `args`). | — |
| Referência de plugins: <https://code.claude.com/docs/en/plugins-reference> | Plugin com `.claude-plugin/plugin.json`, `hooks/hooks.json`, `skills/`, `agents/` e `bin/` (fica no `PATH` do Bash). `${CLAUDE_PLUGIN_ROOT}` muda a cada atualização. `${CLAUDE_PLUGIN_DATA}` persiste entre versões. `userConfig` com `sensitive` vai para o cofre de credenciais e chega ao gancho como `CLAUDE_PLUGIN_OPTION_<KEY>`. O campo `version` fixa a versão. `engines.claude-code` declara a faixa compatível. `claude plugin validate --strict` serve de portão de CI. Nomes que começam com `claude-` são reservados. | **É o canal de distribuição** (fase 4): instalação por projeto via `enabledPlugins`, atualização por versão, chave do classificador em `userConfig sensitive` e não no ambiente. O nome do plugin fica `roteador`. | `bin/`: o claude.ai e o Cowork não instalam plugin com esse diretório. Irrelevante para o CLI, mas registrado. |
| Retomar depois do limite: pedido aberto para incluir `resets_at` no `StopFailure`: <https://claudeissues.com/issue/97975-feature-pass-quotalimits-ratelimittype-resetsat-to-the-stopfailure-hook-input>; auto-continue nativo do Desktop: <https://code.claude.com/docs/en/whats-new/2026-w33>; ferramenta comunitária (StopFailure + `claude --resume`): <https://skillsllm.com/skill/unsnooze> | O horário de reset ainda não vem estruturado: é preciso ler o texto em inglês. O Desktop tem auto-continue nativo, e o mesmo padrão comunitário (StopFailure, depois `--resume`) é o nosso. | Manter `reset_do_texto`/`reset_do_transcript` atrás de uma porta (`FonteDeReset`) para trocar pelo campo estruturado quando existir. Manter a carência para o auto-continue nativo (`quota_auto_resume_fired`). | — |
| `dist` (ex-cargo-dist): <https://github.com/axodotdev/cargo-dist>; instalador: <https://axodotdev.github.io/cargo-dist/book/installers/shell.html> | Gera binários por alvo, instalador shell e PowerShell e release no GitHub pelo Actions. | Opção para publicar o binário (fase 5). Decisão: **não usar na primeira versão**. O binário vai dentro do plugin, montado por um job de matriz no CI existente, com menos peças. | Homebrew/MSI. |
| Context7 `/algesten/ureq` (ureq 3.x) e `/websites/rs_clap_clap` (clap 4.x) | ureq 3: `Agent::config_builder().timeout_global(Some(Duration))`, `.post(url).send_json(&v)?.body_mut().read_json()?`. 4xx/5xx viram `Error::StatusCode(u16)` (`http_status_as_error` é `true` por padrão). clap 4: `#[derive(Parser)]` + `#[derive(Subcommand)]` + `#[command(subcommand)]`. | Fase 5. O Jev é uma requisição bloqueante por processo, então **ureq com rustls, sem tokio** (sem runtime assíncrono e com binário menor). | `reqwest`: o modo blocking puxa tokio. Não compensa num processo de 0,3 s. |

**Central `doc_dev/libs/` (etapa 2a da skill):** `serde.md` serve como está (✅, verificado
em 2026-10-01). `reqwest.md` está vencido (2026-09-06) e não será usado. `ureq.md` e
`clap.md` não existem: a fase 5 cria os dois, com o cabeçalho padrão, antes do primeiro
commit em Rust. Não foram criados agora porque a regra desta rodada era gravar só este
rascunho.

---

## 4. Arquitetura-alvo

### 4.1 Camadas

```
nucleo/            puro, sem E/S: tipos, política, máquinas de estado, máscara
  tipos            Mensagem, Decisao, Tarefa, Sessao, Limite, Relatorio, Evento
  politica         decidir(respostas, contexto) -> Decisao   (o atual `decidir`, com testes)
  tarefas          máquina de estados da tarefa + escolha da tarefa da mensagem
  continuidade     máquina de estados da sessão (limite, retomando, acordada, ...)
  interno          é_retorno_interno(prompt) -> TipoInterno   (N3: um lugar só)
  mascarar         regras de segredo (hoje em roteador.py:70-97)
portas/            contratos (trait em Rust, Protocol em Python)
  Classificador    classificar(estado, perguntas) -> Respostas | Falha
  Armazem          ler/gravar sessão, tarefa, índice; trava por chave; gravação atômica
  Catalogo         skills() e especialistas() com assinatura para cache
  Executor         retomar(sid, fork, instrucao) -> Resultado (claude -p)
  Agendador        instalar/remover verificação periódica
  Notificador      avisar(texto)
  Relogio          agora()   (testes determinísticos)
  FonteDeReset     horário de reset a partir de texto ou transcript
adaptadores/
  classificador_jev       TypeSafe (variável TYPESAFE_API_KEY ou userConfig sensitive)
  classificador_regras    sem rede: atalhos #nivel/$skill + padrão (falha do Jev, offline)
  claude_code             lê o JSON de cada evento e escreve a saída de cada evento
  armazem_arquivos        JSON + trava do SO + os.replace; por projeto e por usuário
  catalogo_dotcontext     .context/skills/*/SKILL.md + .context/agents/*.md
  catalogo_claude         .claude/skills + .claude/agents (projetos sem dotcontext)
  agendador_systemd | agendador_cron | agendador_schtasks
  executor_claude_cli     claude -p --resume [--fork-session]
extensoes/         só entram se o projeto ativar na configuração
  prevc            fase ativa (status.yaml do dotcontext) -> skill da fase
  execucao         pipeline git/CI/deploy (o execucao.py atual): passos, verificar
  regras_projeto   texto das regras do dono (arquivo do projeto, não código)
  entrega_continua anexa a skill de entrega quando o entregável é código
```

**Regra de dependência:** `nucleo` não importa nada de `portas` nem de `adaptadores`.
`adaptadores` implementam `portas`. As `extensoes` recebem o contexto e devolvem linhas de
contexto ou ajustes de decisão por uma interface fixa (`Extensao.ao_decidir`,
`Extensao.ao_retomar`), sem acessar os internos. É o mesmo princípio dos `data_*` no
backend: o núcleo não conhece a infraestrutura.

### 4.2 Contratos principais

```text
# Classificador
entrada : { estado: {mensagem, projeto, tarefas_abertas[]}, perguntas: {nome: Pergunta} }
saida   : { respostas: {nome: {choice?, confidence?, probabilities?, noul?}}, ms }
falha   : chave_ausente | timeout | http_<código> | rede_<tipo>       (nunca o corpo)

# Gancho (um único ponto de entrada; despacha por hook_event_name)
roteador hook < JSON do evento > JSON de saída do evento | nada
  código 0 sempre, exceto FileChanged com despertar (2, por contrato asyncRewake)

# Armazem (layout em disco, versionado)
<projeto>/.claude/roteador/
  config.json                 (versionado no git; esquema v2)
  regras.md                   (versionado; regras do dono, injetadas no SessionStart)
  modo                        (on|skills|off)
  sessoes/<sid>.json          (última decisão, tarefa corrente, status da linha)
  tarefas/indice.json         (id -> {titulo, estado, sessao, atualizado_em})
  tarefas/<T-id>.json         (tarefa completa)
  decisoes.jsonl              (auditoria local, só acrescenta; nada lê para decidir)
  execucao/<slug>.json        (extensão execucao; ganha o campo tarefa_id)
${CLAUDE_PLUGIN_DATA} (ou ~/.claude/roteador-continuidade/ na transição)
  sessoes-continuidade/<sid>.json, relatorios/, sinais/<sid>, log.jsonl
```

O `decisoes.jsonl` deixa de ser lido para decidir: o estado da sessão fica em
`sessoes/<sid>.json`, em O(1) e sem janela. Isso resolve o 12 e o N4.

### 4.3 Modelo de tarefa

```json
{
  "id": "T-20261224-0003",
  "titulo": "remover escalada por confiança do roteador",
  "pedido": "<mascarado, até 2000 caracteres>",
  "estado": "em_andamento",
  "criada_em": "2026-12-24T10:02:11Z",
  "atualizada_em": "2026-12-24T10:40:55Z",
  "sessao_origem": "df41a785-...",
  "sessoes": ["df41a785-...", "eb1e87d7-..."],
  "decisao": {"nivel": "rotina", "modelo": "sonnet", "especialista": "Feature Developer",
              "skill": "refactoring", "entregavel": "codigo"},
  "subagentes": [{"agent_id": "a6cacf56057846bfa", "agent_type": "Feature Developer",
                  "tool_use_id": "toolu_...", "modelo": "sonnet",
                  "estado": "async_launched|completed|parado", "em": "..."}],
  "execucao_slug": "roteador-escalada",
  "historico": [{"em": "...", "evento": "criada|retomada|pausada_limite|concluida"}]
}
```

- **ID:** `T-AAAAMMDD-NNNN` (data UTC + contador diário). O contador fica em
  `tarefas/indice.json` e é incrementado sob a trava do armazém. Decisão: o ID nasce no
  roteador, porque é o único ponto que vê toda mensagem do dono. O `execucao.py` só recebe
  `--tarefa`.
- **Estados:** `aberta → em_andamento → (aguardando_dono | pausada_limite) → em_andamento
  → concluida`, além de `abandonada`. Só `concluida` e `abandonada` são finais. Uma tarefa
  `em_andamento` sem atividade há 7 dias vira `aberta` (não some).
- **Escolha da tarefa de cada mensagem:**
  1. O atalho `@T-20261224-0003` no início força essa tarefa.
  2. Sem atalho, a pergunta `continuacao` (sim/não contra a linha anterior) vira a
     pergunta `tarefa` do tipo `choice`. Os critérios são as até 5 tarefas abertas mais
     recentes da sessão (título + 300 caracteres do pedido) e `nova`. Ela é aceita com
     confiança ≥ `limiares.tarefa_min` (0,6); abaixo disso, vale `nova`.
  3. Retorno interno (N3) e `[continuidade]` nunca criam tarefa. A retomada usa a tarefa
     gravada no limite.
  4. `>>` e `/comando` **não** zeram a tarefa corrente, só não passam pelo Jev (resolve o 7).
- **Ligação com o subagente:** o `PostToolUse` com matcher `Agent|Task` grava
  `tool_response.agentId` na **tarefa corrente da sessão**. O roteador a define em
  `sessoes/<sid>.json` antes do turno. O `SubagentStop` atualiza o estado e guarda os
  primeiros 500 caracteres de `last_assistant_message`. O coordenador recebe a instrução de
  repassar `tarefa: T-…` ao subagente, que a usa no `execucao.py iniciar --tarefa T-…`.
- **`/tarefas`:** comando (stub em `.claude/commands/tarefas.md`) que roda
  `roteador tarefa listar` e mostra id, título, estado, especialista e há quanto tempo.
  `roteador tarefa fechar T-…` encerra uma tarefa.

### 4.4 Modelo de estado da sessão (continuidade)

Os estados de hoje ficam, mas tipados: `em_andamento`, `limite`, `retomando`, `acordada`,
`concluida`, `continuada`, `abandonada`, `retomada_por_outro`, `retomada_nativa`,
`assumida`, `falha`. Mudanças:

- A sessão ganha `tarefa_corrente` e `tarefa_no_limite`. O `StopFailure` copia a primeira
  para a segunda.
- **A transição só acontece por evento do dono.** Um retorno interno não muda estado nem
  zera tentativas (resolve o 2).
- `acordada` é gravada **no momento em que o `FileChanged` emite o despertar**
  (`despertar_ids` e `despertar_em`), não por reconhecer o texto no `UserPromptSubmit`
  (resolve o N2).
- Relatório retirado vira `entregue_pendente`. Só passa a `entregue` no próximo `Stop` da
  sessão destino. Volta para a fila em `StopFailure`, ou se ficar pendente por mais de
  30 min (resolve o 16).

### 4.5 Fluxo de uma mensagem (alvo)

```
UserPromptSubmit ──> roteador hook
  1. interno? (núcleo.interno) ──sim──> só atualiza atividade da sessão; sai sem contexto
  2. modo off? ──> sai
  3. [continuidade]? ──> decisão = tarefa_no_limite.decisao + subagentes; instrução de retomada
  4. atalhos (@T-, #nivel, $skill, >>, /comando ancorado)
  5. Classificador (1 chamada): nivel, especialista, skill, risco, entregavel, tarefa
  6. politica.decidir + extensões (prevc, entrega_continua)
  7. Armazem: grava sessões/<sid>.json (tarefa corrente, decisão), tarefa, linha de auditoria
  8. saída: só o delta (decisão + tarefa); regras ficam no SessionStart
PostToolUse(Agent|Task) ──> liga agentId à tarefa corrente
SubagentStop ──> estado do subagente
Stop ──> sessão concluída; confirma relatório pendente
StopFailure(rate_limit|server_error) ──> sessão limite; tarefa pausada_limite
SessionStart(startup|resume|clear|compact) ──> regras do projeto + avisos + execuções pendentes + watchPaths
verificar (timer) ──> para cada sessão vencida, lança um trabalhador destacado com trava por sessão
```

### 4.6 O que sai dos ganchos

| Sai de | Vai para |
|---|---|
| Regras fixas em cada mensagem (`roteador.py:637-664`) | `regras.md` do projeto, injetado no `SessionStart` (inclusive `compact`). Em cada mensagem fica uma linha de lembrete. |
| Texto do projeto (`config["projeto"]`, PREVC, `skill_para_especialista`) | Configuração do projeto e extensões |
| Leitura do `decisoes.jsonl` para decidir | `sessoes/<sid>.json` |
| Retomada serial dentro do verificador | Um trabalhador destacado por sessão (`roteador verificar --sessao <sid>`), com trava por sessão |
| `py -3` × `python3` em settings global por máquina | Plugin habilitado no projeto. Na fase 5, binário sem interpretador |

---

## 5. Modularização para outros projetos

### 5.1 Estrutura (repositório próprio quando houver o segundo projeto)

```
roteador/                                  (fases 1-3: smart-agent-config/ferramentas/roteador/)
├── .claude-plugin/
│   ├── plugin.json                        name "roteador", version, engines.claude-code, userConfig
│   └── marketplace.json                   marketplace de um plugin só (pode ser o mesmo repo)
├── hooks/hooks.json                       UserPromptSubmit, SessionStart, Stop, StopFailure,
│                                          Notification, PostToolUse(Agent|Task), SubagentStop,
│                                          FileChanged(asyncRewake), CwdChanged
├── commands/                              roteador.md, tarefas.md
├── skills/roteador-uso/SKILL.md           como o coordenador usa tarefa e decisão
├── python/roteador/                       fases 1-4 (nucleo/, portas/, adaptadores/, extensoes/)
├── rust/                                  fase 5: workspace cargo
│   ├── Cargo.toml                         [workspace] members = ["nucleo", "cli"]
│   ├── nucleo/                            crate lib sem E/S (tipos, política, estados)
│   └── cli/                               crate bin "roteador" (clap, ureq, adaptadores)
├── bin/                                   fase 5: roteador-<alvo> por plataforma (artefato do CI)
├── modelos/                               config.json e regras.md de exemplo; esquema JSON v2
├── corpus/                                entradas registradas + saídas esperadas (contrato)
└── instalar/                              units systemd, cron e schtasks (modelos)
```

Decisão: começar dentro do monorepo (`smart-agent-config/ferramentas/roteador/`) e extrair
para um repositório próprio só quando o segundo projeto adotar. Evita manter dois
repositórios antes de haver consumidor.

### 5.2 Instalação, versionamento e atualização

- **Instalar no projeto:**
  1. `claude plugin marketplace add <repo>`.
  2. `claude plugin install roteador@<marketplace> --scope project`. Isso grava
     `enabledPlugins` no `.claude/settings.json` do projeto, que vai para o git.
  3. `roteador instalar --projeto .` cria `.claude/roteador/config.json` e `regras.md` a
     partir dos modelos, detecta o catálogo (dotcontext ou `.claude`) e, com
     `--agendador systemd|cron|schtasks`, instala a verificação periódica da máquina.
  4. Ao habilitar, o Claude Code pede a chave do classificador via `userConfig`
     `sensitive`.
- **Versão:** `plugin.json.version` em semver. O plugin fica fixado até mudar.
  `engines.claude-code` declara a faixa testada. O esquema de configuração tem campo
  `versao` e o motor migra v1 → v2 na primeira leitura, com backup `.v1.bak`.
- **Atualizar:** `claude plugin update roteador`. O estado fica em `.claude/roteador/`
  (projeto) e em `${CLAUDE_PLUGIN_DATA}` (máquina). Os dois sobrevivem à atualização,
  porque `${CLAUDE_PLUGIN_ROOT}` muda a cada versão.
- **Remover:** `claude plugin uninstall roteador` (com `--keep-data` para guardar o estado)
  e `roteador instalar --remover-agendador`.

### 5.3 Configuração por projeto (`.claude/roteador/config.json`, esquema v2)

```json
{
  "versao": 2,
  "modo_padrao": "skills",
  "classificador": {"tipo": "jev", "url": "https://api.typesafe.ai/v1/systemone",
                    "modelo_env": "ROTEADOR_JEV_MODELO", "timeout_s": 4.0,
                    "chave_env": "TYPESAFE_API_KEY"},
  "projeto": "<descrição curta do projeto para o classificador>",
  "niveis": {"simples": {"modelo": "haiku"}, "rotina": {"modelo": "sonnet"},
             "dificil": {"modelo": "opus"}},
  "limiares": {"risco_sobe_nivel": 0.7, "tarefa_min": 0.6, "...": "..."},
  "catalogo": {"fontes": ["dotcontext", "claude"], "fora_do_classificador": ["prevc-*"]},
  "regras": {"arquivo": "regras.md", "lembrete_por_mensagem": true},
  "extensoes": {"prevc": {"ativa": true}, "execucao": {"ativa": true},
                "entrega_continua": {"ativa": true, "skill": "entrega-continua"}},
  "continuidade": {"intervalo_min": 5, "max_tentativas": 6, "teto_horas": 30}
}
```

O ID do modelo do classificador fica fora do arquivo versionado (variável
`ROTEADOR_JEV_MODELO`, com padrão no binário), para trocar de modelo sem mudar o projeto.

### 5.4 Específico deste projeto (não vai para o núcleo)

- PREVC e `.context/workflow/status.yaml` (extensão `prevc`).
- O pipeline de entrega (passos `planejado → … → deploy_dev → relatorio`, checagem por
  `gh run`, bundle e beta) é a extensão `execucao`. Ela pode virar um plugin separado,
  porque é a parte mais acoplada a este repositório.
- O texto das regras do dono (`REGRA_AUTONOMIA`, `REGRA_COORDENADOR`, proibições de prod)
  vai para `regras.md`.
- `skill_para_especialista`, `pares_concorrentes` e a descrição `projeto`.
- O vigia (`/usr/local/lib/smartcore-vigia/vigia.py`) é da máquina, fica fora do plugin.
- O prefixo de máquina (`ROTEADOR_MACHINE`, `[VPS]`) vai para a configuração da máquina.

---

## 6. Decisão Python × Rust

### 6.1 Medições (VPS, 2 vCPU, Python 3.12.3; mediana de 15 execuções)

| Medida | Valor |
|---|---|
| `python3 -c pass` | 24 ms |
| Imports do roteador (json, os, re, socket, datetime, pathlib) | 42 ms |
| + `urllib.request` (importado só quando chama o Jev) | 82 ms |
| Imports da continuidade | 50 ms |
| `/bin/true` (piso de criação de processo) | 4 ms |
| Lógica do roteador sem Jev (`gancho_ms`, p50 do log) | 4 ms |
| Jev (`jev_ms`, p50 / p95) | 258 / 430 ms |

O custo real de uma mensagem com Jev hoje fica em torno de 82 + 4 + 258 ≈ 345 ms. Com um
binário Rust, a estimativa é de 5 a 10 ms (processo, rustls e leitura de arquivos) mais o
Jev, ≈ 265 ms. **Ganho de ~80 ms (~23%), num momento em que o modelo ainda vai levar
segundos.** O handshake TLS está dentro do `jev_ms` e se repete nas duas linguagens,
porque o processo nasce a cada evento.

### 6.2 Comparação

| Critério | Python (atual) | Rust | Peso |
|---|---|---|---|
| Partida | ~80 ms de sobrecarga | ~5 ms | Baixo: imperceptível perto do turno do modelo |
| Distribuição | Depende de `python3`/`py -3` e da versão. Força o gancho no settings global por máquina (causa do N1) | Um binário por alvo dentro do plugin. Mesmo `hooks.json` em toda máquina | **Alto**: é o requisito do dono de instalar em outros projetos |
| Robustez do estado | Dicionários e strings. Erros de chave aparecem em produção, engolidos pelo `except Exception` | Enums e structs com `serde`. Transição inválida não compila. Sem `unwrap`/`expect` | **Médio-alto**: os defeitos 2, 16 e N2 são transições de estado mal guardadas |
| Manutenção | Dono e equipe conhecem. Edição rápida | A equipe conhece (backend). Edição exige build no CI | Médio |
| Custo de migração | 0 | ~3.200 linhas de lógica (roteador 1.003, continuidade 1.629, execucao 608) → estimativa de 2.500 a 3.000 linhas de Rust | Médio |
| Testabilidade | `unittest` já no CI (11 arquivos de teste) | `cargo test` + paridade com o corpus | Empate se o corpus existir |
| Defeitos 1 a 3 | São de design: corrigem-se em Python | Rust não resolve nenhum sozinho | — |
| Builds no servidor | Não precisa | O CI compila (regra: nada de `cargo build` no VPS) | Neutro: o CI já compila Rust |

### 6.3 Recomendação

**Híbrido no tempo, Rust no destino.** Corrigir o design em Python (fases 1 a 3) e
modularizar com contratos e corpus (fase 4). Depois, portar o motor inteiro para um
binário Rust único (fase 5), sem uma etapa intermediária com núcleo em Rust chamado pelo
Python.

Motivo em uma linha: o ganho real do Rust é distribuição e estado tipado, e esse ganho só
vale se o design já estiver certo. Portar antes levaria os defeitos 1 a 3 para outra
linguagem.

O híbrido "núcleo Rust + orquestração Python" foi descartado: mantém a dependência do
interpretador, que é justamente o problema de distribuição, e soma uma fronteira FFI ou de
subprocesso.

### 6.4 Plano de migração para Rust (fase 5), com marcos

- **M5.1 — Crate `nucleo`:** tipos, `mascarar`, `interno`, `politica::decidir` e as
  máquinas de estado, sem E/S. Dependências: `serde` 1.0.x (central local ✅ 2026-10-01),
  `serde_json` 1.0, `regex` 1, `thiserror` (já no workspace do backend). Portão: os
  testes da política reproduzem `test_decidir_roteador.py` caso a caso.
- **M5.2 — Crate `cli`:** `clap` 4 (derive), `ureq` 3 com rustls (sem tokio), trava de
  arquivo por `std::fs::File::lock` (estável no Rust recente; confirmar a versão mínima do
  toolchain do CI na implementação) e gravação atômica (`tempfile` + `rename`).
  Subcomandos `hook`, `tarefa`, `execucao`, `verificar`, `instalar` e `status-linha`.
- **M5.3 — Paridade:** um job do CI roda Python e Rust sobre `corpus/` e compara as
  saídas (JSON normalizado). A meta é 100% igual, ou cada diferença listada e aceita no PR.
- **M5.4 — Binários:** matriz no CI (`x86_64-unknown-linux-musl`,
  `x86_64-pc-windows-msvc`; `aarch64` sob demanda), com artefatos em `bin/` do plugin e
  release por tag `roteador-vX.Y.Z`. O `dist` fica como opção futura.
- **M5.5 — Troca:** o `hooks.json` passa de `python3 …/python/roteador/entrada.py` para
  `${CLAUDE_PLUGIN_ROOT}/bin/roteador-<alvo> hook` (forma exec com `args`). Isso vale numa
  máquina por uma semana (VPS) e depois na máquina local.
- **M5.6 — Aposentadoria:** remover o Python depois de duas semanas sem regressão e de um
  segundo projeto instalado.

Esboço do ponto de entrada (ilustrativo; comentários em pt-br, sem `unwrap`):

```rust
use clap::{Parser, Subcommand};

/// Roteador de modelo, tarefas e continuidade para o Claude Code.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    comando: Comando,
}

#[derive(Subcommand)]
enum Comando {
    /// Gancho: lê o JSON do evento no stdin e escreve a saída do evento.
    Hook,
    /// Lista, mostra ou fecha tarefas.
    Tarefa { #[command(subcommand)] acao: AcaoTarefa },
    /// Verificador periódico (timer); com --sessao, trata só uma sessão.
    Verificar { #[arg(long)] sessao: Option<String>, #[arg(long)] seco: bool },
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    match cli.comando {
        // O gancho nunca derruba a sessão: erro vira registro e código 0.
        Comando::Hook => gancho::executar().map_or_else(gancho::registrar_erro, |c| c),
        Comando::Tarefa { acao } => tarefa::executar(acao),
        Comando::Verificar { sessao, seco } => verificador::executar(sessao, seco),
    }
}
```

O tipo `AcaoTarefa` e os módulos `gancho`, `tarefa` e `verificador` ficam para a
implementação.

---

## 7. Roadmap em fases

Convenção de todas as fases: branch `feature/roteador-<fase>` a partir da `dev` → PR →
CI (`job hooks` em `.github/workflows/ci.yml:410-423`) → merge na `dev`. Os ganchos rodam
direto do checkout `/opt/smartcore/ops/smart-core-assistant-v2` (espelho da `dev`), então
**o merge na `dev` seguido do `git pull --ff-only` no VPS é o deploy**. Antes de cada
pull, registrar o SHA anterior para rollback. Pausar o vigia não é necessário, porque ele
não toca nos ganchos.

**Observabilidade e auditoria (vale para todas as fases):** é ferramenta de
desenvolvimento, sem tenant e sem estado de negócio. **Sem evento de `audit_log`,
intencionalmente.** Os logs são JSONL locais (modo 600), com os campos `em`, `maquina`,
`evento`, `sessao` (8 caracteres), `tarefa_id`, `duracao_ms` e `erro` (código, nunca a
mensagem da exceção com dados). Toda mensagem passa por `mascarar`. A chave do
classificador nunca é logada, e o status HTTP é o único dado de erro. Cada fase abaixo diz
só o que muda nesse quadro.

### Fase 1 — Remendos de maior impacto e menor custo (Python)

| Item | Mudança | Arquivo |
|---|---|---|
| 1.1 (defeito 2) | Testar `interno` **antes** do `s.update(...)`. Em retorno interno, só atualizar `atualizado_em` | `continuidade.py:1004-1014` |
| 1.2 (defeito 1, remendo) | Novo gancho `PostToolUse` (matcher `Agent\|Task`) na continuidade: grava `ultimo_despacho = {agent_id, subagent_type, model, description, em}` na sessão. O `StopFailure` copia para `limite.despacho`. `decisao_de_continuidade` prefere `despacho` à última decisão roteada | `continuidade.py`, `roteador.py:747-760`, settings global |
| 1.3 (N1) | Forma shell com guarda: `test -f "$CLAUDE_PROJECT_DIR/.claude/hooks/roteador.py" && python3 "$CLAUDE_PROJECT_DIR/.claude/hooks/roteador.py" \|\| true` | `/root/.claude/settings.json` (e a nota em `tooling.md`) |
| 1.4 (defeito 5) | Modo gancho só se o stdin não for TTY e o JSON tiver `hook_event_name == "UserPromptSubmit"`. Senão, imprimir o uso e sair sem registrar | `roteador.py:970-978` |
| 1.5 (defeito 8) | Casar só `^\s*<!--\s*stub-skill:([a-z0-9-]+)\s*-->` no início do prompt | `roteador.py:859` |
| 1.6 (N2, defeito 15) | Gravar `situacao="acordada"`, `despertar_em` e `despertar_ids` em `texto_despertar`. O `StopFailure` decide por `despertar_em` recente (< 30 min), não pelo texto do prompt. Manter o teste antigo como alternativa | `continuidade.py:914-945`, `:997-1003`, `:1031-1037` |
| 1.7 (defeito 16) | `entregue_pendente` + confirmação no `Stop`. O verificador devolve para a fila o pendente com mais de 30 min | `continuidade.py:810-830`, `:1028-1030`, `_verificar` |

- **Aceite verificável:**
  - Testes novos em `test_continuidade_retomada.py`: um `<task-notification>` em sessão
    `limite` mantém `situacao`, `tentativas` e `limite`; um `StopFailure` depois de
    despertar não chama `registrar_limite`.
  - Em `test_decidir_roteador.py`: um prompt que cita `stub-skill:x` no meio é roteado;
    chamada sem stdin não grava linha.
  - Em `test_contexto_roteador.py`: a retomada com `despacho` usa o especialista do
    despacho.
  - CI verde.
  - No VPS, por leitura: `decisoes.jsonl` sem linhas com mensagem vazia a partir do merge.
- **Risco:** baixo. Cada item é local. O 1.3 mexe no settings global: validar o JSON com
  `python3 -m json.tool` antes de salvar e guardar backup.
- **Sem quebrar o atual:** todos os itens mantêm formato de arquivo e de saída. O
  `ultimo_despacho` é campo novo e opcional.
- **Observabilidade:** eventos novos `despacho_registrado`, `despertar_confirmado`,
  `relatorio_devolvido`, `retorno_interno_ignorado`. Nenhum dado sensível novo: a
  `description` do Agent passa por `mascarar` e é cortada em 200 caracteres.

### Fase 2 — Política, regras, estado por sessão e verificador paralelo (Python)

| Item | Mudança |
|---|---|
| 2.1 (defeito 3) | `verificar` só seleciona as sessões vencidas e lança, para cada uma, `continuidade.py --retomar <sid>` destacado (`subprocess.Popen(start_new_session=True)`), com trava `retomar-<sid>.lock`. A trava global vale só para a seleção, que leva segundos. Os sinais rodam em toda passada. Limite de retomadas simultâneas: 2 (VPS com 2 vCPU) |
| 2.2 (defeito 4) | Tirar a escalada por confiança de `rotina → dificil` (vale só `simples → rotina`). Continuação herda o nível da **tarefa**, mas desce se o Jev der `simples` com confiança ≥ 0,8 e risco < 0,3 (ex.: "pode commitar"). Recalibrar com `avaliar_roteador.py` sobre `avaliar_casos.json` acrescido de 30 casos reais mascarados |
| 2.3 (defeito 6) | Regras para o `SessionStart` (todas as `source`, inclusive `compact`). Em cada mensagem, uma linha: "regras do projeto injetadas no início da sessão; continuam valendo". O `REGRA_COORDENADOR` fica por mensagem no modo `on`, porque é o que muda o comportamento turno a turno |
| 2.4 (defeitos 10, 12, N4, N6) | `sessoes/<sid>.json` com a última decisão **com nível perguntado** (no modo `skills`, `nivel_final` deixa de ser gravado) e o status da linha. O `statusLine` vira `python3 …/roteador.py --cli status-linha`, que lê `session_id` do JSON do stdin (confirmar o campo na documentação de statusline na implementação). O `decisoes.jsonl` vira só auditoria, com rotação sob trava (N8) |
| 2.5 (defeito 11) | Um único caminho: a continuidade passa a usar `$CLAUDE_PROJECT_DIR` com a mesma guarda do 1.3, ou caminho absoluto nos dois. Decisão: absoluto nos dois no VPS até a fase 4, porque a continuidade precisa rodar em qualquer projeto (estado por usuário) |
| 2.6 (defeito 9) | Renomear `skills_manuais` para `skills_com_stub` (só para os stubs) e criar `skills_fora_do_classificador` (lista explícita, vazia por padrão). O validador acusa a chave antiga |
| 2.7 (N7) | `intervalo_min` igual ao período do timer (5 no VPS, 15 no Windows), lido de `~/.claude/roteador-continuidade/config.json` |

- **Aceite verificável:**
  - Teste com `Executor` falso que dorme: duas sessões vencidas disparam duas retomadas em
    paralelo, e uma terceira espera o limite de 2.
  - `avaliar_roteador.py` no CI mostra **opus ≤ 45%** no corpus, sem caso `dificil`
    conhecido rebaixado.
  - O tamanho do `additionalContext` do modo `on` cai de ~2,4 mil (estimado: regras +
    delegação + entrega contínua) para < 1,2 mil caracteres (teste mede a string).
  - Duas sessões simuladas têm status diferentes.
- **Risco:** médio no 2.1, porque um processo destacado escapa do `TimeoutStartSec` da
  unit. Mitigação: o trabalhador aplica o próprio timeout (`timeout_retomada_min`), grava
  o PID na sessão e o `_verificar` recupera sessões `retomando` com PID morto (a regra de
  `:1240-1250` passa a checar o PID). Risco médio no 2.2 (mudança de custo e qualidade):
  mitigação pelos atalhos `#profundo` e por comparar a distribuição semanal no log.
- **Sem quebrar o atual:** 2.2 e 2.3 ficam atrás de chaves de configuração
  (`politica.versao: 2`, `regras.no_inicio: true`), e a reversão é editar um JSON.
- **Observabilidade:** `retomada_lancada{pid}`, `retomada_paralela_negada`,
  `escalada{motivo}` (já existe no registro). Linha semanal `distribuicao_niveis` gerada
  por `avaliar_roteador.py --log`.

### Fase 3 — Identidade de tarefa (Python)

| Item | Mudança |
|---|---|
| 3.1 | `tarefas.py` (biblioteca): criar, ler, listar, transicionar e o índice com contador diário sob trava |
| 3.2 | Roteador: pergunta `tarefa` (`choice` entre abertas + `nova`), atalho `@T-…`, `sessoes/<sid>.json.tarefa_corrente`, linha `tarefa: T-…` no contexto. A continuação herda da **tarefa**, não da linha anterior |
| 3.3 | `PostToolUse(Agent\|Task)` → `tarefa.subagentes += {agent_id, …}` (substitui o `ultimo_despacho` da 1.2, mantido como alternativa). `SubagentStop` → estado e resumo |
| 3.4 | Continuidade: `StopFailure` → `tarefa_no_limite`. A instrução de retomada cita `T-…`, a decisão da tarefa e os `agent_id` para `SendMessage` |
| 3.5 | `execucao.py iniciar --tarefa T-…` (opcional por um mês, obrigatório depois). `execucao_slug` volta para a tarefa |
| 3.6 | `/tarefas` (stub gerado por `gerar_stubs_skills.py`) e `roteador.py --cli tarefas [listar\|mostrar\|fechar]` |
| 3.7 | Migração: execuções em aberto sem tarefa ganham uma tarefa sintética `T-migr-<slug>` |

- **Aceite verificável:**
  - Reprodução simulada (corpus) do caso de 22/12: sessão com duas tarefas, limite durante
    a tarefa B, e a retomada instrui o especialista e os `agent_id` de B.
  - "ok", "pode seguir" e "commita" ficam na tarefa aberta. Um pedido sem relação cria
    tarefa nova.
  - Em uso real no VPS por uma semana: 100% das execuções novas com `tarefa_id`, conferido
    com `jq` sobre `execucao/*.json`.
- **Risco:** médio. A pergunta `tarefa` muda o pedido ao Jev, e a qualidade da escolha
  entre títulos não foi medida. Mitigação: com confiança < 0,6, a mensagem cai em `nova`,
  e o custo do erro é criar uma tarefa a mais. Alternativa registrada: o modo antigo
  (`continuacao` sim/não) fica atrás de `tarefas.modo: "continuacao"`.
- **Observabilidade:** `tarefa_criada`, `tarefa_escolhida{confianca}`,
  `subagente_ligado{agent_id}`, `tarefa_pausada_limite`, `tarefa_retomada`. Título e
  pedido passam por `mascarar`. O `agent_id` não é sensível.

### Fase 4 — Modularização e plugin (Python)

| Item | Mudança |
|---|---|
| 4.1 | Pacote `ferramentas/roteador/python/roteador/` com `nucleo/`, `portas/`, `adaptadores/` e `extensoes/`. Os scripts de `.claude/hooks/` viram cascas que importam o pacote, para manter os caminhos atuais na transição |
| 4.2 | Um único ponto de entrada `entrada.py hook` que despacha por `hook_event_name`. Os dois ganchos de `UserPromptSubmit` viram um (N9) |
| 4.3 | Configuração v2 + migração; `regras.md`; extensões `prevc`, `execucao` e `entrega_continua` |
| 4.4 | Plugin: `plugin.json` (`name: "roteador"`, `version`, `engines`, `userConfig.chave_classificador` `sensitive`), `hooks/hooks.json` com `${CLAUDE_PLUGIN_ROOT}`, `marketplace.json`. `claude plugin validate --strict` no CI |
| 4.5 | `corpus/`: 60 a 100 casos (entrada do evento + estado antes + respostas falsas do classificador → saída + estado depois), sintéticos ou mascarados e revisados à mão |
| 4.6 | `roteador instalar` (projeto + agendador) e teste de instalação num projeto vazio, no CI |
| 4.7 | Troca no VPS: habilitar o plugin em `smart-agent-config/.claude/settings.json` e tirar os ganchos manuais do settings global, guardando backup. Efeito esperado: com o plugin no escopo do projeto, a continuidade passa a valer só nos projetos que o habilitam (hoje ela é global) |
| 4.8 | O timer do sistema roda fora do Claude Code e não recebe `${CLAUDE_PLUGIN_DATA}`: o `roteador instalar --agendador` grava o caminho resolvido do estado e do executável na unit ou no cron |

- **Aceite verificável:**
  - `claude plugin validate --strict` passa.
  - O job do CI instala o plugin num diretório temporário, roda o corpus pelo ponto de
    entrada e confere as saídas.
  - Nenhum `import` de `adaptadores` dentro de `nucleo` (checagem por `grep` no CI).
  - No VPS, a sessão nova mostra o status por sessão e o log registra `gancho_ms` do ponto
    de entrada único.
- **Risco:** alto na troca (4.7), porque é a mudança de como o Claude Code carrega os
  ganchos. Mitigação: trocar fora de tarefa em andamento, confirmar com `--status` e
  manter o backup do settings global para restaurar em 1 minuto.
- **Observabilidade:** cada evento ganha `versao_motor` e `versao_plugin` no log.

### Fase 5 — Motor em Rust (marcos M5.1 a M5.6, seção 6.4)

- **Arquivos:** `ferramentas/roteador/rust/**`, job novo `roteador-rust` no
  `.github/workflows/ci.yml` (clippy `-D warnings`, fmt, test, paridade, matriz de build),
  `doc_dev/libs/rust/ureq.md` e `clap.md` (novos), `bin/` do plugin.
- **Aceite verificável:**
  - Paridade de 100% no corpus.
  - Binário musl < 6 MB.
  - `roteador hook` sem Jev com p50 < 10 ms, medido no CI com `hyperfine` ou laço
    equivalente sobre o corpus. Medir no CI, não no VPS.
  - Uma semana no VPS sem `erro_gancho` novo.
- **Risco:** médio: divergência sutil de comportamento (regex de `mascarar`, datas).
  Mitigação: paridade no corpus e o Python pronto para voltar com uma linha.
- **Observabilidade:** os mesmos eventos e campos JSONL do Python, para os painéis e o
  `jq` continuarem servindo. Decisão: escritor JSONL próprio com `serde`, sem
  `tracing-subscriber`. Um processo de milissegundos não justifica o subscriber, e o
  formato do log fica idêntico ao do Python.

### Fase 6 — Segundo projeto e aposentadoria

- Instalar num segundo projeto (candidato: um projeto do dono sem dotcontext, para exercitar
  `catalogo_claude`). Extrair `ferramentas/roteador/` para um repositório próprio.
  Remover o Python.
- **Aceite verificável:** instalação do zero com 3 comandos (seção 5.2) e uma tarefa
  completa roteada e retomada no projeto novo.

---

## 8. Riscos e mitigação

| Risco | O que quebra | Mitigação | Rollback |
|---|---|---|---|
| Gancho com erro de sintaxe ou exceção não tratada | O roteador já engole exceções (`main`), mas um erro de import antes do `try` sai com código 1 (não bloqueia; vira aviso) | `python3 -m py_compile` no CI; `try` envolvendo também os imports do ponto de entrada | `git checkout <sha-anterior> -- .claude/hooks` no espelho do VPS |
| Código 2 acidental no `UserPromptSubmit` | **Bloqueia o prompt do dono** | Nunca deixar o interpretador ou o binário sair com 2 fora do `FileChanged`; guarda do N1; teste de contrato "o código de saída é sempre 0" no corpus | Desligar: `python3 roteador.py --cli off` ou retirar o gancho do settings (backup) |
| Retomada paralela consome RAM (2 vCPU, 7,8 GB; a prod divide a máquina) | Pressão de memória na prod | No máximo 2 retomadas simultâneas, `Nice=5` herdado e `oom_score_adj` alto no trabalhador (o kernel mata a retomada antes da prod) | `max_retomadas_paralelas: 1` na configuração |
| A política nova (2.2) piora a qualidade | Tarefas difíceis no sonnet | Atalho `#profundo`; distribuição semanal; a regra "opus que não entrega → sonnet" continua | `politica.versao: 1` |
| A pergunta `tarefa` erra a associação | Retomada ou continuação na tarefa errada | Limiar 0,6 → `nova`; `@T-…` corrige; `/tarefas` mostra | `tarefas.modo: "continuacao"` |
| Troca para plugin (4.7) | Ganchos duplicados (manual + plugin) ou ausentes | A documentação diz que um handler idêntico em vários settings roda uma vez, mas o do plugin fica separado: tirar o manual **antes** de habilitar o plugin; conferir com `/hooks` | Restaurar o backup do settings global e desabilitar o plugin |
| Binário Rust diverge | Decisões diferentes das do Python | Paridade no corpus como portão | Uma linha no `hooks.json` volta ao Python |
| Formato do `asyncRewake` diferente do previsto mesmo depois da 1.6 | Despertar não aparece | O relatório continua saindo na próxima mensagem do dono (`relatorios_pendentes`), comportamento atual | `acordar_sessao: false` |

O kill switch geral continua sendo `modo off`, para o roteador. Para a continuidade:
`systemctl stop roteador-continuidade.timer`. O vigia reinicia o timer se ele cair, então
para pausar o vigia junto use `touch /var/lib/smartcore-vigia/pausado`.

---

## 9. Testes e verificação

Regra desta máquina: **nenhum teste roda localmente.** A validação local se limita a
revisão, leitura de logs registrados e checagem de sintaxe que não executa os ganchos
(`python3 -m py_compile`, `python3 -m json.tool` sobre os settings e a configuração).

| Fase | No CI (`job hooks` atual + jobs novos) | Só por leitura ou simulação |
|---|---|---|
| 1 | Testes unitários novos (seção 7) com `unittest` | Contar no `decisoes.jsonl` e no `log.jsonl` do VPS, depois do merge: linhas vazias = 0; `aviso_repetido_suprimido` sem alinhamento com notificações; primeiro `despertar_confirmado` |
| 2 | Executor falso em paralelo; `avaliar_roteador.py` com limiar de opus; tamanho do contexto | Distribuição de níveis da semana seguinte (script de leitura sobre o log) |
| 3 | Corpus do caso de 22/12; testes de `tarefas.py` (contador sob concorrência com `multiprocessing`) | `jq` sobre `execucao/*.json` (`tarefa_id` presente) |
| 4 | `claude plugin validate --strict`; instalação num diretório temporário; corpus pelo ponto de entrada; `grep` de dependência entre camadas | `/hooks` na sessão do VPS lista um conjunto só de ganchos |
| 5 | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, paridade Python × Rust, matriz de build, medição de partida | Uma semana de log sem `erro_gancho` |

O classificador **nunca** é chamado no CI: as respostas do Jev ficam gravadas no corpus. A
chave não existe no CI.

---

## 10. Decisões adotadas (no lugar de perguntas ao dono)

| Tema | Decisão | Motivo em uma linha |
|---|---|---|
| Linguagem | Python até a fase 4, Rust na fase 5 | O ganho do Rust é distribuição e estado tipado, e só compensa sobre um design já corrigido |
| Híbrido núcleo Rust + Python | Descartado | Mantém a dependência do interpretador e soma uma fronteira |
| Cliente HTTP em Rust | `ureq` 3 + rustls, sem tokio | Uma requisição por processo; runtime assíncrono só custa partida e tamanho |
| Distribuição | Plugin do Claude Code (`enabledPlugins` por projeto) | É o mecanismo oficial, com versão, `userConfig sensitive` e diretório de dados persistente |
| Repositório | Monorepo até o segundo projeto | Não manter dois repositórios sem consumidor |
| Publicação do binário | Matriz no CI existente, sem `dist` na v1 | Menos peças; `dist` fica como opção |
| Onde nasce o ID da tarefa | No roteador | É o único ponto que vê toda mensagem do dono |
| Escolha da tarefa | `choice` do classificador entre abertas + `nova`, limiar 0,6 | O erro custa uma tarefa a mais, não uma retomada errada |
| `skills_manuais` (defeito 9) | Renomear para `skills_com_stub` e criar lista explícita fora do classificador | O código mostra que o Jev deve poder escolher `commit-message` |
| Escalada por confiança | Só `simples → rotina` | O sinal nunca foi validado contra uma linha de base de dificuldade (Pishehvar et al., 2026) |
| Regras do dono | No `SessionStart` (inclusive `compact`) + lembrete de uma linha | Corta ~1,4 mil caracteres por mensagem sem perder a regra depois da compactação |
| Log em Rust | Escritor JSONL próprio, não `tracing-subscriber` | Formato idêntico ao Python e partida mínima |
| Canonização no dotcontext | Depois da aprovação do dono | O pedido é análise; a regra desta rodada era só um rascunho em `doc_dev/` |
| Docs `ureq.md` e `clap.md` | Criar na fase 5 | Mesma regra: só um rascunho nesta rodada |

---

## 11. O que não foi possível verificar

- **N1 na prática:** o bloqueio do prompt em outro projeto foi deduzido da documentação
  (código 2 bloqueia `UserPromptSubmit`) e da medição do código de saída do Python. Não foi
  reproduzido para não mexer em sessões vivas. Confirmar com uma sessão de teste em
  `/tmp` antes do item 1.3 (também confirma se `CLAUDE_PROJECT_DIR` é a pasta da sessão).
- **N2 / defeito 15:** em que forma o texto do `asyncRewake` chega à sessão. A documentação
  diz "system reminder", mas não diz se o `UserPromptSubmit` dispara. Validar numa sessão
  de teste na fase 1.
- **Se o `statusLine` recebe `session_id` no stdin:** campo presumido, conferir na
  documentação de statusline na fase 2.
- **Caso de 22/12, especialista que de fato parou:** o log não guarda o tipo dos
  subagentes de 20:31 e 20:43. A herança errada está provada; o tipo correto, não.
- **Qualidade do Jev para escolher entre títulos de tarefa:** não medida. Será medida no
  corpus da fase 3.
- **Divisão do `jev_ms` entre TLS e inferência:** não medida. Afeta só a estimativa de
  ganho de um processo residente, que não está no plano.
- **Versões exatas:** `ureq` 3.x e `clap` 4.x conferidas pela API na Context7, sem o
  número de patch. A versão mínima do Rust para `File::lock` e a versão atual do `dist`
  não foram confirmadas. Conferir no M5.2.
- **Executável sem extensão no Windows** (`hooks.json` único apontando para
  `bin/roteador-<alvo>`): não verificado se o Claude Code resolve `.exe` sozinho. Na
  dúvida, o `roteador instalar` grava o caminho certo por máquina em
  `${CLAUDE_PLUGIN_DATA}`. Decidir no M5.5.
