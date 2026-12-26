---
type: doc
name: tooling
description: Scripts, IDE settings, automation, and developer productivity tips
category: tooling
generated: 2026-05-29
status: filled
scaffoldVersion: "2.0.0"
---

## Tooling

## Build System

| Stack | Ferramenta | Comando principal |
|-------|-----------|------------------|
| Rust | Cargo workspace | `cargo build` / `cargo test` |
| Flutter | Flutter SDK + Dart | `flutter build windows` / `flutter run` |
| Python (IA) | uv | `uv run pytest` / `uv run python` |
| Ambientes | Docker Compose na VPS | `docker/stack/` (base + overlay) implantado por `infra/deploy/deploy.sh` — ver `doc_dev/runbooks/RUNBOOK_DEPLOY.md` |
| Contratos | `protoc` (gRPC) + `flatc` (FlatBuffers) | gerados no build (`tonic-build` no Rust; `grpcio` no Python) |
| FFI | flutter_rust_bridge | `flutter_rust_bridge_codegen` |

## Rust Toolchain

- `rustup` para gerenciar versões (`rust-toolchain.toml` na raiz quando criado).
- `cargo clippy -- -D warnings` e `cargo fmt --check` obrigatórios antes de commit.
- `sqlx` modo offline (`.sqlx/` versionado); `cargo sqlx prepare` após cada migration.
- Testes: unitários com `cargo test` em qualquer máquina; integração (Postgres/Redis) só na CI — não há túnel nem ambiente local. Portão: `node infra/ci-verde.mjs --esperar`.

## Flutter

- `flutter_rust_bridge` para FFI com `local_engine`.
- Código gerado (`*.g.dart`, `*.freezed.dart`) não é versionado; regenerar com `dart run build_runner build`.
- Build Windows: `flutter build windows --release`. Análise: `flutter analyze`.

## Python (ia_engine)

- Python 3.13+. Gerenciador: `uv`; `uv.lock` versionado.
- Stubs gRPC (`*_pb2.py`) não são versionados; gerados no build/CI.
- Linting: `ruff` + `pyright` (strict). Testes: `uv run pytest`.

## Ambientes (sem infraestrutura local)

Não há infraestrutura local: `docker/compose/data.yml` e o túnel SSH deixaram de existir.
Os dois ambientes rodam na VPS `srv1321059`, a partir de bundles por versão:

| Ambiente | Onde | Como chega |
|---|---|---|
| dev | `/opt/smartcore/dev/releases/current` | push na `dev` → `deploy-dev.yml` → `vX.Y.Z-beta.N` |
| prod | `/opt/smartcore/prod/releases/current` | tag `vX.Y.Z` → `deploy-prod.yml` (aprovação) |

Scripts: `infra/deploy/{bundle,deploy,smoke,rollback,promove-imagens,deploy-infra}.sh`
(um só script de deploy para os dois ambientes). Passo a passo:
`doc_dev/runbooks/RUNBOOK_DEPLOY.md`. Logs e métricas: Grafana (`grafana.smartcoreassistant.com.br`).

## Environment Variables

O arquivo de ambiente de cada ambiente é o secret `ENV_FILE_B64` do GitHub
Environment (`dev` / `prod`), materializado pelo deploy em
`/opt/smartcore/<env>/env/<env>.env`. `.env.example` (raiz) é a referência das
chaves; as obrigatórias estão em `infra/deploy/required-keys.{dev,prod}`.
Nunca commitar `.env`, `infra/.env.deploy` nem o conteúdo decodificado do secret.

## Roteador de modelo e seletor de skill (Claude Code)

O roteador é o plugin `roteador@roteador-claude` (motor em Rust, fonte em
`/opt/smartcore/ops/roteador-claude` no VPS). Os ganchos vêm do plugin, não do
`settings.json`. O gancho `UserPromptSubmit` faz até **duas** chamadas ao Jev por
mensagem e decide em código:

- **nível** (simples/rotina/difícil) → modelo do subagente (haiku/sonnet/opus);
- **especialista** entre os agentes de `.context/agents/` (ou `general-purpose`);
- **skill** da biblioteca única `.context/skills/` (ou nenhuma);
- **risco**, **continuação** da tarefa anterior e se o **entregável é texto**.

| Modo (`/roteador <modo>`) | O que faz |
|---|---|
| `skills` (padrão) | Só o seletor: injeta o caminho da skill escolhida; o Claude a lê. Não repete a instrução na mesma sessão. |
| `on` | Seletor + delegação: a sessão principal (no Haiku, `/model haiku`) é **só coordenadora** e delega ao especialista com `model:` do nível, passando o caminho da skill ao subagente. |
| `off` | Nada. |

`/roteador status` mostra o modo, se a chave chega ao gancho e a última decisão.

**Regra do dono** (`.claude/roteador/regras.md`, local e fora do git): nos modos `skills` e `on`,
toda mensagem do usuário que passa pelo roteador (todas, menos as que começam com
`>>` ou `/`) recebe também a regra de autonomia e conclusão: nada de
pergunta de decisão (dúvida técnica vai a um subagente de pesquisa, que escolhe a
opção mais robusta, com o motivo registrado em uma linha) e conclusão só depois de
executar tudo, conferir e revisar. As proibições de produção e de gasto continuam
valendo. A regra não muda a decisão do roteador. Vale para a sessão local e para a do
servidor, desde que cada máquina tenha o seu `regras.md`.

**Papel do coordenador** (injetado pelo plugin, só no modo `on`): em
toda decisão — qualquer nível, com ou sem skill, entregável texto ou não, continuação
ou não — a sessão principal não responde, não pesquisa, não edita e não executa nada
para atender à mensagem; toda interação, inclusive pergunta curta, vai a um subagente
com o `model` indicado, e a sessão principal só distribui, acompanha (SendMessage) e
devolve o resultado. Pesquisar, executar, conferir e revisar (da regra do dono) são
exigidos do subagente. Esse parágrafo não é repassado ao subagente. No modo `skills`
ele não entra, porque esse modo não delega. As exceções são o atalho `>>`,
pedido explícito do dono para a sessão principal responder direto, e a pergunta simples com a
sessão ainda pequena (limite em `/roteador direto <tokens|on|off>`).

**Atalhos** (no início da mensagem): `>>` passa direto; `#rapido`, `#padrao`,
`#profundo` forçam o nível; `$<slug>` força a skill; `/slug` (stub de comando) usa a
skill do comando e não roteia.

**Política** (`.claude/roteador.config.json`, versionado — ajuste aqui, não no código):
risco > 0,7 ou confiança do nível < 0,6 sobe um nível (máximo +1, teto opus);
continuação > 0,55 herda nível, especialista e skill (nunca desce); skill aceita com
chance > 0,5 e confiança ≥ 0,65, com desempate para pares parecidos
(test-generation×test-rust, code-review×pr-review, code-review×refactoring); skill nova
aceita vence a herdada. Fase PREVC ativa em `.context/workflow/status.yaml` → skill da
fase. Falha do Jev (timeout de 4 s, HTTP, chave ausente) → sonnet + general-purpose,
sem skill.

**Chave**: `TYPESAFE_API_KEY`, do bloco `env` do `~/.claude/settings.json` global (o
Claude Code a repassa ao gancho). Nunca no repositório nem no log.

**Estado local** (git-ignorado) em `.claude/roteador/`: `modo`, `decisoes.jsonl`
(rotação em 5 MB; mensagem mascarada e truncada), `status.txt` (texto pronto da linha de
status — o `statusLine` só faz `cat`, sem Python) e `catalogo.json` (cache por mtime).

**Atualização do plugin**: na pasta do projeto,
`claude plugin update roteador@roteador-claude --scope local`, e reabrir a sessão para os
ganchos recarregarem. `roteador versao` mostra motor e plugin; `roteador validar` confere a
biblioteca e a configuração. O comando `/roteador` chama `roteador modo`.

**Python que ficou** em `.claude/hooks/`: o `roteador.py` não é mais gancho. Continua no
repositório porque `continuidade.py` (usado pelo vigia), `validar_skills.py`,
`gerar_stubs_skills.py` e os testes do CI importam dele.

**Calibração** (versão em Python, histórica; no motor atual: `roteador avaliar`):
`py -3 .claude/hooks/avaliar_roteador.py` roda os casos de
`avaliar_casos.json` em modo seco e imprime a matriz de nível, o acerto de skill, a
continuação e as latências. Em 2026-10-01: nível 36/40 (os 4 erros para cima, nenhum
abaixo), skill 38/40, continuação 4/4, Jev ~365 ms (p95 ~405 ms), partida do processo
~80 ms (18% do total → manter em Python; portar para Rust só se passar de 30% ou 400 ms).

**Comandos de skill**: `.claude/commands/<slug>.md` são gerados por
`python3 .claude/hooks/gerar_stubs_skills.py` (Windows: `py -3`) a partir de `skills_manuais` na
configuração. Não editar à mão.

**Plugins e skills globais** (typesafe, anthropic-skills etc.) não passam pelo seletor e
continuam listados; desative os que não usa com `/plugin`.

### Continuidade após limite de uso

`.claude/hooks/continuidade.py` (biblioteca padrão; reaproveita o `mascarar` do roteador)
faz a sessão que parou por limite voltar sozinha, sem o coordenador intervir.

- **Detecção** — gancho `StopFailure` (o Claude Code o dispara no lugar do `Stop` quando o
  turno acaba em erro de API; `error` = `rate_limit`, `server_error`, ...; a saída é
  ignorada). Erros em `erros_retomaveis` (padrão `rate_limit` e `server_error`) marcam a
  sessão como `limite`. O horário de reset vem do transcript (`resetsAt` do último erro
  de API, formato interno, best-effort) ou do texto `resets 3:45pm (Fuso)`. Sem horário,
  a retomada segue com backoff a partir de 15 min. `UserPromptSubmit` guarda o último
  pedido (mascarado, 400 caracteres), e `Stop` marca a tarefa como concluída.
- **Agendador do sistema** (sobrevive ao fim da sessão, ao contrário de
  `CronCreate`/`ScheduleWakeup`/`/loop`, que só disparam com a sessão aberta): systemd
  timer `roteador-continuidade.timer` no VPS (**a cada 5 min**) e a tarefa
  `\SmartCore\RoteadorContinuidade` no Windows (**a cada 15 min**). A verificação é local, lê um JSON e não chama a API.
  Vencido o horário, roda `claude -p --resume <sessão> --output-format json "<[continuidade] …>"`:
  - **no lugar**, se nenhum processo segura a sessão;
  - com **`--fork-session`**, se a sessão está viva. É o caso do Remote Control, que
    roda `--print --sdk-url`. Duas escritas no mesmo transcript perdem mensagens.
    O dono acompanha a sessão original, não o fork: a instrução manda o fork abrir
    subagente novo (os da original não são retomáveis de lá) e terminar com o relatório
    final completo. **O relatório não vai por `SendMessage`**: em 16/12 o envio pelo ID
    foi recusado e em 17/12 o envio pelo nome voltou `success: true`, mas a original
    **reteve** a mensagem: o fork roda em `bypassPermissions`, ela em outro modo, e o Claude
    Code segura o envio entre modos diferentes até o dono aprovar. O verificador
    guarda a resposta final do fork (`result` do `claude -p`, mascarada, até 5.000
    caracteres) em `estado.json` → `relatorios` (log `relatorio_enfileirado`), e o gancho
    `UserPromptSubmit`/`SessionStart` da sessão original o injeta na próxima mensagem do
    dono (se ela ainda não tiver sido acordada, ver abaixo), antes dos avisos, e marca como entregue (`relatorio_entregue`). Se a original
    não tiver mais processo vivo, a próxima sessão aberta no mesmo projeto recebe. Vale
    também para a nova tentativa no lugar de uma sessão nascida de fork (destino =
    `origem`). Reenvio à mão: `continuidade.py --entregar-relatorio <sessão> <arquivo>`;
    pendentes aparecem no `--status`. O nome da sessão (`nome`/`origem_nome`) fica só
    para identificação.
    Retorno de subagente, notificação de tarefa e mensagem de outra sessão não
    substituem o "último pedido" registrado.
  - **A sessão aberta é acordada** ao fim da retomada: o verificador grava
    `sinais/<sessão>`, e o gancho `FileChanged` com `asyncRewake` (registrado no
    `.claude/settings.json` do projeto) sai com código 2 e abre um turno que só apresenta o
    relatório (log `sessao_acordada`). A lista vigiada (`watchPaths`) vem do `SessionStart`
    e do `CwdChanged`, porque um `cd` a esvazia. O sinal se repete a cada verificação
    enquanto houver relatório pendente (até 24 h). Não acorda sessão ocupada
    (`despertar_adiado`), parada por limite ou retomando. Tetos: 4 despertares por hora e
    3 por relatório; limite nesse turno devolve o relatório à fila (`despertar_falhou`) e
    **não** abre retomada. Desligar: `{"acordar_sessao": false}` no `config.json`.
    Sessão aberta antes desta versão só passa a vigiar depois de reaberta ou compactada.
  - **Sessão interativa viva** (`entrypoint` `cli`): primeiro uma carência de 20 min
    para o auto-continue nativo. A notificação `quota_auto_resume_fired` ou o
    transcript andando cancelam a nossa retomada.
- **Sem loop**: até `max_tentativas` (6), teto de `teto_horas` (30 h) desde a primeira
  detecção (um reset além do teto desiste na hora) e timeout de 4 h por retomada. Só
  limite de novo (ou timeout) volta para a fila; outra falha (binário ausente, sessão não
  encontrada) vira `falha` com o motivo no aviso. Uma só verificação por vez (trava do SO,
  `flock`/`msvcrt`, solta sozinha se o processo morre, + `oneshot`/`IgnoreNew`). A
  retomada roda na pasta em que a sessão nasceu (`cwd_projeto`). No Windows, só com o
  `claude.exe` nativo: um `claude.cmd` passaria o pedido pelo `cmd.exe`.
- **Sinal de vida**: avisos injetados na próxima mensagem ou `SessionStart` de qualquer
  sessão do mesmo diretório (limite detectado, retomada iniciada ou terminada,
  desistência, e agendador sem rodar há mais de 45 min com sessão esperando). Também
  vão para `log.jsonl`, para o journal (`journalctl -u roteador-continuidade`) e para a
  segunda linha da statusline. `notificar_cmd` (opcional) recebe cada aviso no stdin.
- **Estado** em `~/.claude/roteador-continuidade/`: `estado.json`, `log.jsonl` (rotação
  em 1 MB), `status.txt` e `config.json` opcional, que sobrepõe os padrões de `PADRAO`
  no script. Não guarda segredo nem token.
- **Comandos**: `continuidade.py --status`, `--verificar --seco` (diz o que faria) e
  `--registrar-hooks <settings.json>` (idempotente, com backup).

**No VPS, o verificador é o motor em Rust**: o drop-in
`/etc/systemd/system/roteador-continuidade.service.d/10-motor-rust.conf` troca o
`ExecStart` por `roteador verificar`, e o `20-killmode.conf` usa `KillMode=process` para o
systemd não encerrar a retomada destacada. **Não rode os instaladores abaixo com o plugin
ativo**: eles registram os ganchos em Python e cada evento seria tratado duas vezes.

**Instalação da versão em Python** (valida com `py_compile` + `--status` + `--verificar --seco` antes de ativar):

- VPS: `git -C /opt/smartcore/ops/smart-core-assistant-v2 pull --ff-only origin dev` e
  `bash smart-agent-config/scripts/continuidade/instalar-vps.sh`. O script registra os
  ganchos no `/root/.claude/settings.json` (onde está o roteador) e instala as unidades.
  A retomada roda como root em `bypassPermissions` com `IS_SANDBOX=1`, a mesma decisão do
  `claude-rc`. Backup em `/root/.claude/backups/continuidade-<data>/`.
- Windows: `pwsh smart-agent-config/scripts/continuidade/instalar-windows.ps1`. O script
  registra os ganchos no `.claude/settings.local.json` do projeto (onde está o roteador
  local) e cria a tarefa com `pyw`, sem janela. A permissão segue o `defaultMode` do
  `~/.claude/settings.json`. `-SoValidar` só valida e `-Remover` tira a tarefa.

**Limites conhecidos**: depende de o host estar ligado (o PC dormindo não retoma, e o
`StartWhenAvailable` roda no despertar). No fork, a conversa do Remote Control não mostra a
continuação ao vivo; ao fim, a sessão é acordada com o relatório. A
retomada consome o limite renovado.

### Vigia dos serviços críticos do VPS

`scripts/continuidade/vigia.py` (biblioteca padrão; instalado em `/usr/local/lib/smartcore-vigia/`), disparado pelo
`smartcore-vigia.timer` **a cada 5 min** (`*:2/5`, defasado da continuidade). Cada ciclo é
local (systemctl, `docker ps`, leitura de JSON), leva segundos e não chama a API.

- **Units críticas — reinicia**: `roteador-continuidade.timer`, `claude-rc.service`,
  `docker.service` e o runner (`actions.runner.*.service`). Inativa ou em falha →
  `systemctl restart` (em `failed`, antes um `reset-failed`, senão o `start-limit-hit`
  recusa o restart), no máximo **3 vezes por hora por unit**; depois disso só registra
  (uma vez por hora). Estados transitórios (`activating`…) esperam o próximo ciclo; unit
  `disabled`/`masked` (desligada de propósito) não é religada. O
  `roteador-continuidade.service` é `oneshot` (`inactive` entre execuções é saudável): em
  `failed` recebe só `reset-failed`, e o timer o roda de novo.
- **Containers — só registra**: `unhealthy`, `restarting`, `dead` e `exited` com código
  diferente de zero nos projetos `smart-core*` e `releases-stack`, na mudança de estado
  (aparece/normaliza). O vigia **nunca** reinicia nem derruba container, nem de prod nem
  de dev: quem age é o deploy ou o dono.
- **Execuções ponta a ponta — avisa, não retoma**: `execucao/*.json` em `em_andamento` sem
  progresso há mais de **30 min** (progresso = o mais recente entre `atualizado_em`, a
  última escrita nos transcripts da sessão e do subagente registrados e a de qualquer
  transcript que tenha gravado passo da execução, ou de outra na mesma branch, com
  `iniciar`/`passo`/`retomada`; só citar ou `verificar` não conta) vira aviso pelo
  canal da continuidade (`continuidade.avisar`: próxima mensagem/`SessionStart` das sessões
  do projeto, `log.jsonl` dela e journal). Um aviso por parada, relembrado a cada 6 h.
  Se a sessão da execução já está em `limite`/`retomando`, fica com a continuidade, que
  é o **único retomador** (dois processos escrevendo no mesmo transcript perdem mensagens).
  `aguardando_dono`, `bloqueado` e `concluido` não são vigiados.
- **Continuidade atrasada**: timer `active` mas `ultima_verificacao` com mais de 20 min
  vira evento `continuidade_atrasada`. Com o serviço em `activating` (retomada em curso,
  que pode levar horas) não há atraso.
- **Onde ver**: `python3 /usr/local/lib/smartcore-vigia/vigia.py --status` (resumo do último ciclo +
  últimos eventos), `/var/lib/smartcore-vigia/log.jsonl` (eventos, 600, rotação em 1 MB),
  `journalctl -u smartcore-vigia -n 50` e `systemctl list-timers smartcore-vigia.timer`.
- **Pausar** (manutenção em que algo deve ficar parado): `touch /var/lib/smartcore-vigia/pausado`
  (segue registrando, não reinicia); `rm` para voltar. Parar de vez:
  `systemctl disable --now smartcore-vigia.timer`.
- **Instalação** (root, fora do pipeline de prod): de qualquer checkout atualizado da `dev`
  (o espelho ou um worktree), `bash smart-agent-config/scripts/continuidade/instalar-vigia-vps.sh`
  (`--so-validar` só roda testes, ciclo seco e `systemd-analyze verify`). O script copia o
  `vigia.py` para `/usr/local/lib/smartcore-vigia/`: o espelho pode estar na branch de outra
  tarefa, sem o arquivo. Do espelho a unit só usa o `continuidade.py` e os estados de execução
  (`SMARTCORE_AGENT_CONFIG`). Mudou o `vigia.py`? Rode o instalador de novo. Backup do que
  substitui em `/root/.claude/backups/vigia-<data>/`.

### Estado da execução ponta a ponta e retomada da tarefa

A continuidade reabre a *conversa*; `.claude/hooks/execucao.py` guarda o estado da
*tarefa* (plano 41 §12, `doc_dev/planejamento/41-plano-roteamento-skills-ferramentas-externas.md`).

- **Onde**: `.claude/roteador/execucao/<slug>.json` (ignorado pelo git, local à máquina;
  `ROTEADOR_EXECUCAO_DIR` muda o local) e o histórico em `execucao/log.jsonl`, com o texto
  livre mascarado pela regra do roteador. Gravação atômica.
- **Passos**: `planejado`, `branch_criada`, `implementado`, `push`, `ci_branch`, `review`,
  `merge`, `ci_dev`, `deploy_dev`, `relatorio`. Situação: `em_andamento`, `bloqueado`
  (mais de 3 tentativas de correção do CI), `aguardando_dono` (relatório entregue) ou
  `concluido`.
- **Uso**: `iniciar <slug> --pedido … --branch …`, `passo <slug> <passo> [--sha … --run-ci-branch …
  --tentativa-ci]` logo depois de concluir cada passo, `status`, `pendentes` e
  `verificar <slug>`. O `verificar` consulta o git e o GitHub (`ls-remote`,
  `merge-base --is-ancestor`, `gh run list`, `git tag --contains`), avança o que já
  aconteceu, aceita o run verde de um commit descendente quando o do nosso foi cancelado
  (o `ci.yml` cancela o run anterior da mesma branch) e aponta divergências. Só consulta:
  nunca faz push, merge nem rerun.
- **Retomada**: mensagem que começa com `[continuidade]` (a instrução do verificador da
  continuidade) não passa pelo Jev; o roteador herda a última decisão da sessão sem
  limite de janela (ou a da sessão de origem, no `--fork-session`) e manda rodar
  `execucao.py verificar` antes de agir. O `SessionStart` do `continuidade.py` lista as
  execuções pendentes para sessões abertas dentro do repositório.
- **Instrução por execução (caso de 10/12)**: a instrução da retomada lista cada
  execução `em_andamento` (não `bloqueado`, `aguardando_dono` nem `concluido`) e manda
  reabrir um subagente por execução, ou por `grupo` (`execucao.py grupo <slug> <grupo>
  --especialista … --modelo …`), com o mesmo especialista e modelo, **em primeiro plano**:
  o `claude -p` encerra o que ficou em segundo plano 10 min depois do último turno, com
  código 0. Como a instrução nem sempre é seguida (22/12), o verificador também estende essa
  espera (`CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS`) até 10 min antes do timeout da retomada.
  A primeira ação do subagente é `execucao.py retomada <slug> --especialista … --modelo …
  --sessao …`, a prova de que a instrução chegou. Se a sessão termina "ok" sem esse
  registro para alguma execução listada, o verificador avisa "NÃO encaminhou" e tenta de
  novo em `intervalo_min`, na mesma janela (quem já confirmou não recebe de novo), até
  `max_tentativas`. Em 10/12 só o "último pedido" (monitoramento) seguiu, em segundo
  plano, e as fotos de perfil nunca receberam instrução.
  Só entram as execuções da sessão que parou (`session_id` gravado no `iniciar`, ou o da
  original do fork); sem dono gravado, fica de fora a que alguém avançou depois do limite.
  Confirmação sem nenhum passo avançado gera alerta no aviso (subagente morto cedo).

### Entrega contínua e correções de coordenação (plano 41, E3)

- **Skill `entrega-continua`** (`.context/skills/entrega-continua/SKILL.md`, fora do Jev pelo
  prefixo `entrega-`): o pipeline do pedido ao merge na `dev` e ao relatório de aprovação
  para prod, com o estado de cada passo no `execucao.py`, limite de 3 tentativas de CI,
  regra do run cancelado e do deploy sem implantar. O roteador anexa o caminho dela quando
  o entregável é código (modo `on`) ou quando há execução `em_andamento`/`bloqueado`.
- **Gatilhos dos pares**: gatilho de até 3 letras (`pr`) só casa como palavra inteira; os
  demais, no início de uma palavra (antes era substring: `pr` casava com `prod`).
- **Especialista**: quando o Jev devolve `general-purpose` (ou não tem confiança), vale o
  `skill_para_especialista` da skill escolhida; numa continuação, outro especialista com
  confiança ≥ 0,8 (`TROCA_ESPECIALISTA_CONTINUACAO`, sobreposto por
  `limiares.troca_especialista_continuacao`) vence a herança. A decisão registra
  `especialista_motivo` (`continuacao`, `jev`, `skill` ou `fallback`).
- **Review**: a regra do dono cita `.context/skills/code-review/SKILL.md`, para não confundir
  com a `/code-review` nativa do Claude Code.

### Guardrails de produção (PreToolUse)

`.claude/hooks/guardrails.py`, registrado no `.claude/settings.json` do projeto
(`PreToolUse`, matcher `Bash|mcp__dotcontext__sync|mcp__github__.*`). Não roteia: nega,
com o motivo, o que o dono reservou para si, inclusive nas retomadas sem humano
(`bypassPermissions`). Nega: criar/apagar/enviar a tag de produção `vX.Y.Z` (inclusive
`git push --tags/--follow-tags`, `gh release create`, `gh api` em `refs/tags/vX.Y.Z`);
`gh workflow run deploy-prod|rollback-prod|deploy-infra`; aprovar `pending_deployments`;
`git push --force`/`+refspec`/`--delete` em `main`/`dev` ou com destino implícito;
`docker compose … down -v` e `docker volume rm|prune` da prod; `DROP DATABASE`/`dropdb`
contra a prod; `sync exportContext|exportAgents` sem `skipSkills: true`. Permite push
comum, tags `-beta`/`-rc` e `docker system prune`. Analisa `bash -c`, `ssh host '…'`,
`sudo`, `eval` e várias linhas. Falha aberta; negações em
`.claude/roteador/guardrails.jsonl` (mascaradas). Só vale para sessões cujo projeto é
`smart-agent-config/` (é onde o `settings.json` é lido).

### Validação no CI (job `agent-config`)

O job `agent-config` do `.github/workflows/ci.yml` roda, a partir de `smart-agent-config/`:
`python3 -m unittest discover -s .claude/hooks -p 'test_*.py'` (testes dos ganchos, só
biblioteca padrão e sem rede), `python3 .claude/hooks/validar_skills.py` (frontmatter de
uma linha, slugs e especialistas citados na configuração existem, sem cópia da biblioteca,
payload de descrições ao Jev até 2.700 caracteres) e
`python3 .claude/hooks/gerar_stubs_skills.py --check` (stubs de `.claude/commands/` em
sincronia). No Windows, `py -3` no lugar de `python3`.

## Related Resources

- [Development Workflow](development-workflow.md)
- [Project Overview](project-overview.md)
