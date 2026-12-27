# Plano completo: fechamento das pendências da v2

Slug `fechamento-completo-v2` · 27/12/2026 · base `dev` em `decf81dc` (`v0.2.5-beta.63`). Checklist em [checklist.md](./checklist.md).
Este documento é plano: nenhuma etapa abaixo foi executada.
Revisado em 27/12 por agente independente: 15 achados, todos corrigidos.
IDs: `A` e `B` são do balanço de 27/12; `X` são pontos novos. "Plano N9" a "Plano N13" são os planos antigos.
A migração 0078 reúne B3, A21 e o texto do B23 em uma branch só, para não ser editada depois de aplicada.

## 1. Estado conferido em 27/12/2026

- CI e deploy da `dev` verdes. O CI da `main` está vermelho por dois motivos: `clippy` com o Rust em canal flutuante (`server/rust-toolchain.toml`) e 8 avisos RustSec. Os dois somem quando a `main` avançar.
- Produção na `v0.2.4`, sem empresa nem mensagem. 0 PRs, 0 issues, 0 alertas ativos, nenhum container com falha.
- São **20** migrações novas em relação à `main` (o balanço dizia 21). Com as 0077 e 0078 deste plano, serão 22.
- O deploy de infra do PR 22 (run 52128383102) espera aprovação.
- A mídia expira em 30 dias (`server/apps/worker/src/scheduler.rs`). Mídia de cliente ainda guardada e sem análise: 247 áudios (177 de 27/11 a 11/12 e 70 de 15 a 19/12), 28 imagens (7, 3 e 18, esta última parte de 22 e 23/12) e 1 vídeo. Documentos não passam pela IA, por projeto.
- Os 4 "telefones" do A7 são identificadores internos do WhatsApp (LID), com número real conhecido no banco do Evolution.
- **Incidente de 27/12:** durante a pesquisa deste plano, a chave privada do MCP da dev e telefones de clientes apareceram no registro local da sessão (`/root/.claude/projects/...`, pasta 700, só root). Nada saiu do servidor pelas ferramentas usadas, mas o conteúdo passou pela conversa do assistente. X1 trata.

## 2. Regras que valem em todas as etapas

1. Nada de build ou teste no servidor: só CI. Consultas, backup, restauração e `docker update` são operação e podem.
2. Tag `vX.Y.Z` e aprovação do environment `prod` só com pedido direto do dono. RC pode ser feito pelo agente.
3. Não apagar dado de produção. Não contratar recurso pago. Não expor segredo: comparar só nomes de chave ou hash.
4. Uma branch por item (`fix/`, `feature/`, `infra/`), a partir da `dev`; CI verde; revisão por `code-reviewer`; merge na `dev`; conferir a beta. Só documentação vai com `[skip ci]`.
5. Comentários em pt-br; commits sem auto-referência. Correção em Python vale para `ia_engine` e `ia_engine_jev`.
6. Migração aplicada não se edita. Numeração: 0077 (mídia), 0078 (configuração), próximas livres para o resto.
7. Mudança de secret: copiar com `umask 077`, guardar backup em `/root/backups/`, comparar nomes de chave, `gh secret set`, apagar o temporário. Vale no deploy seguinte.
8. Falhou o aceite: reverter o merge (ou o passo de rollback da tabela), registrar em `PENDENCIAS.md` e corrigir em branch nova.

Rollback padrão, quando a tabela diz "revert": `git revert -m 1 <merge>`, push na `dev`, deploy automático. Modelos sugeridos: O = opus, S = sonnet, H = haiku.

## 3. Etapas

### F0. Imediato

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| X2 | **Primeiro de todos:** o descarte de 30 dias já alcançou a mídia de 27/11 e avança a cada dia. Dump; `tenants_plan.retention_days=45` no plano da empresa da dev (vale no próximo ciclo, sem deploy). Voltar a NULL após B6 | Mídia de 28/11 ainda presente em 30/12. O que tiver vencido antes da execução é registrado como perdido | Guarda 15 dias a mais, só na dev. Volta: NULL | database-specialist (S) | nada |
| X1 | Gerar novo par RS256 (`openssl`), trocar `MCP_OAUTH_PRIVATE_KEY_PEM` e `MCP_OAUTH_PUBLIC_KEY_PEM` no `ENV_FILE_B64` da dev; o deploy sai com o merge do X4 (`server/**`). Remover as cópias antigas: `/opt/smartcore/dev/env/mcp_oauth_key*.pem`, os `dev.env.bak-*` de 12/09, 04/10 e 16/12, `docker/dev/.env.bak-20261012`; trocar o valor em `docker/dev/.env`. Apagar das transcrições locais a chave e os telefones, com as sessões encerradas. Isto substitui a decisão 6 do `PENDENCIAS.md` só para o par do MCP | Token antigo recusado; login novo do MCP funciona; script compara o corpo da chave antiga, sem imprimir, e conta 0 ocorrências | Clientes MCP da dev refazem o login. Volta: gerar outro par, nunca a chave exposta | security-auditor (O) | X4 para o deploy |
| A25 | Dono aprova o run 52128383102 | Run verde | Se não aprovar, a release leva a mesma mudança (A10) | dono | nada |
| B31 | Conferir recriação do promtail, telefone mascarado em log novo do Evolution, containers saudáveis | Consulta no Loki com `***` e sem número inteiro | Volta: bundle anterior de observabilidade | devops-specialist (H) | A25 ou A10 |
| B1, B29 | Atualizar `doc_dev/PENDENCIAS.md`: resolvidos, novos itens, link deste plano, tetos (Google US$ 10 com aviso em 5; Maritaca R$ 50; Jev US$ 5; OpenAI e Groq US$ 3). Repetir os tetos em `.context/docs/security.md`. Encerrar no roteador os 19 registros "aguardando o dono" já resolvidos | `execucao pendentes` só com trabalho real | Nenhum | documentation-writer (H) | nada |
| B4 | `docker update --memory 128m --memory-swap 128m smart-core-site-site-1` | `inspect` = 134217728; site em 200 | Volta: `--memory 0 --memory-swap 0` | devops-specialist (H) | nada |
| B21 | Dump; apagar `GOOGLE_API_KEY_FREE` por `DeleteCoreSetting`; o mesmo com `HUGGINGFACE_API_KEY` se a busca no código não achar uso | Chaves ausentes; IA responde | Volta: regravar do dump | database-specialist (S) | nada |
| A20 | `smart-agent-config/CLAUDE.md`: 8 links para `./.context/docs/X.md`; trocar "Auto-generated" por aviso de arquivo mantido à mão; mesmo ajuste no `AGENTS.md`. `/root/.claude/CLAUDE.md`: retirar o parágrafo que manda apagar `infra/PLANO_OBSERVABILIDADE.md`. Encurtar para 400 caracteres as descrições das skills `plan-restructuring` e `test-rust` | Todos os links abrem; `roteador validar` sem aviso | Volta: git e backup | documentation-writer (S) | nada |
| B2 | Rodar `medir_sugestao.py` contra o `ia_engine` da dev | Aprova com: mediana até 1,5 s; p95 até 3 s; 27 de 30 frases boas; 0 número ou link alterado; 0 erro | Custo mínimo na Maritaca | ai-specialist (S) | nada |
| A15 | Aprovado: modo `desligada` na empresa da dev (cada atendente liga); padrão global continua `bloqueada`. Reprovado: manter `bloqueada` e registrar os números | Modo gravado e auditado | Volta: `bloqueada` | ai-specialist (S) | B2 |
| B26 | Fechar o plano 43 e o workflow de encaminhamento em `wt-docs` | Nenhum plano entregue em fase E | Nenhum | documentation-writer (H) | nada |
| X3 | Dono roda o roteiro da seção 6 na máquina local | Busca sem URL com senha nem token; token antigo revogado | Nenhum para produção | dono | nada |
| A1 | Login do dono no VPS | Validade nova na credencial | Sem isso, as sessões param em 11/01/2027 | dono | nada |

### F1. CI e entrega

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| X4 | Fixar em `server/rust-toolchain.toml` e nos workflows a versão que passa hoje na `dev` | CI verde duas vezes seguidas | revert | devops-specialist (S) | nada |
| X5 | Subir as actions para versões em Node 24; `.github/dependabot.yml` (actions, cargo, pip, pub), semanal e agrupado; ligar alertas; reduzir o cache | Sem aviso de Node 20; ensaio `ci/release-windows-*` verde | revert | devops-specialist (S) | X4 |
| X6 | `ci.yml`: tirar `continue-on-error` da auditoria, com exceções datadas em `server/.cargo/audit.toml`; `pip-audit`, checagem do pub e `trivy` (falha só em crítico com correção) | Job bloqueia aviso novo | Aviso externo pode travar o CI: exceção com prazo de 30 dias | security-auditor (S) | X4 |
| B7 | `release-windows.yml`: conferir token e `/health` no início, com repetição; publicar no feed antes da GitHub Release; ler o feed e exigir a versão; trocar os dois `exit 0` por `exit 1` | Ensaio sem token falha; com token, passa | revert | devops-specialist (S) | X5 |
| X7 | Canal estável: environment `production-windows` com o dono como revisor; tag só em commit com CI verde; token próprio; `packId` `SmartCoreAssistant` (o beta mantém `SmartCoreTenant`); `control_plane/src/releases.rs` aceita `stable`; `releases_server` separa token por canal; ruleset para `win-v*` | Testes: token beta recusado no estável; canal aceito | Estável ainda vazio, sem usuário afetado. revert | devops-specialist (O) | B7 |
| X8 | `infra/deploy/deploy.sh`: se houve migração e o smoke falhar, parar com instrução de restauração em vez de subir imagem que o sqlx recusa. Extrair o `gate-origem` para script com teste | Testes de shell: com e sem migração; tag estável, fora da `main` e sem beta | revert | devops-specialist (O) | nada |
| X9 | `runtime_api/src/grpc_web.rs`: trocar `mirror_request` por lista `GRPC_WEB_ORIGENS_PERMITIDAS`, com o domínio do ambiente como padrão; `init_telemetry` lê `SMARTCORE_ENV` nos serviços | Teste de origem aceita e recusada; painel admin abre na dev | Origem esquecida trava a web: volta pela variável | backend-specialist (S) | nada |

### F2. Mídia

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| B10 | `shared/media.py` nos dois motores: erro com tipo e status, `from None`; `httpx` em nível WARNING; `promtail-config.yml`: mascarar `X-Amz-Signature`, `Credential` e `Security-Token` | `pytest`: URL ausente da exceção e do log | revert; a parte do coletor vale com A10 | security-auditor (S) | nada |
| B5 | `falha_provedor.py`: `ProviderSemCreditoError` com FAILED_PRECONDITION, sem repetição. Contadores `smartcore_ia_provedor_falha_total{rpc,provedor,motivo}` e `smartcore_midia_analise_total{tipo,resultado}`. `worker/src/main.rs`: auditar `midia.analise_falhou`. `rules.yml`: sem crédito ou credencial acima de 0 em 10 min; 3 falhas de mídia em 30 min | Testes para 401, 402, 429 e para "analisada" não sair em falha | revert; alertas valem com A10 | ai-specialist (O) | B10 |
| B6 | Migração `0077` (estado, tentativas, próxima tentativa, índice parcial). Tick no `scheduler.rs`: lote de 5, `SKIP LOCKED`, esperas de 5 min, 30 min, 2 h, 12 h e 24 h, até 5 tentativas. Grava só se a análise estiver vazia. Não responde ao cliente nem recalcula sentimento. Reprocessar na dev **todos** os áudios, imagens e vídeos ainda guardados sem análise, dos mais antigos aos mais novos; começar por 1 imagem e 1 áudio (confirma o crédito) | Testes: idempotente, ignora expirada, zero envios de WhatsApp. Na dev: contagem sem análise cai a zero, salvo falha definitiva registrada. Depois, X2 volta a 30 | `SMARTCORE_MIDIA_REANALISE=false`; colunas só somam | backend-specialist (O) | B5, X2; antes de 11/01 |

### F3. IA

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| B12 | `docker-compose.base.yml`: trocar `env_file` por `environment` nos dois motores: `REDIS_URL`, `GRPC_HOST`, `GRPC_PORT`, `GRPC_MAX_WORKERS`, `GRPC_GRACE_SECONDS`, `TRANSCRIPTION_ENABLED`, `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_SERVICE_NAMESPACE`, `SMARTCORE_ENV`, `LOG_LEVEL`, `SMARTCORE_LOG_FORMAT`; no Jev, também `JEV_REQ_POR_MINUTO` e `TYPESAFE_API_KEY` vazia. Tirar as chaves do MCP do worker | CI compara `compose config` com a lista; áudio transcrito na dev | Variável esquecida desliga função: revert | ai-specialist (O) | nada |
| B3 | Migração `0078`, em uma branch com A21 e o texto do B23; só onde o valor ainda é o padrão antigo: texto `S5-br-sp`; reserva `gemini-3.5-flash-lite`; mídia `gemini-3.5-flash-lite`; transcrição Groq `whisper-large-v3-turbo`; embedding mantido. Remover a flag `chat_gpt_4o` e corrigir a descrição da 0075 por UPDATE. Trocar o rótulo em `tenant_config_page.dart` | Teste em banco novo e com valor personalizado preservado | Produção sem uso hoje. Volta: UPDATE por tela | database-specialist (S) | B25 |
| B17 | `config_tenant` e `models.py`: herdar o par provedor e modelo; provedor vazio ou desconhecido é erro, não OpenAI; reserva com outro par quando o principal for o Google. Esvaziar na dev os modelos `gemini-*` da configuração do Jev | Testes da tabela de combinações; escalada na dev usa `S5-br-sp` | Publicador e motores mudam juntos. revert | ai-specialist (O) | B3 |
| B15 | `worker/src/main.rs`: falha do embedding vira aviso, contador `smartcore_ia_sem_base_total` e resposta sem base | Teste: embedding falha e `responder` é chamado | revert | backend-specialist (S) | nada |
| B16 | Prazos da seção 5. Repetir só `Unavailable` que voltou em menos de 1 s. Jev só escala com 6 s livres | Testes com relógio pausado; pior caso da resposta dentro do orçamento | revert | ai-specialist (O) | B15 |
| B18, A13 | `VISION_RESERVA_PROVIDER` e `VISION_RESERVA_MODEL`: Google, `gemini-2.5-flash-lite` (já usado na dev); OpenAI aceita por configuração, desligada | Teste: principal falha, reserva responde; 402 não usa a reserva e cai em B6 | Desligar pela configuração | ai-specialist (S) | B5 |
| B19, A14 | Reserva da transcrição no Google; teste sintético com ogg/opus. Se o formato for recusado, a reserva fica desligada e vale a repetição do B6. Código OpenAI: `gpt-transcribe`, no lugar de `gpt-4o-mini-transcribe` | Teste com falha da Groq | Desligar pela configuração | ai-specialist (S) | B5; antes de 26/02/2027 |
| B20 | Contar tokens em todas as chamadas, com `provedor` e função; áudio em segundos. Alerta do Jev em 4 milhões por 24 h; alerta em 80% de cada teto, pelo preço registrado em B29 | Painel mostra todas as funções; testes do contador | revert | ai-specialist (S) | B29 |
| B13 | Mascarar no resumo de transcrição (com restauração), no sentimento e no texto de busca. Não mascarar resposta do robô, extração, imagem nem áudio, com o motivo em `security.md` | Testes com telefone, documento e e-mail fictícios | revert | ai-specialist (S) | B16 |
| B22, B23 | `transcribe_datasource.py` lê o prompt da empresa; vazio mantém o padrão. Corrigir textos em `config_avancada_form.dart`, `security.md`, planos 46 e 48 e `responder_jev` | Teste do prompt; busca por "cota gratuita" sem afirmação vencida | revert | ai-specialist (H) | nada |
| A16, A17, A24 | Registrar em `security.md`: só `-br-sp`, retenção de 30 dias e LGPD no acordo público da Maritaca, sem compra de créditos (limite de 60 por minuto); Gemini pago para mídia. Em `PENDENCIAS.md`: C5 encerrado | Texto publicado | Nenhum | documentation-writer (H) | nada |

### F4. Dados, permissões e backup

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| A19 | `data_postgres` (`mensagens.rs`, `adapters/atendimento.rs`, listagem anterior) e `runtime_api` (`GetThread` envia o acesso por fluxo) | Testes: outro fluxo negado; responsável, administrador e worker permitidos; sem fluxo exige `atendimentos:read` | Atendente perde acesso indevido: revert | backend-specialist (O) | nada |
| B25, A21 | Consultar vínculos ativos sem `module_permissions` (medido: 0). B25 roda **antes** de B3; A21 é entregue com B3: a `0078` grava `AUTH_FALLBACK_ROLE_HABILITADO=false` se ausente | Contagem 0; teste: usuário sem permissão explícita fica só com leitura | Volta: gravar `true` | database-specialist (S) | B25: nada; A21: junto de B3 |
| A7 | Dump; comando administrativo único usa `uniao::juntar`, com o contato de número real como principal; gravar o LID em `whatsapp_contact.lid`; validar LID na entrada, sem apertar a regra de números estrangeiros | 0 contatos ativos com 14 dígitos ou mais; teste de LID | `desfazer` da união. Se um LID não tiver par, manter como está e marcar | database-specialist (O) | nada |
| B11 | `infra/provision-db-role.sh`: trocar o bloco `DO` por `format` com `\gexec` (hoje falha). Testar no CI. Rodar na dev, trocar `DATABASE_URL` no secret, deploy, 48 h de observação | `pg_stat_activity` com `smartcore_app_rt`; consulta sem empresa devolve 0 linhas; nenhum `permission denied` | Volta: URL antiga e redeploy | database-specialist (O) | nada |
| B14 | Código agora, aceite em F8 (após A10). Serviço `pg_backup_evolution` em `docker/evolution/compose.yml`, com `evogo_auth` e `evogo_users`, a cada 24 h, 14 dias, 128 MB; `deploy-infra.sh` leva `docker/backup` | Dois dumps válidos em `pg_restore --list` | Restauração antiga pode pedir novo pareamento. Vale com A10 | devops-specialist (S) | nada |
| A18 | `enviar_remoto.sh`: `rclone crypt` no bucket atual, prefixo `backups-db/<env>/`; retenção por `rclone delete --min-age` (90 d na produção, 14 d na dev) restrita ao prefixo; aviso acima de 5 GB. `prod.vars`: `BACKUP_REMOTO=1` e `BACKUP_INTERVALO_SEGUNDOS=21600`; `dev.vars`: `BACKUP_REMOTO=1` (os `.vars` vencem o secret). Secret: `COMPOSE_PROFILES` (`dev,backup-remoto` e `backup-remoto`), bucket, endpoint, credencial e senha do crypt. Envio próprio para os dumps do Evolution, na stack dele. Conferir antes, por requisição anônima, que o bucket não é público | Baixar, decifrar e listar um dump; teste no CI com MinIO, provando que nada fora do prefixo é apagado | Dev e produção dividem bucket e credencial (M12): o crypt protege o sigilo, não a exclusão; risco aceito. Se o bucket for público ou passar de 5 GB, enviar só a produção, já cifrada. Volta: `BACKUP_REMOTO=0` no `.vars` | devops-specialist (O) | nada |
| X10 | Restaurar em container descartável no servidor, sem porta e com nome próprio: externo da dev, Evolution (por `pg_dump` manual) e `v1-desativacao/smart_core_db.sql.gz`; medir e apagar | Contagem de tabelas e linhas confere; tempo no runbook | Container isolado; não toca bancos em uso | database-specialist (S) | A18 |

### F5. Lacunas dos planos antigos (B24)

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| X11 | `data_postgres/src/main.rs`: auditar `atendimento.prioridade_alterada`; filtros na auditoria da exportação (busca só como `tem_busca`); erro na contagem de disparos recusa o envio | Testes de handler | revert | backend-specialist (S) | nada |
| X12 | `RenameMyWhatsappInstance` (contrato, servidor, auditoria, menu em `conexoes_page.dart`); estados "religando sozinho" e "precisa do celular". Webhook segue automático, sem edição | Testes de servidor e widget | revert | feature-developer (S) | nada |
| X13 | `admin.proto`: `user_id` e período em `QueryAuditLog`; tela | Teste: "o que o agente de X fez ontem" | Campos opcionais; revert | backend-specialist (S) | nada |
| X14 | Testes em `infrastructure_postgres/tests` e `data_postgres/tests`: busca e filtros, prioridade, atribuição, `listar_midias`, linha do tempo, análise, assunto vazio, campos da IA (humano, apagado, não extraível), enriquecimento, departamento por conexão, transferência com atribuição | CI verde | Defeito achado vira correção na mesma branch | test-writer (O) | nada |
| X15 | OAuth: PKCE ausente, código reutilizado e expirado, refresh reutilizado. MCP: `dry_run` de todas as ferramentas sem escrita. `get_versao_do_app` com canal e aviso oculto. Widget por papel | CI verde | idem | test-writer (O) | nada |
| X16 | Captura de log em Rust (molde de `error_core`) e Python: sem telefone, valor, link, token ou QR | CI verde | idem | security-auditor (S) | B10 |
| X17 | Runner C++ e argumentos do Velopack: app atualizado na bandeja volta oculto | Teste de atualização do `release-windows.yml` | revert | mobile-specialist (S) | B7 |
| X18 | Job sob demanda no CI: 200 chamadas simultâneas, saturação de conexões e queda do Redis e do banco | 100% responde ou devolve erro repetível em até 4 s; nada perdido | Não roda no servidor | performance-optimizer (O) | X4 |
| X19 | Empresa de teste na dev, com número fictício: conversa, assunto, etiqueta, campos, PDF respondendo, agente MCP criando funil de 4 etapas | Roteiro com resultado por passo | Sem envio real; apagar a empresa no fim | ai-specialist (S) | F3 |
| B24 | Atualizar os critérios da seção 7 com evidência; reescrever os vencidos | Nenhum critério aberto sem etapa deste plano | Nenhum | documentation-writer (S) | X11 a X19 |

### F6. App Windows no CI

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| X20 | `integration_test` em `clients/apps/smart-core-tenant` e job em `windows-latest`, com servidor falso: importar arquivo, foto em "Não atender", CNPJ, correção e sublinhado, encaminhar várias, bot por contato e "todos", aviso de atualização; e juntar contatos | Job verde três vezes seguidas, com prints anexados | Teste instável não bloqueia até completar as três; depois bloqueia | mobile-specialist (O) | B7 |

### F7. Preparo da produção

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| A11 | Sem run ativo: dumps de dev, produção e Evolution; `apt-get upgrade`; reinício agendado às 05:30 UTC (02:30 em Brasília), na primeira madrugada após F4 | Verificação automática no boot: kernel novo, containers saudáveis, 5 domínios, WhatsApp conectado, runner online | Tudo fora por minutos. Volta: kernel anterior no GRUB, pelo console da Hostinger (só o dono tem acesso) | devops-specialist (O) | X10 |
| X21 | Job no CI: migrações da `main`, dados fictícios, depois todas as da `dev` | Verde, com contagens conferidas | Nenhum | database-specialist (S) | 0077, 0078 |
| X22, A8 | Dump da produção; criar `smartcore_app_rt` **antes** da tag. Em uma só troca do secret `prod`: tirar `WEBHOOK_RATE_LIMIT_ENFORCE`; `DATABASE_URL` com a conta restrita; `COMPOSE_PROFILES` e dados do backup (A18); `SMARTCORE_QUOTA_ENFORCE=true`; `TRANSCRIPTION_ENABLED=true` (cada empresa liga a sua) | Só os nomes esperados mudam; a conta entra e lê sem empresa 0 linhas | Só vale no deploy aprovado. Volta: regravar o backup do secret | devops-specialist (O) | B11 com 48 h, A18 |
| B7 (parte 2) | Tag `win-v0.2.5-beta.N` seguinte, no commit congelado da `dev` | Versão no feed | Correção para frente | devops-specialist (S) | F1 a F6 |

### F8. Release `v0.2.5`

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| A6 | Roteiro da seção 6 | Sem erro que impeça o uso; erro vira correção e nova beta | Nenhum | dono | B7 (parte 2) |
| B8 | `v0.2.5-rc.1` no commit da beta testada (runbook §4.1) | Workflow verde e lista de migrações igual à do X21 | Não toca o servidor | devops-specialist (S) | A6, X22 |
| A9 | Dono pede a tag; o agente cria `v0.2.5` no mesmo commit; dono aprova | Smoke verde; `main` avança | Volta: restaurar o dump (§8) e `rollback-prod` com `aceito_migracao: sim`, também aprovado pelo dono. A produção não tem empresas | dono e devops-specialist (O) | B8 |
| A10 | Dono aprova o deploy de infra: borda, observabilidade e Evolution (o B14 muda o `deploy-infra.sh`); segundos sem 80 e 443 | Alerta de teste por e-mail; webhook de exemplo ausente; backup do Evolution gerado; máscaras ativas; site, `auth.`, `mcp.`, `releases.` e Grafana respondem | Volta: bundle anterior de cada componente | dono e devops-specialist (O) | A9 |
| B9 | Conferir a produção e o webhook pelo `provider_edge`; `VERSION` `0.2.6`; nota do webhook no `CLAUDE.md` | CI da `main` verde; 0 alertas | Nenhum | devops-specialist (S) | A9, A10 |
| B27, A22 | `git branch -r --merged origin/dev`, menos `main` e `dev`; salvar nome e SHA em `/root/backups/`; remover worktrees limpos; excluir; ligar `delete_branch_on_merge` | Só sobram `main`, `dev` e as em uso | `git push origin <sha>:refs/heads/<nome>` | devops-specialist (S) | B9 |
| B28 | Na próxima parada por limite, ver se o relatório chega | Registrado; se não chegar, corrigir o gancho em Rust | Nenhum | devops-specialist (H) | evento |

B28 acompanha o próximo evento.

### F9. Pacote de infraestrutura `v0.2.6`

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| X23 | Alloy no lugar do Promtail (fim de vida), com as mesmas máscaras; alerta de instância do WhatsApp removida; métricas de host e containers; alertas de memória e disco em 85% | CI valida a configuração e as máscaras com linhas fictícias; 24 h com todos os serviços no Loki | Volta: bundle anterior | devops-specialist (O) | B9 |
| X24 | Workflow agendado do GitHub consulta os domínios e o `/health` das releases; falha gera e-mail; regra local para releases | Falha provocada em endereço de teste chega | Horário do GitHub pode atrasar | devops-specialist (S) | X23 |
| X25 | Um `docker-socket-proxy` com permissão mínima para watchdog e coletor; regra `DOCKER-USER` persistente só na interface pública, com conexões estabelecidas liberadas | Watchdog reinicia container de teste; de fora só 22, 80 e 443; 5 domínios em 200; `provider_edge` alcança a produção | Testar com segunda sessão aberta; volta: remover a regra | security-auditor (O) | X23 |
| X26 | Serviço `site` no `prod.override.yml` (decisão do dono: site na stack da produção), `SITE_TAG` no `images.env`, incluído no smoke, porta 8085; remover o container antigo antes do `up`; CSP na borda, fontes locais, teste dos botões desativados | Site em 200, por versão; teste falha se um botão for ligado | Segundos sem site; volta: container anterior | devops-specialist (S) | B9 |
| X27 | `releases_server`: SemVer estrito, token mínimo de 32 bytes, conferência de hashes, últimas 5 versões por canal; compose com `read_only`, `cap_drop`, `no-new-privileges`; componente `releases`; cópia cifrada no bucket; `RUNBOOK_RELEASES.md` | Testes; feed e atualização funcionam após o deploy | Publicação para por minutos; volta: imagem anterior | backend-specialist (S) | X7, A18 |
| X28 | `web-tenant` em perfil só da dev; `smoke.sh` testa a porta só se o serviço existir no compose, com teste de shell nos dois casos; `MEM_IA_ENGINE` da produção em 768 MB; tetos da dev revistos por `memory.peak`. Critério: uso real até 85% da memória, não a soma dos tetos (D1 aceita) | `/v2/tenant` em 404; nenhum container morto por memória em 72 h | Volta: `.vars` anterior | devops-specialist (S) | X23 |
| X29 | RC, tag `v0.2.6` e aprovações | Igual a A9 e A10 | Igual a A9 | dono e devops-specialist | X23 a X28 |
| X30 | Rollback `v0.2.6` para `v0.2.5` e volta, sem migração entre as duas; depois hotfix `v0.2.7`, só de texto, com backport. Depois, `VERSION` da dev em `0.3.0` | Menos de 5 min; PR `main` para `dev` mesclado | Se a `v0.2.6` tiver migração, ensaiar da `v0.2.7` para a `v0.2.6` | dono pede a tag `v0.2.7` e dá três aprovações; devops-specialist (O) | X29, antes de X31 |

### F10. Operação real e evolução

| Item | Ação e arquivos | Aceite e verificação | Risco e volta | Quem | Depende |
|---|---|---|---|---|---|
| A12 | Chaves próprias da produção, com teto, gravadas pelo painel | Teste de conexão verde de cada provedor | Sem chaves, nenhuma empresa é aberta | dono | A9 |
| X31 | Superusuário, primeira empresa e pareamento; prova de que a mensagem chega só na produção | Webhook só no ambiente certo; convite por e-mail com código | Remover a instância | dono e backend-specialist (S) | A12, X30 |
| X32 | 72 h com tráfego real; revisar `RUNBOOK_CUTOVER_PROD.md`, §12 e §13 | 0 alerta aberto e nenhum bloqueio indevido de cota | `SMARTCORE_QUOTA_ENFORCE=false` | devops-specialist (S) | X31 |
| A23 | `win-v0.2.6` no canal estável com o certificado próprio, SHA-256 e instruções do SmartScreen | Instalação em Windows limpo no CI | O aviso do Windows continua; correção só para frente | dono aprova `production-windows`; devops-specialist (S) | X7, X27, 3 dias úteis em beta |
| X33 | Jev global na dev por 7 dias. Aprova com: erro até o do motor atual, p95 da resposta até 8 s e nenhuma transferência errada em amostra de 50. Depois, preparar a troca global na produção (publicada em X36) e a remoção do `ia_engine` antigo, com mídia, transcrição e embedding apontados para o Jev | CI verde sem o motor antigo | Voltar `MOTOR_ANALISE=llm`; a remoção é um commit reversível | ai-specialist (O) | X32 |
| X34 | Plano `contact-sync`, F0 a F5, com migração na próxima numeração: divergências, origem do nome, eventos, consulta diária, telas e métricas | Critérios do plano próprio | Desligado por padrão em cada conexão | feature-developer (O) | X32 |
| X36 | RC e tag `v0.3.0` com X33 e X34; `v1.0.0` (servidor e app) no commit aprovado, após 72 h sem alerta | Igual a A9 | Igual a A9 | dono pede as duas tags e aprova; devops-specialist (O) | X33, X34 |
| X35 | Marcar como substituídos ou atendidos os itens dos documentos 02, 10, 11, 12, 15, 25, 28, 34, 35 e 41 e dos dois de `doc_dev/`; arquivar `infra/caddy`; trocar o IP por apelido em `.claude/settings.json`; arquivar planos concluídos | Busca por `[ ]` só em modelos de checklist e planos ativos | Nenhum | documentation-writer (S) | B24 |

## 4. Decisões

| Tema | Decisão | Motivo | Como reverter |
|---|---|---|---|
| A7 | Juntar ao contato de número real | São LIDs com par conhecido | `desfazer` da união |
| A8 | Retirar a variável, junto do secret da release | O código da `dev` já a ignora | Regravar o secret |
| A11 | 02:30 de Brasília, antes da release | Sem mensagem nesse horário em 7 dias; produção vazia | Kernel anterior |
| A12 | Maritaca no texto, Google na mídia e na reserva, Groq no áudio, OpenAI no embedding; chaves próprias | Igual ao já provado na dev, sem dividir teto | Configuração geral |
| A13 | Google em outro modelo; OpenAI desligada | Não leva fotos a mais um operador | Configuração |
| A14 | Google como reserva de áudio; sem chave nova | Já é operador de mídia, sem conta extra | Configuração |
| A15 | Liberar por atendente na dev, se passar na medição; global bloqueada | Uso só com qualidade medida | `bloqueada` |
| A16 | Só `-br-sp`, sem comprar crédito | Inferência no Brasil; limite atual atende | Trocar modelo |
| A17 | Manter o Gemini | Lê imagem e vídeo; a Maritaca só faz OCR | Configuração |
| A18 | Bucket R2 atual, cifrado, com trava em 5 GB | Cabe na cota gratuita | `BACKUP_REMOTO=0` |
| A19 | Fluxo, responsável ou administrador | Menor acesso, igual ao quadro | revert |
| A20 | Aplicar as correções | Instruções erradas guiam os agentes | git |
| A21 | Desligar já, por contagem no banco | 0 usuários dependem dele; o log não mede | Chave `true` |
| A22 | Excluir as mescladas, com lista de SHA | 0 branches com trabalho fora da `dev` | Recriar pelo SHA |
| A23, D11, D15 | Certificado próprio; compra e loja fora do escopo | Recurso pago exige pedido do dono | Trocar o passo de assinatura |
| A24 | Não fazer | Custo e risco sem uso pedido | Novo plano |
| B13 | Mascarar só onde não quebra a resposta | O robô precisa confirmar dados | revert |
| B22 | Usar o prompt | A tela já promete isso | revert |
| D4 (plano N12) | Banco limpo, sem migrar a v1 | v1 desligada; produção vazia; dumps guardados | Rodar o ETL dos dumps |
| D6 | Logs 14 dias, mídia 30 | Valor em uso e menor exposição | Variável |
| D7 | E-mail e sonda do GitHub | Funciona e é gratuito | Novo destino |
| D2, D3, D9, D14, D21 | Manter domínio, runner, Evolution compartilhado, feed público e MinIO da dev | Sem custo, riscos já aceitos | Novo plano |
| D5 | 6 h na produção; 90 dias fora | Perda máxima de 6 h | Variável |
| D10 | `v0.2.5`, `v0.2.6`, `v0.2.7` (hotfix de ensaio), `v0.3.0`; `v1.0.0` só após 72 h reais | Versão 1 exige uso provado | Número da tag |
| M12 | Bucket e credencial R2 seguem compartilhados entre dev e produção | Token novo só o dono cria; risco de exclusão aceito e registrado | Bucket próprio quando o dono pedir |
| D12 | Convite por código dentro do app | Já funciona sem página web | Nenhum |
| D13 | Identificador novo só no estável | Não afeta quem usa o beta | revert |
| D16 | MCP da produção segue ligado | Já no ar, com login próprio | Parar o serviço |
| D17, D18 | Admin publicado com login; web do tenant fechada | Decisão do dono de 29/11 | Caddyfile |
| D19 | Instalador por link com ticket | Já existe e é auditado | Nenhum |
| D20 | Cotas e transcrição ligadas na produção | Produção vazia; igual à dev | Variáveis |
| D22, D23 | Alloy e proxy único do socket | Promtail sem suporte; menor privilégio | Bundle anterior |
| Plano N13, MCP | Confirmar por nome, sem `elicitation` | Funciona em todo cliente | Novo item |
| Visual | Não lembrar posição da janela; "iniciar com o Windows" fora | Sem pedido; centralização já atende | Novo item |
| contact-sync D2 e D3 | IP vazio na auditoria; foto fora | IP exige mudar o envelope; foto já entregue | Novo item |

## 5. Prazos da IA (B16)

| Ponto | Prazo | Tentativas |
|---|---|---|
| Embedding de 1 texto / vários | 3 s / 30 s | 2 |
| Responder | 20 s (18 s internos) | 1 |
| Principal / reserva do texto | 4 s / 5 s | 1 |
| Análise / sentimento / testar regra | 10 s / 8 s / 10 s | 1 |
| Mídia no Rust | 75 s | 1; B6 repete |
| Download / visão principal / visão reserva | 15 s / 25 s / 25 s | 1 |
| Transcrição principal / reserva / resumo | 20 s / 25 s / 10 s | 1 |
| Sugestão de escrita | 4 s | 1 |

## 6. Roteiro do dono

1. **Agora, 1 min (A25):** abrir https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/52128383102, "Review deployments", marcar `prod`, aprovar. Aceite: run verde.
2. **Esta semana, na máquina local (X3):** abrir `smart-agent-config/.claude/settings.local.json`, apagar linhas com `postgres://`, `GH_TOKEN` e `Bearer`; no GitHub, Settings, Developer settings, revogar o token que estava ali. Aceite: busca sem resultado.
3. **Até 11/01/2027, 19:12 UTC (A1):** no VPS, `claude`, depois `/login`, e concluir no navegador. Aceite: sessão nova abre.
4. **Quando avisarmos da beta (A6), cerca de 6 passos:** atualizar o app; mandar mensagem de dois números e conferir nome e vínculo; sincronizar a agenda; encaminhar texto e foto e ver chegar; mandar um áudio, ouvir e responder com imagem; comparar uma conversa inteira com o aparelho. Aceite: nada faltando ou trocado. Erro: informar passo e horário.
5. **Depois do RC verde (A9, A10):** escrever "publique a v0.2.5"; aprovar o deploy da produção e, em seguida, o de infra. Aceite: dois runs verdes.
6. **No mesmo dia (A18):** guardar no cofre pessoal a senha do backup e a `ENCRYPTION_KEY`, lidas direto no arquivo do servidor que indicaremos. Aceite: as duas fora do VPS.
7. **Pacote 2 (X29, X30):** o mesmo do passo 5 para a `v0.2.6`; aprovar rollback, volta e hotfix, pedindo a tag `v0.2.7`.
8. **Antes da primeira empresa (A12, X31):** criar chaves próprias com teto em Maritaca, Google, Groq, OpenAI e Jev; colar no painel admin; conferir saldo da Maritaca; ler o QR com o número da produção. Conectar o Claude ao MCP pela URL e consentir. Aceite: testes de conexão verdes e mensagem recebida.
9. **App estável (A23):** aprovar o environment `production-windows`. Aceite: instalador baixado pelo link.
10. **Última etapa (X36):** pedir e aprovar a `v0.3.0`; 72 h depois, a `v1.0.0`. Aceite: runs verdes.

## 7. Rastreabilidade

| Origem | Etapa |
|---|---|
| A6, A9, A10 | F8 |
| A7, A18, A19, A21 | F4 |
| A8, A11 | F7 |
| A12, A23 | F10 |
| A13, A14, A16, A17, A24 | F3 |
| A1, A15, A20, A25 | F0 |
| A22 | F8 |
| A2, A3, A4, A5, A26, B30 | resolvidos em 27/12; registro em B1 e B29 |
| B1, B2, B4, B21, B26, B29, B31 | F0 |
| B3, B12, B13, B15, B16, B17, B18, B19, B20, B22, B23 | F3 |
| B5, B6, B10 | F2 |
| B7 | F1 e F7 |
| B8, B9, B27, B28 | F8 |
| B11, B14, B25 | F4 |
| B24 | F5 |
| Falha do CI na `main`; Actions em Node 20; Dependabot desligado | X4, X5, X6 |
| Plano N9: áudio e imagem reais | A6; busca, prioridade, ficha: X14; CSV: X11; log: X16 |
| Plano N10: intenção, assunto, contato, PDF | X14, X19 |
| Plano N11: duas conexões, renomear, webhook, convite | X14, X12, X31 |
| Plano N12: ETL, cotas, 72 h, runbooks | D4, X22, X32, X10 |
| Plano N13: conector, OAuth, confirmação, `dry_run`, agente, auditoria | X31 e passo 8, X15, decisão, X15, X19, X13 |
| CRM: campos da IA, log, teto de disparo | X14, X16, X11 |
| Regras do bot: escopo de escrita, transferir e atribuir | A21, X14 |
| Tempo real: F1, F3, F4, F7 atendidos; testes; bandeja; arquivar | B24, X15, X17, X35 |
| Bandeja e visual | X35 e decisão |
| Go-live: site, isolamento, tetos, web, releases, app, backup, alertas, 72 h | X26, X31, X28, X27, A23, A18 e X10, X23 e X24, X32 |
| Go-live, abertos: C5, C6, A7, A8, A13 | X3, X7, X25, X23, X7 |
| Go-live: A2 e M12 | riscos aceitos (D9, M12); alerta em X23 |
| Go-live: A3 e A6 | já resolvidos (prefixo `dev-`; SSH só por chave, `fail2ban` e atualização automática ativos) |
| Go-live: M1, M2, M4 a M6, M8 a M11, M14, M16 a M18 | X9, X25, X6, B14, X9, X16, X26, X7, X27, X35, D12 |
| Go-live: L10, L12 a L14; textos e legado | X21, X26 e X27, X7; X35 |
| Reestruturação: tag recusada, rollback e hotfix | X8, X30 |
| Servidor de releases | X27 |
| ia-engine-jev J5; contact-sync | X33; X34 |
| contatos, encaminhamento, bot, vigia, maritaca, sugestão | A6 e A9; B1; X19; B2 |
| Documentos 02 a 41, incidente de 16/11 e plano de timeout | X18, X12, X15, X35 |
| TODO `foto_perfil` e instância no ETL | sem efeito por D4 |
| Chave do MCP exposta; `.env.bak`; retenção de mídia | X1, X2 |

## 8. Riscos do plano

- **Crédito do Google:** se acabar em B6, a reanálise para e o alerta de B5 avisa; retoma sozinha.
- **Prazo dos modelos:** `gpt-4o` e `gpt-4o-mini` saem em 14/01/2027. A produção não os usa hoje; se a release atrasar, nada para, desde que nenhuma empresa seja aberta antes (regra do A12).
- **Volume da release:** se um item de F5 atrasar, ele passa para a `v0.2.6`, exceto X11 e X16. F0 a F4, F6 e F7 são obrigatórios.
- **Afirmações vindas de pesquisa externa** (datas de modelos, cota do R2, acordo da Maritaca): reconferir na fonte oficial ao executar o item; valendo diferente, seguir a opção sem custo e mais restritiva.
