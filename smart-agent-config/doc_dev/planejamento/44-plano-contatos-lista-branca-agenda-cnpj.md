# 44 — Plano: contatos e clientes (lista branca, agenda do celular, cadastro por CNPJ)

> **Status:** plano (revisão 1) em 2026-12-16 — nada implementado.
> **Canonizado:** a fonte da verdade é `.context/plans/contatos-lista-branca-agenda-cnpj.md` (plano completo e info_aux na pasta `.context/plans/contatos-lista-branca-agenda-cnpj/`); este arquivo é cópia de referência.

---

# Plano completo — Contatos e clientes: lista branca na tela de contatos, importação da agenda do celular e cadastro de cliente por CNPJ

Slug: `contatos-lista-branca-agenda-cnpj` · revisão 1 em 2026-12-16 · base: `dev` em `47e372a2`.
Origem: pedido do dono (literal no fim deste arquivo). Docs externas: `info_aux_contatos-lista-branca-agenda-cnpj.md`.
Plano canônico: `.context/plans/contatos-lista-branca-agenda-cnpj.md`. Cópia de referência: `doc_dev/planejamento/44-plano-contatos-lista-branca-agenda-cnpj.md`.

> Etapa só de planejamento: nada foi implementado, nenhum código, servidor ou banco foi alterado.

---

## 1. Objetivos e critérios de aceite

### Frente A — Lista branca na tela de contatos

**Objetivo:** na tela **Contatos**, cada linha mostra se o contato está na lista branca e permite adicioná-lo ou retirá-lo. Contato na lista branca não recebe nada do bot: nem resposta, nem fallback, nem coleta, nem transferência, nem pesquisa de satisfação. "Ativar IA de todos" não o alcança.

**Aceite:**
1. "Adicionar à lista branca" numa linha faz a próxima mensagem daquele número ser descartada na entrada, como já acontece com a tela **Números ignorados**. O `audit_log` registra `webhook.ignored` com `reason=remetente_ignorado`; não se abre atendimento e o bot não é chamado.
2. A linha mostra o selo "Lista branca". O interruptor de IA fica desabilitado, com a explicação.
3. "Ativar IA de todos" e "Desativar IA de todos" não alteram contatos na lista branca. A confirmação mostra quantos ficam de fora. Ao retirar o contato da lista, ele volta com o mesmo `ia_ativa` que tinha antes.
4. Retirar da lista branca faz a mensagem seguinte entrar de novo, com o comportamento de IA do contato.
5. Só quem tem `operacional:admin` ou `tenant:admin` vê a ação. O servidor recusa os demais.
6. Cada mudança gera um evento de auditoria `contato.lista_branca_alterada`, sem telefone.

### Frente B — Importar contatos da agenda do celular

**Objetivo:** um botão "Importar do celular" na tela de contatos traz, sob demanda, os contatos da agenda que o WhatsApp sincronizou com a conexão (só nome e número). Antes de gravar, mostra uma prévia com contagens. Não altera contato existente e permite desfazer.

**Aceite:**
1. Numa conexão Evolution pareada, a simulação devolve as contagens sem gravar nada: novos, já existentes, excluídos antes, na lista branca, sem telefone (LID), só nome de perfil e grupos.
2. A confirmação cria só os novos, numa transação, com `origem = 'agenda_whatsapp'` e o lote registrado. Contato existente não muda (teste de integração).
3. "Desfazer importação" apaga os contatos daquele lote que nunca conversaram, não têm vínculo com cliente e não estão na lista branca.
4. Nenhum nome ou telefone aparece em log, span, métrica ou auditoria. A auditoria tem só contagens e o id do lote.
5. Conexão sem essa capacidade (Cloud API da Meta) não oferece o botão.

### Frente C — Cadastro de cliente por CNPJ

**Objetivo:** no cadastro de cliente, o atendente digita o CNPJ e clica em "Buscar". O sistema valida os dígitos (inclusive CNPJ alfanumérico), consulta uma fonte pública gratuita e preenche o cadastro. Também sugere um bloco de observações com ramo e dados públicos, marcando a origem e a data. O atendente revisa e salva.

**Aceite:**
1. Um CNPJ válido preenche os campos do cadastro que estão vazios: razão social, nome fantasia, endereço completo, telefone, e-mail, ramo pelo CNAE principal com a descrição. Os dados do cartão CNPJ (situação cadastral, porte, natureza jurídica, CNAEs secundários, data de abertura) aparecem somente leitura. Campo já digitado não é sobrescrito sem confirmação.
2. As observações recebem um bloco sugerido, marcado com fonte e data. Ele só é gravado se o atendente mantiver a marcação e salvar.
3. CNPJ alfanumérico válido (ex.: `00.000.000/E08G-12`) é aceito na busca e no salvamento.
4. O mesmo CNPJ não é consultado de novo na fonte por 30 dias: a resposta vem do cache, com a data da consulta original. Há um limite por tenant.
5. Falha ou timeout da fonte mostra "não foi possível consultar agora; preencha manualmente". O cadastro manual continua funcionando.
6. O sistema não grava nenhum dado de sócio (QSA). A auditoria registra a consulta sem o CNPJ.

### Critério de aceite do plano inteiro

CI verde na branch e na `dev`, deploy da dev verde, review sem achados abertos e verificação ponta a ponta na dev com tenant e contato de teste, sem expor número. Sem deploy de produção.

---

## 2. O que já existe (evidência na `dev`, `47e372a2`)

### 2.1 IA por contato (plano 42, implementado)

| Peça | Evidência |
|---|---|
| `oraculo_contato.ia_ativa` | `server/crates/infrastructure_postgres/migrations/0055_ia_por_contato.sql:15-18`: backfill `TRUE`, depois default `FALSE` |
| Padrão do tenant `tenants_tenantconfig.ia_contato_novo` | `migrations/0056_ia_contato_novo_por_tenant.sql:12-28`; contato novo nasce com ele em `src/clientes/contatos.rs:269-280` (`salvar`) e `:320-322` (`criar_manual`) |
| Barreira do worker | `server/apps/worker/src/main.rs:4041-4066` (`motivo_do_silencio`: instância → contato → conversa → humano → sem texto); `acionar_bot` em `:3699`; `bot.silenciado` em `:4018-4033` |
| Lote "Ativar/Desativar todos" | `src/clientes/contatos.rs:640-723` (`ia_em_lote`: trava consultiva, contagem, `UPDATE ... AND ativo AND ia_ativa <> $3`); RPC `DefinirIaDosContatosEmLote` em `admin.proto:1600,1839-1863`; `rbac.rs:144` (`clientes:write`) |
| Tela | `clients/modulos/tenant_module/lib/src/features/contatos/presentation/pages/contatos_page.dart:74-96` (menu do lote), `:244` (interruptor), `:332-360` (`_InterruptorDeIa`) |

### 2.2 A lista branca já existe: é a "whitelist" da v1, hoje "Números ignorados"

| Peça | Evidência |
|---|---|
| Tabela `whatsapp_whitelist` (`contact_id` opcional, `phone_number`, `active`) | `migrations/0008_whatsapp_sync.sql:49-63`; `excluido_em` desde a `0045` |
| Semântica "ignorar" (descartar na ingestão) | `server/apps/webhook_ingress/src/main.rs:759-821`: RPC `IsPhoneWhitelisted`; quando o número está na lista, audita `webhook.ignored` e responde 202 sem publicar. Teste em `:1787` |
| Casamento com e sem o nono dígito | `src/integracoes/whitelist.rs:113-127` (`esta_na_lista` com `domain_whatsapp::telefone::variantes`) |
| Remetente por LID usa o telefone alternativo | `webhook_ingress/src/main.rs:219-229` (`preferir_telefone`) |
| Pesquisa de satisfação também respeita a lista | `server/apps/data_postgres/src/adapters/atendimento.rs:181-203` |
| Histórico do aparelho também respeita a lista | `worker/src/main.rs:1833-1870` (`processar_historico_whatsapp` chama `IsPhoneWhitelisted`) |
| Contrato e tela | `admin.proto:1628-1632,2429-2473` (`ListMyNumerosIgnorados`, `CriarNumeroIgnorado`, `AtualizarNumeroIgnorado`, `RemoverNumeroIgnorado`); `rbac.rs:79-85` (ler `operacional:read`, mexer `operacional:admin`); feature Flutter `tenant_module/lib/src/features/ignorados/`; `permissoes_de_tela.dart:40,66` |
| O que falta | A tela de contatos não sabe se o contato está na lista. `CriarNumeroIgnorado` não recebe `contato_id` (`admin.proto:2455-2458`). O lote de IA ignora a lista (`contatos.rs:664-667`). `contact_id` só é preenchido quando quem chama passa o valor (`whitelist.rs:86-104`) |

**Outros caminhos de mensagem automática** (verificados para dizer o que a lista branca precisa cobrir):
- `acionar_bot`: resposta, fallback, coleta e transferência pela IA (`worker/src/main.rs:3699-4036`, `:1352` e `transferencia_ia.rs`). Só roda para mensagem que passou da ingestão.
- Pesquisa de satisfação: já filtra a lista (acima).
- Apresentação do atendente ("Olá, meu nome é…", `adapters/atendimento.rs:46-62`): é ação humana (assumir a conversa), não bot.
- O scheduler do worker não envia mensagem a contato (`worker/src/scheduler.rs`: purga, feedback vencido, assinaturas, mídia, extração).

### 2.3 Agenda do celular

| Peça | Evidência |
|---|---|
| Rota da evolution-go 0.7.3 | `/tmp/evo_src/pkg/routes/routes.go:136` (`GET /user/contacts`, auth por `apikey` da instância); `pkg/user/service/user_service.go:366-391` lê `client.Store.Contacts.GetAllContacts` e devolve `[{Jid, Found, FirstName, FullName, PushName, BusinessName}]` (`:41-48`); swagger `docs/swagger.yaml:9619-9637`, sem paginação |
| Origem dos dados (whatsmeow `54038813c47f`, o do `go.mod:24`) | `appstate.go:301-306`: a mutação `contact` do app state (a agenda que o aparelho principal sincroniza) grava `first_name`/`full_name` no store. No full sync (pareamento) `collectEventsToDispatch` faz `PutAllContactNames` em massa **sem emitir evento**, porque `EmitAppStateEventsOnFullSync` não é ligado (`appstate.go:190-199`; `grep` na evolution-go não acha a opção). O store é persistido em Postgres (`sqlstore.NewWithDB`, `pkg/whatsmeow/service/whatsmeow.go:332`) |
| Campos da ação de contato | `proto/waSyncAction/WAWebProtobufSyncAction.proto:1178-1186`: `fullName`, `firstName`, `lidJID`, `pnJID`, `username`… A evolution-go devolve só o `Jid` da chave, não o `pnJID` |
| Store com telefone oculto | `store/sqlstore/store.go:589,605` (`redacted_phone`): há linhas chaveadas por LID sem o número |
| Histórico sob demanda | `POST /chat/history-sync` (`routes.go:171`, `chat_service.go:219-243`): pede mensagens antigas de **um chat**; não traz agenda |
| Imagem em produção | `ghcr.io/pwlimaverde/evolution-go-wa:0.7.3-wa2`; os patches (`docker/evolution/wa-version/*.patch`) não mexem em contatos |
| Lado Smart Core | `webhook_ingress/src/main.rs:944-949` mapeia `Contact`/`PushName` → `whatsapp.contact.updated`; `infrastructure_evolution/src/provider.rs:898-917`: `CONTACT` fica **fora** da assinatura de propósito; `worker/src/main.rs:1940-2010` (`processar_contato_atualizado`) só atualiza o nome de perfil de quem já existe e pula `FromFullSync` |
| Histórico do aparelho | `worker/src/main.rs:1824-1835`: grava só em contatos que já existem; não cria contato |
| Trait de provedor | `server/crates/infrastructure_messaging/src/lib.rs:105-313` (traits opcionais descobertas pela fachada); `canal.rs:114-134` (`Capacidade`) |
| Plano anterior não executado | `.context/plans/contact-sync.md` (2026-10-02, `progress: 0`): a decisão D1 ("importar agenda? opt-in por conexão") ficou aberta. Este plano a resolve: importação **sob demanda, por botão** |

### 2.4 Clientes

| Peça | Evidência |
|---|---|
| Tabela `oraculo_cliente` | `migrations/0004_clientes_contatos.sql:33-75`: `cnpj VARCHAR(18)`, `site`, `ramo_atividade`, `observacoes`, endereço, `metadados JSONB`, índice único parcial `(tenant_id, cnpj)`. **Sem** e-mail. `cargo_responsavel` vem da `0052`, `campos_pela_ia` da `0053` |
| Contrato | `admin.proto:2037-2056` (`DadosMyCliente`, campos 1–18), RPCs em `:1661-1667`, `rbac.rs:183-189` |
| Validação do CNPJ | `data_postgres/src/main.rs:7170-7188` (`cnpj_valido` só com dígitos) e `:7294-7334` (`digitos("cnpj", 14, …)`, que descarta letras) → **CNPJ alfanumérico é recusado hoje** |
| Tela | `tenant_module/lib/src/features/clientes/presentation/widgets/dialogo_cliente.dart:127-181` (CNPJ, ramo, endereço, observações; sem botão de busca) |
| Saída HTTP externa | `runtime_api` já usa integração externa (`infrastructure_email`, `Cargo.toml:8`); as redes da stack são `bridge` sem `internal: true` (`docker/stack/docker-compose.base.yml:82-110`) |
| Cache e limite | `data_redis` expõe `GetCache`, `SetCache`, `RegisterRateLimitAttempt` (`server/apps/data_redis/src/main.rs:95-139`) |
| Porta para serviço externo | Molde `application::pagamento` (porta no `application`, provedor registrado no `runtime_api`, `crates/application/src/pagamento/mod.rs:1-12`) |

### 2.5 Números livres
- Migrações: a última em **todas** as branches remotas é `0059_remetente_sem_sufixo_de_aparelho.sql`; as próximas são `0060`, `0061` e `0062`. Confirmar de novo na execução, porque outro plano pode consumir antes.
- Plano: o maior número em `doc_dev/planejamento/` é `43` (em qualquer branch) → este é o **44**.

---

## 3. Decisões (motivo em uma linha)

### Lista branca
- **A-D1. Lista branca é a `whatsapp_whitelist` que já existe**, com a semântica de hoje: descarta na entrada, não abre atendimento e não aciona IA nem pesquisa. Não é `ia_ativa = FALSE` com motivo nem coluna nova. Motivo: é exatamente a "lista branca" da v1 que o dono conhece ("não ter resposta de forma alguma do bot"), e barrar na porta de entrada cobre por construção todos os caminhos (fallback, coleta, transferência, pesquisa, histórico). Uma coluna `bot_bloqueado_motivo` criaria um segundo mecanismo para a mesma regra, e o worker ainda precisaria de cinco barreiras.
- **A-D2. Estado próprio, separado de `ia_ativa`.** Motivo: "Ativar todos" mexe só em `ia_ativa`. Com a lista branca em outra tabela, o lote não tem como religá-la, e quem sai da lista recupera o estado de IA que tinha.
- **A-D3. O lote de IA passa a excluir os contatos na lista branca** e conta à parte (`na_lista_branca`). Motivo: a contagem do diálogo fica fiel ("ligar a IA de 37") e o `ia_ativa` guardado não muda enquanto o contato está fora.
- **A-D4. A diferença fica explícita na tela.** "IA desligada" = o contato conversa e o atendente responde pelo sistema. "Lista branca" = o sistema ignora o número e as mensagens não entram. O diálogo de adicionar diz isso e aponta o interruptor de IA como alternativa. Motivo: o efeito de ignorar (a conversa some do sistema) é maior que o de calar a IA.
- **A-D5. Permissão: `operacional:admin` ou `tenant:admin`**, a mesma de "Números ignorados" (`rbac.rs:79-85`). Motivo: ignorar um número cala o atendimento daquela pessoa para todos. O selo fica visível para quem vê a lista de contatos.
- **A-D6. RPC dedicada `DefinirListaBrancaDoContato { contato_id, na_lista }`**, idempotente, em vez de reaproveitar `CriarNumeroIgnorado`/`AtualizarNumeroIgnorado`. Motivo: o app não conhece o id da entrada nem o telefone canônico, e o `Atualizar` substitui nome e telefone inteiros.
- **A-D7. Retirar da lista = desativar a entrada (`active = false`), não apagar.** Motivo: mesma regra da tela de ignorados (`whitelist.rs:44-48`), que guarda a memória de que o número esteve fora.
- **A-D8. Atendimentos abertos não são encerrados automaticamente** ao adicionar à lista. O diálogo informa quantos há abertos. Motivo: encerrar dispara regras de fluxo e Kanban; a ação deve ser deliberada. A pesquisa já é bloqueada nesse caso.
- **A-D9. Vínculo por `contact_id`**, preenchido na escrita: pela RPC nova, por `CriarNumeroIgnorado` resolvendo o contato pelas variantes do telefone e na criação de contato, que vincula a entrada órfã. A migração `0060` faz o backfill. O selo usa `contact_id` **ou** telefone igual. Motivo: o banco guarda o telefone nos dois formatos (com e sem o nono dígito, `domain_whatsapp/src/telefone.rs:1-24`) e não será reescrito.

### Agenda do celular
- **B-D1. A importação é sob demanda, por botão, a partir do store da conexão (`GET /user/contacts`).** Não é feita por evento nem de forma automática. Motivo: o pareamento grava a agenda no store sem emitir evento. A rota lê o store, que o whatsmeow mantém atualizado com os patches incrementais. Isso resolve a D1 aberta do `contact-sync` sem criar contato em silêncio.
- **B-D2. Só entram itens com nome da agenda (`FullName` ou `FirstName`) e JID de telefone (`@s.whatsapp.net`).** Ficam fora e são contados: itens só com nome de perfil (gente de grupos ou que só escreveu), `@lid` sem telefone, grupos, `@broadcast` e `@newsletter`. Motivo: "contatos do celular" são os da agenda; nome de perfil sem agenda é desconhecido do dono (LGPD, minimização).
- **B-D3. Contato existente nunca é alterado pela importação**, nem o nome. A atualização de nome com divergência continua no plano `contact-sync`. Motivo: o pedido é carregar, e reescrever exige confirmação item a item.
- **B-D4. Telefone que casa com contato excluído (`excluido_em`) não é reimportado.** Motivo: a exclusão é definitiva por regra (`0045`, "NÃO volta"; pode ter sido pedido de eliminação do titular).
- **B-D5. Telefone na lista branca não vira contato** e é contado. Motivo: o dono já disse que o sistema deve ignorar esse número.
- **B-D6. A IA dos importados vem desligada por padrão.** O diálogo oferece "seguir o padrão do tenant". Motivo: a agenda do dono traz família, amigos e fornecedores, e ligar a IA para eles por padrão é o erro mais caro. É diferente da decisão 13 do plano 42, que vale para quem **escreve** ao tenant.
- **B-D7. Dois passos (simulação → confirmação com `esperado`), uma transação, trava consultiva por tenant e teto de 5.000 novos por importação**, no molde do lote de IA. Motivo: reuso do padrão já revisado e sem falha parcial.
- **B-D8. Lote registrado (`contato_importacao`) com "Desfazer" por 30 dias**, que **apaga** (DELETE) os contatos do lote sem atendimento, sem vínculo com cliente e fora da lista branca. Motivo: importação por engano deve sumir de verdade (minimização), e o resto já entrou em uso.
- **B-D9. Permissão: `operacional:admin` ou `tenant:admin`.** Motivo: importar dados de terceiros em massa é decisão do controlador (o tenant), no nível de quem administra a conexão.
- **B-D10. Capacidade opcional `AgendaDoAparelho` em `infrastructure_messaging`**, implementada só pela Evolution. Motivo: regra de honestidade do descritor (`canal.rs:1-13`); a Meta não tem agenda.

### CNPJ
- **C-D1. Fonte primária: BrasilAPI `/api/cnpj/v1/{cnpj}`. 1º fallback: API pública da Minha Receita. 2º fallback: CNPJá pública (`open.cnpja.com`)**, todas gratuitas e sem chave. Motivo: mesmo formato de dados (a BrasilAPI usa a Minha Receita), código aberto sob MIT, aceitam CNPJ alfanumérico no teste de 16/12, e a CNPJá consulta a Receita em tempo real para empresa recém-aberta. ReceitaWS descartada (3 requisições por janela).
- **C-D2. Opção paga como decisão do dono:** plano pago da CNPJá (chave e SLA) ou Serpro Consulta CNPJ (oficial, por contrato). Até lá, as três gratuitas acima. Auto-hospedar a Minha Receita (~180 GB) também fica para quando o volume justificar. Motivo: o dono não contratou recurso pago, e o volume previsto (dezenas a centenas por dia) cabe nas gratuitas.
- **C-D3. A consulta roda no `runtime_api`**, pela porta `application::consulta_cnpj`, com o adaptador num crate novo `infrastructure_cnpj` (reqwest 0.12, a versão do lock). O `application` não depende do crate; só o `main` do `runtime_api` registra o provedor, como faz com `infrastructure_email`. Cache e limite ficam no `data_redis`. Motivo: é o molde do `application::pagamento` e do e-mail; o `data_postgres` não sai para a internet; o banco continua acessado só pelos `data_*`.
- **C-D4. Cache de 30 dias por CNPJ**, compartilhado entre tenants, só com dados da empresa e **sem QSA**, chave `cnpj:v1:<cnpj>`. "Atualizar agora" ignora o cache no máximo 1 vez por CNPJ por dia. Motivo: a base da Receita é mensal; dado público da empresa não identifica quem consultou.
- **C-D5. Limite: 30 consultas por minuto e 300 por dia por tenant** (só as que vão à fonte; cache não conta), via `RegisterRateLimitAttempt`, mais um semáforo global de 2 consultas simultâneas. Motivo: protege as fontes gratuitas (que podem bloquear o IP do servidor) sem atrapalhar o uso normal.
- **C-D6. Nenhum dado do QSA é gravado nem devolvido ao app.** Motivo: nome de sócio é dado pessoal. A finalidade (cadastro da empresa cliente) não precisa dele (LGPD art. 6º III e art. 7º §3º); o contato da pessoa já é o `oraculo_contato`.
- **C-D7. Observações: o bloco é sugestão, sempre com origem e data**, por exemplo "Dados públicos da Receita Federal (via BrasilAPI), consultados em 16/12/2026; podem estar desatualizados". O atendente marca ou desmarca antes de salvar, e só o salvar grava. Motivo: o dono pediu o conteúdo nas observações, e a confirmação evita gravar dado errado.
- **C-D8. Busca "na internet" automática por buscador fica fora.** Fica para depois, como decisão do dono, a frente opcional C5: resumo **só do site oficial** informado no cadastro, sob confirmação. Motivo: a Bing Search API foi aposentada em 11/08/2025; a Google Custom Search está fechada para novos clientes e desliga em 01/01/2027; a Brave é paga (US$ 5 por mil, com crédito mensal e cartão); raspar buscador viola os termos; o risco de homônimo é alto. O ramo e o resumo já saem dos dados oficiais (CNAE principal e secundários, porte, natureza, abertura, capital).
- **C-D9. Campo já preenchido não é sobrescrito sem confirmação.** O diálogo mostra "substituir X por Y?" por campo divergente. Motivo: o cadastro pode estar mais correto que a Receita (endereço de entrega, nome usado no dia a dia).
- **C-D10. Novas colunas em `oraculo_cliente`:** `email` (editável) e o retrato somente leitura do cartão (`cartao_cnpj JSONB`, `cartao_cnpj_em`, `cartao_cnpj_fonte`). O retrato é gravado pelo **servidor** a partir do cache, nunca do corpo enviado pelo app. Motivo: e-mail é dado de contato útil que hoje não tem lugar, e o retrato não pode ser adulterado pelo cliente.
- **C-D11. A validação do CNPJ alfanumérico entra antes de tudo (C0)** e é corrigida já no salvar de hoje. Motivo: desde julho de 2026 a Receita emite CNPJ com letras, e a `dev` recusa (`main.rs:7171`).
- **C-D12. Situação cadastral diferente de ATIVA (BAIXADA, INAPTA, SUSPENSA, NULA) gera aviso, não bloqueio.** Motivo: o tenant pode precisar cadastrar um cliente antigo.

---

## 4. Fases em ordem de entrega

Cada fase tem sua branch `feature/<nome>` a partir da `dev` e passa pelo pipeline de entrega contínua: CI verde, merge `--no-ff`, deploy da dev e review. Validação **só pelo CI**: nada de Rust ou Flutter compilado no servidor.

### A1 — Lista branca no servidor (`feature/lista-branca-contato-servidor`)

- **Objetivo:** o servidor sabe e altera a lista branca a partir do contato; o lote de IA respeita a lista.
- **Banco — `0060_lista_branca_por_contato.sql`:**
  - Backfill de `whatsapp_whitelist.contact_id`, só onde está `NULL`: casa contato não excluído do mesmo tenant pelo telefone igual ou pela variante do nono dígito (`55DD9XXXXXXXX` ↔ `55DDXXXXXXXX`). A expressão SQL espelha `telefone::variantes`, e o teste confere as duas.
  - Índice `(tenant_id, contact_id) WHERE active AND excluido_em IS NULL`.
  - Nenhuma linha muda de estado.
- **Repositório:**
  - `src/integracoes/whitelist.rs`:
    - `definir_para_contato(tx, ctx, contato_id, na_lista) -> Option<EstadoListaBranca>`: lê o contato; com `true`, faz upsert de uma entrada com `contact_id`, telefone do contato e nome do contato, ou reativa a existente; com `false`, desativa todas as entradas do contato (por `contact_id` ou variantes).
    - `criar` passa a resolver `contact_id` pelas variantes quando vier `None`.
    - Exige `operacional:admin`/`tenant:admin`.
  - `src/clientes/contatos.rs`:
    - `listar_por_tenant` ganha `na_lista_branca` (EXISTS por `contact_id` ou telefone igual, `active AND excluido_em IS NULL`).
    - `ia_em_lote` ganha `AND NOT <na lista>` no `UPDATE` e a contagem `na_lista_branca`. As contagens ficam disjuntas, nesta ordem de precedência:
      - inativo → `ignorados_inativos`;
      - ativo na lista → `na_lista_branca`;
      - demais ativos → `a_alterar` ou `ja_no_estado`.

      Assim `total_no_filtro` (ativos) = `a_alterar + ja_no_estado + na_lista_branca`, com teste dessa identidade. O `esperado` da confirmação compara só `a_alterar`, como hoje.
    - `definir_ia` (individual) continua aceitando contato na lista, porque é inofensivo e preserva o estado para quando ele sair. Quem impede a mudança é o app, que desabilita o interruptor.
    - `criar_manual` vincula entrada órfã de mesmo telefone.
- **Dados:** `server/apps/data_postgres/src/{main.rs,ports/cliente.rs,adapters/cliente.rs}`, rota `DefinirListaBrancaDoContato` no molde de `DefinirIaDoContato`. Responde igual para contato inexistente, excluído ou de outro tenant. Devolve `{ na_lista, atendimentos_abertos }`.
- **Contrato (`admin.proto`, só acréscimos):**
  ```proto
  // MyContato
  optional bool na_lista_branca = 15;
  // DefinirIaDosContatosEmLoteResponse
  int32 na_lista_branca = 7;   // casam com a busca mas ficam fora do lote
  message DefinirListaBrancaDoContatoRequest {
    int32 contato_id = 1;
    bool na_lista = 2;
    // true = só devolve o estado e quantos atendimentos abertos há (texto do diálogo); não altera.
    bool simulacao = 3;
  }
  message DefinirListaBrancaDoContatoResponse { bool na_lista = 1; int32 atendimentos_abertos = 2; bool alterado = 3; }
  rpc DefinirListaBrancaDoContato(DefinirListaBrancaDoContatoRequest) returns (DefinirListaBrancaDoContatoResponse);
  ```
  A simulação fica na própria RPC (`simulacao = 3`), como no lote de IA. Motivo: um contrato só, com o mesmo padrão de dois passos.
- **Borda:**
  - `runtime_api/src/grpc_web.rs`: `definir_lista_branca_do_contato` via `encaminhar_tenant`.
  - `rbac.rs`: `("DefinirListaBrancaDoContato", &["operacional:admin"])`, onde `tenant:admin` já passa pela regra geral (conferir no `rbac` na execução), mais um teste.
- **Worker:** nada. A ingestão já descarta (`webhook_ingress/src/main.rs:771-821`).
- **Risco:** o backfill casar o contato errado num tenant com duplicatas de telefone. Mitigação: só casa quando há **um** contato vivo para a variante; com dois ou mais, deixa `NULL` e o selo usa o telefone igual.
- **LGPD:** nenhum dado novo; a auditoria não leva telefone nem nome.
- **Observabilidade e auditoria:**
  - a) Span `DefinirListaBrancaDoContato` (`service`, `tenant_id`, `rpc`, `na_lista`, `simulacao`).
  - b) `audit_log` `contato.lista_branca_alterada` com `contato_id`, `na_lista`, `atendimentos_abertos`, `user_id`, `user_agent` e `ip_address` (`NULL`, como a D2 do `contact-sync`), publicado pelo `AuditPort`. Não audita na simulação nem quando nada mudou.
  - c) Telefone só por `mascarar_telefone`.
- **Validação (CI):**
  - Integração com banco real no CI:
    - upsert, reativação e desativação idempotentes;
    - RLS (tenant B não mexe no A);
    - selo na listagem por `contact_id` e por telefone;
    - lote não toca contato na lista e conta `na_lista_branca`;
    - após sair da lista, `ia_ativa` é o de antes;
    - backfill com variante e com duplicata.
  - `rbac`: `clientes:write` sozinho é negado.
  - Teste de equivalência da variante SQL × `telefone::variantes`.
- **Na dev:** com contato de teste (número do próprio time, nunca exibido no relatório), adicionar pela RPC; mandar mensagem; conferir `webhook.ignored` no `audit_log` e nenhum atendimento novo; retirar e mandar de novo, e o fluxo volta.

### A2 — Lista branca no app (`feature/lista-branca-contato-app`)

- **Objetivo:** selo, ação na linha e contagem no diálogo do lote.
- **Arquivos:**
  - `clients/packages/api_client/lib/src/generated/queries/admin.pb{,json,grpc}.dart`: campos e RPC novos.
  - `tenant_module/lib/src/features/contatos/domain/model/contato.dart`: `naListaBranca`.
  - `.../data/datasources/contatos_datasources.dart`, `.../data/repositories/contatos_repositories.dart`, `.../domain/usecases/contatos_usecases.dart`, `.../domain/parameters/contatos_parameters.dart`: `definirListaBranca(contatoId, naLista, simulacao)`.
  - `.../presentation/controllers/contatos_controllers.dart`: atualização otimista com reversão no erro.
  - `.../presentation/widgets/dialogo_lista_branca.dart` (novo). Texto: "As mensagens deste número deixarão de entrar no sistema: não abre atendimento, a IA não responde e não há pesquisa. N atendimentos abertos continuam no quadro. Para só calar a IA e continuar atendendo pelo sistema, use o interruptor IA."
  - `.../presentation/pages/contatos_page.dart`:
    - chip "Lista branca" na linha;
    - botão de ícone na linha, ao lado de "Editar" ("Adicionar à lista branca" ou "Retirar da lista branca"), só com `sessaoPodeAlterar('/tenant/ignorados')`. A linha hoje usa `IconButton`s, não menu (`contatos_page.dart:245-276`);
    - `_InterruptorDeIa` desabilitado, com tooltip "Na lista branca: o sistema ignora este número".
  - `.../presentation/widgets/dialogo_ia_em_lote.dart`: linha "N na lista branca ficam de fora".
  - `resultado_ia_em_lote.dart`: `naListaBranca`.
- **Contrato:** consome o de A1. **Migração:** nenhuma.
- **Risco:** confundir as duas ações. Mitigação: o diálogo de A-D4, ícones diferentes e o selo.
- **LGPD:** nada novo.
- **Observabilidade:** erro mostrado sem detalhe técnico; nada de telefone em log do app.
- **Validação (CI):**
  - Widget tests: selo; menu some sem permissão; interruptor desabilitado na lista; diálogo com contagem; reversão no erro; diálogo do lote com a linha nova.
  - `flutter analyze`.
- **Na dev:** ciclo completo pela tela com o contato de teste.

### B0 — Gate: medir o store da conexão da dev (meio dia, sem código de produto)

- **Objetivo:** confirmar com dado real, **só com contagens**, o que `GET /user/contacts` devolve:
  - total;
  - `@s.whatsapp.net` × `@lid`;
  - com `FullName`/`FirstName`;
  - só `PushName`;
  - grupos.
- **Como:** script de leitura executado dentro da rede `evolution_net`, que imprime só as contagens (nenhum nome ou número na saída nem em arquivo). Token lido do banco cifrado pelo caminho do `data_whatsapp`. Nada é gravado.
- **Gate:** se `@lid` sem telefone passar de ~30% dos itens com nome da agenda, entra a **B1b**: patch `contacts-pn.patch` na imagem `evolution-go-wa`, que devolve também o `pnJID`/telefone resolvido por `Store.LIDs.GetPNForLID`. Pelo molde de `docker/evolution/wa-version/` e `evolution-wa-version.yml`, isso é infra compartilhada e exige `deploy-infra.yml` com aprovação.
- **Registro:** contagens no `info_aux` deste plano.

### B1 — Agenda no provedor (`feature/agenda-do-aparelho-provedor`)

- **Objetivo:** `data_whatsapp` sabe listar a agenda de uma conexão.
- **Arquivos:**
  - `server/crates/infrastructure_messaging/src/lib.rs`: trait opcional `AgendaDoAparelho { async fn listar_agenda(&self, instancia: &str, token: &SecretString) -> Result<Vec<ItemDaAgenda>, MessagingProviderError> }` e `fn agenda(&self) -> Option<&dyn AgendaDoAparelho>` na fachada.
  - `canal.rs`: `Capacidade::Agenda`, derivada pela descoberta de traits.
  - `server/crates/infrastructure_evolution/src/provider.rs`: `GET {base}/user/contacts` com `apikey`, timeout de 30 s, desembrulho de `{data}` e parse tolerante de `Jid`, `FullName`, `FirstName`, `PushName`, `BusinessName`. Corpo de erro truncado e nunca logado.
  - `server/apps/data_whatsapp/src/main.rs`: rota `ListarAgendaDaConexao { instance_id }`.
    - Decifra o token e chama.
    - **Filtra no servidor** (B-D2) usando `domain_whatsapp::telefone::do_jid`.
    - Devolve `{ itens: [{telefone, nome}], descartados: {so_perfil, lid, grupos, outros} }`.
  - Regra pura de filtragem em `domain_whatsapp::agenda` (novo módulo, sem I/O).
- **Contrato:** interno, JSON do `transport`. Nada no `admin.proto` ainda.
- **Migração:** nenhuma.
- **Risco:** resposta grande (milhares de itens). Mitigação: o limite de corpo do `transport` precisa caber 10.000 itens (~1 MB); conferir o teto do `MuxClient` na execução e, se não couber, paginar por fatias no `data_whatsapp`.
- **LGPD:** nomes e números atravessam a memória, sem persistir e sem log.
- **Observabilidade:** span `agenda.listar` (`err` só aqui, porque todo erro é de infra; corpo truncado), com contagens como campos.
- **Validação (CI):** fixture anonimizada (telefones `5500000000xxx`) do formato real da B0; testes do filtro (PN, LID, grupo, só perfil, `FirstName` sem `FullName`) e do parse; teste de capacidade (Meta não declara `Agenda`).

### B2 — Importação no servidor (`feature/importar-agenda-servidor`)

- **Objetivo:** simular, importar e desfazer.
- **Banco — `0061_origem_do_contato_e_importacao.sql`:**
  - `oraculo_contato.origem VARCHAR(20)` (`NULL` = legado; valores `mensagem`, `manual`, `agenda_whatsapp`) e `oraculo_contato.importacao_id INT NULL REFERENCES contato_importacao(id) ON DELETE SET NULL`.
  - Tabela `contato_importacao` (`id`, `tenant_id`, `instance_id`, `criado_por_id`, `criado_em`, `contagens JSONB`, `ia_ativa BOOLEAN`, `desfeita_em`, `desfeita_por_id`), com RLS + FORCE e política de tenant.
  - Índice `(tenant_id, importacao_id)`.
  - `salvar` e `criar_manual` passam a gravar `origem` (`mensagem`/`manual`).
- **Repositório:** `src/clientes/importacao.rs` (novo).
  - `importar(tx, ctx, instance_id, itens, ia_ativa, simulacao, esperado, teto)`:
    - trava consultiva `hashtext('importacao:' || tenant)`;
    - classifica pelas variantes: novo, existente vivo, excluído, na lista branca, duplicado dentro do próprio lote;
    - aplica o teto;
    - `INSERT ... ON CONFLICT DO NOTHING` com `origem = 'agenda_whatsapp'`, `importacao_id`, `nome_contato = nome da agenda` e `ia_ativa` conforme B-D6.
  - `desfazer(tx, ctx, importacao_id)`: DELETE dos contatos do lote sem atendimento (`NOT EXISTS oraculo_atendimento`), sem `oraculo_cliente_contatos` e fora da lista branca; marca `desfeita_em`; recusa depois de 30 dias.
- **Borda (orquestração):** `runtime_api/src/grpc_web.rs`, RPC `ImportarContatosDaAgenda`. Chama `ListarAgendaDaConexao` no `data_whatsapp`, depois `ImportarContatosDaAgenda` no `data_postgres` com os itens. O tenant vem das claims e a conexão é conferida como do tenant.
- **Contrato (`admin.proto`):**
  ```proto
  message ImportarContatosDaAgendaRequest {
    int32 instance_id = 1;
    bool simulacao = 2;
    int32 esperado = 3;        // obrigatório fora da simulação
    bool ia_ativa = 4;         // padrão da tela: false (B-D6)
  }
  message ImportarContatosDaAgendaResponse {
    bool simulacao = 1; bool aplicado = 2;
    int32 novos = 3; int32 ja_existentes = 4; int32 excluidos_antes = 5;
    int32 na_lista_branca = 6; int32 sem_telefone_lid = 7; int32 so_nome_de_perfil = 8;
    int32 grupos_e_outros = 9; int32 importacao_id = 10;
  }
  message ListarImportacoesDeContatosResponse { repeated ImportacaoDeContatos itens = 1; }
  message ImportacaoDeContatos { int32 id = 1; int64 criado_em = 2; int32 criados = 3; int32 removiveis = 4; bool desfeita = 5; bool pode_desfazer = 6; }
  rpc ImportarContatosDaAgenda(ImportarContatosDaAgendaRequest) returns (ImportarContatosDaAgendaResponse);
  rpc ListarImportacoesDeContatos(SimpleEmptyRequest) returns (ListarImportacoesDeContatosResponse);
  rpc DesfazerImportacaoDeContatos(ImportacaoIdRequest) returns (DesfazerImportacaoDeContatosResponse);
  ```
  Usar os nomes de mensagem vazia e de id que o proto já tem; conferir na execução.
- **`rbac.rs`:** as três com `["operacional:admin"]`, mais testes.
- **Risco:**
  - Duplicata por formato. Mitigação: classificação pelas variantes e teste.
  - Importação enorme. Mitigação: teto de 5.000 e aviso "refine": importação parcial não existe, por atomicidade.
  - Corrida. Mitigação: `esperado`, recontagem e `aplicado = false`.
- **LGPD:**
  - Minimização (só nome e telefone).
  - Origem marcada.
  - Lote rastreável.
  - Desfazer apaga de verdade.
  - Base legal do tenant controlador (legítimo interesse para atender contatos próprios). O aviso na tela diz isso e que o tenant responde pela finalidade.
  - Excluídos não voltam.
- **Observabilidade e auditoria:**
  - a) Spans `ImportarContatosDaAgenda` (runtime) e `contatos.importar` (`skip_all`, contagens, `simulacao`, `aplicado`).
  - b) `audit_log`:
    - `contato.importacao_aplicada` (`importacao_id`, `instance_id`, contagens, `ia_ativa`, `user_id`, `user_agent`) só quando aplica;
    - `contato.importacao_desfeita` (`importacao_id`, `removidos`, `mantidos`).
    - Sem ids de contato: o `importacao_id` já os localiza.
  - c) Nenhum nome ou telefone em log, span, métrica ou auditoria.
  - Métrica `smartcore_contatos_importados_total{resultado}`.
- **Validação (CI):**
  - Integração com banco real:
    - contagens com cada classe;
    - existente intacto (nome, `ia_ativa`, `origem`);
    - excluído não volta;
    - lista branca não vira contato;
    - variante do nono dígito conta como existente;
    - `esperado` divergente não grava;
    - teto;
    - RLS;
    - desfazer apaga só os elegíveis e recusa depois de 30 dias e em lote alheio.
  - Unitários do handler e `rbac`.

### B3 — Importação no app (`feature/importar-agenda-app`)

- **Arquivos:**
  - `tenant_module/lib/src/features/contatos/...`: datasource, repository e usecase `importarDaAgenda`, `listarImportacoes`, `desfazerImportacao`.
  - `presentation/widgets/dialogo_importar_agenda.dart` (novo): escolher conexão (só as com capacidade `agenda`, vinda do descritor), simulação com as contagens, opção "IA dos importados" (desligada por padrão), aviso de LGPD e botão "Importar N contatos".
  - `presentation/widgets/dialogo_importacoes.dart` (novo): histórico com "Desfazer".
  - `contatos_page.dart`: ação "Importar do celular" no `actions` do `AppScaffold`, só com `sessaoPodeAlterar('/tenant/ignorados')` (o mesmo `operacional:admin`). Conferir se convém uma chave própria em `permissoes_de_tela.dart`, por exemplo `'/tenant/contatos/importar': ['operacional:admin']`; preferível, para não acoplar à tela de ignorados.
- **Validação (CI):** widget tests (simulação, nada a importar, `aplicado = false` atualiza o número, sem permissão sem botão, desfazer) e `flutter analyze`.
- **Na dev:** com a conexão de teste, simular (registrar só contagens), importar, conferir no banco por contagem (`origem = 'agenda_whatsapp'`) e desfazer.

### C0 — CNPJ alfanumérico (`fix/cnpj-alfanumerico`), pode entrar já

- **Objetivo:** aceitar e validar CNPJ com letras em todo cadastro de cliente.
- **Arquivos:**
  - Crate novo `server/crates/domain_clientes` (sem I/O) com `cnpj::normalizar` (maiúsculas; remove `.`, `/` e `-`; 12 alfanuméricos + 2 dígitos) e `cnpj::valido`. O algoritmo usa valor = ASCII − 48, pesos de 2 a 9 da direita para a esquerda e "resto < 2 → 0". Conferido com o primeiro CNPJ alfanumérico emitido, `00000000E08G12`, cujo DV calculado é `12`.
  - `data_postgres/src/main.rs:7170-7334`: `cnpj_valido` e `digitos("cnpj")` passam a usar o crate.
  - App: máscara e validação local do CNPJ em `dialogo_cliente.dart` aceitam letras.
  - `operacional_module` (`documentos_da_conversa.dart`, extração da IA) confere se o reconhecimento de CNPJ na conversa aceita letras; se não, ajusta na mesma entrega.
- **Migração:** nenhuma. `VARCHAR(18)` já cabe; o índice único continua valendo.
- **Risco:** CNPJ antigo digitado em minúsculas. Mitigação: normalizar para maiúsculas na escrita.
- **Validação (CI):** testes com CNPJs numéricos válidos e inválidos, o alfanumérico oficial, sequência repetida e tamanho errado; teste do handler (salvar com alfanumérico).

### C1 — Consulta de CNPJ no servidor (`feature/consulta-cnpj-servidor`)

- **Arquivos:**
  - `server/crates/application/src/consulta_cnpj/mod.rs` (novo):
    - porta `FonteCnpj { fn nome(&self) -> &'static str; async fn consultar(&self, cnpj: &Cnpj) -> Result<Option<CartaoCnpj>, ErroFonte> }`;
    - `ConsultaCnpj`, que compõe cache, limite, fontes em cascata e semáforo;
    - `CartaoCnpj` com razão social, nome fantasia, situação e data, CNAE principal (código e descrição), secundários, porte, natureza jurídica, abertura, capital social, endereço, telefones e e-mail, **sem QSA**.
  - `server/crates/domain_clientes/src/observacoes.rs`: `compor_observacoes(cartao, fonte, data) -> String`, pura e testada.
  - `server/crates/infrastructure_cnpj` (novo, reqwest 0.12): `BrasilApi`, `MinhaReceita`, `CnpjaPublica`. Cada um tem timeout de 6 s e `User-Agent` genérico do produto (sem dado do dono). 404 vira `Ok(None)`; 429/5xx/timeout vira `ErroFonte::Indisponivel`, que passa para a próxima fonte. O mapeamento de cada formato para `CartaoCnpj` é testado com fixture.
  - `server/apps/runtime_api/src/grpc_web.rs`: RPC `ConsultarCnpj`. Cache por `GetCache`/`SetCache` do `data_redis` (TTL 30 d, chave `cnpj:v1:<cnpj>`) e limite por `RegisterRateLimitAttempt` (chave `cnpj:<tenant>`; 30/min e 300/dia). Estourou → `RESOURCE_EXHAUSTED` "limite de consultas; tente em instantes".
  - `rbac.rs`: `("ConsultarCnpj", &["clientes:write"])`.
- **Contrato:**
  ```proto
  message ConsultarCnpjRequest { string cnpj = 1; bool atualizar = 2; }
  message CartaoCnpj {
    string razao_social = 1; string nome_fantasia = 2; string situacao_cadastral = 3;
    string data_situacao = 4; string cnae_principal = 5; string cnae_principal_descricao = 6;
    repeated string cnaes_secundarios = 7; // "código — descrição"
    string porte = 8; string natureza_juridica = 9; string data_abertura = 10;
    string capital_social = 11; string cep = 12; string logradouro = 13; string numero = 14;
    string complemento = 15; string bairro = 16; string cidade = 17; string uf = 18;
    string telefone = 19; string email = 20;
  }
  message ConsultarCnpjResponse {
    bool encontrado = 1; CartaoCnpj cartao = 2; string fonte = 3; int64 consultado_em = 4;
    bool do_cache = 5; string observacoes_sugeridas = 6; string aviso = 7; // situação ≠ ATIVA
  }
  rpc ConsultarCnpj(ConsultarCnpjRequest) returns (ConsultarCnpjResponse);
  ```
- **Migração:** nenhuma nesta fase.
- **Risco:**
  - A fonte muda o formato. Mitigação: fixture por fonte e cascata.
  - Bloqueio do IP. Mitigação: limite, semáforo e cache.
  - Cache envenenado por falha. Mitigação: só grava em sucesso; `None` (não encontrado) fica em cache por 1 dia.
- **LGPD:**
  - O QSA nunca entra no `CartaoCnpj`.
  - O CNPJ de empresário individual ou MEI (razão social com nome da pessoa) é tratado como dado protegido: não vai para log nem auditoria.
  - Finalidade cadastral.
- **Observabilidade e auditoria:**
  - a) Span `ConsultarCnpj` (`tenant_id`, `do_cache`, `fonte`, `encontrado`, `duracao_ms`); `warn` com `error_code` quando todas as fontes falham.
  - b) `audit_log` `cliente.cnpj_consultado` (`fonte`, `do_cache`, `encontrado`, `user_id`), sem o CNPJ.
  - c) Métricas `smartcore_cnpj_consultas_total{fonte,resultado}` e alerta se a taxa de falha de todas as fontes passar de 50% em 15 min.
- **Validação (CI):**
  - Unitários do mapeamento (fixtures das três fontes salvas da resposta pública de um CNPJ de empresa grande, sem QSA na fixture), da cascata (1ª falha → 2ª), de cache e limite (mocks das portas) e do `compor_observacoes`.
  - Sem chamada real à internet no CI.
- **Na dev:** consultar o CNPJ de uma empresa pública conhecida e um alfanumérico; consultar de novo e ver `do_cache = true`.

### C2 — Gravar o retrato e o e-mail (`feature/cliente-cartao-cnpj`)

- **Banco — `0062_cliente_cartao_cnpj.sql`:**
  - `oraculo_cliente`: `email VARCHAR(254)`, `cartao_cnpj JSONB`, `cartao_cnpj_em TIMESTAMPTZ`, `cartao_cnpj_fonte VARCHAR(30)`. Colunas nullable, sem default, sem reescrever linhas.
- **Repositório e dados:**
  - `src/clientes/clientes.rs` e `data_postgres` (`dados_do_cliente`, create/update): `email` validado.
  - `bool anexar_cartao_cnpj` no create/update. O `runtime_api` lê o cache do CNPJ informado e repassa o retrato ao `data_postgres`; o app não envia o retrato (C-D10).
- **Contrato:** `DadosMyCliente.email = 19`, `DadosMyCliente.cartao = 20` (`CartaoCnpj`, só leitura), `cartao_consultado_em = 21`, `cartao_fonte = 22`; `CreateMyClienteRequest.anexar_cartao_cnpj = 2`, `UpdateMyClienteRequest.anexar_cartao_cnpj = 3`.
- **Risco:** o cache expirou entre a busca e o salvar. Mitigação: o servidor reconsulta, contando no limite, e só falha o anexo, nunca o cadastro.
- **Observabilidade e auditoria:** a auditoria existente de cliente criado ou alterado ganha `com_cartao_cnpj: bool`.
- **Validação (CI):** integração (grava retrato e e-mail; update sem `anexar` não apaga o retrato; RLS).

### C3 — Tela de cliente com "Buscar CNPJ" (`feature/cliente-cnpj-app`)

- **Arquivos:**
  - `tenant_module/lib/src/features/clientes/...`: datasource, usecase e controller `consultarCnpj`.
  - `presentation/widgets/dialogo_cliente.dart`: botão "Buscar" ao lado do CNPJ (habilitado com DV válido); preenche os vazios; diálogo de divergências por campo (C-D9); campo **E-mail**; seção somente leitura "Cartão CNPJ" com fonte e data; selo de aviso de situação; bloco "Adicionar às observações" com o texto sugerido editável e marcado por padrão; erro de fonte vira "não foi possível consultar agora; preencha manualmente".
  - `presentation/widgets/cartao_cnpj.dart` (novo).
- **Validação (CI):** widget tests (DV inválido desabilita o botão; preenche só vazios; divergência pergunta; bloco de observações desmarcado não é gravado; falha da fonte mantém o formulário) e `flutter analyze`.
- **Na dev:** cadastrar um cliente de teste por CNPJ público e conferir no banco `cartao_cnpj_fonte` e observações.

### C4 — Cadastro rápido na ficha do atendimento (opcional, depois de C3)

- **Objetivo:** reaproveitar o botão na ficha do atendimento.
- **Arquivos:** `operacional_module/lib/src/features/atendimento/presentation/widgets/painel_ficha.dart`. Quando o cliente tem CNPJ ou a IA extraiu um (V3), oferecer "Completar pelo CNPJ" com a mesma RPC.
- **Contrato e banco:** nada novo.

### C5 — Resumo do site oficial (opcional, decisão do dono, fora deste ciclo)

- **Objetivo:** só quando o cadastro tiver `site` informado ou confirmado pelo atendente, o servidor baixa **uma** página desse domínio (https, respeitando `robots.txt`, até 500 KB, timeout de 10 s, sem seguir para outro domínio). O `ia_engine` gera 2–3 linhas de resumo do ramo, que aparecem como sugestão com origem ("site oficial informado no cadastro") e data, e o atendente confirma.
- **Exige:** RPC nova no `ia_engine` (custo de tokens no provedor do tenant), proteção contra SSRF (bloquear IP privado) e decisão do dono.
- **Buscador por API** (Brave, paga com crédito mensal): só se o dono decidir. Até lá, nada de buscador.

---

## 5. O que a sincronização do celular consegue e o que não consegue

| Consegue | Fonte |
|---|---|
| Ler sob demanda (botão) os contatos que a conexão conhece, com o nome da agenda do aparelho principal | `routes.go:136`, `user_service.go:366-391`, whatsmeow `appstate.go:190-199,301-306` |
| Refletir alterações feitas na agenda depois do pareamento: o whatsmeow aplica os patches incrementais ao store mesmo sem webhook | `appstate.go:231-306` (`dispatchAppState` grava no store) |
| Distinguir "da agenda" (`FullName`/`FirstName`) de "só nome de perfil" (`PushName`) | `ContactInfo`, `user_service.go:41-48` |
| Ver o nome comercial do WhatsApp Business (`BusinessName`) | Mesmo `ContactInfo`. Não é importado sozinho: B-D2 exige o nome da agenda |

| Não consegue | Por quê |
|---|---|
| Ler a agenda do telefone diretamente | O servidor só vê o que o WhatsApp sincroniza com o aparelho vinculado (app state); não há rota de agenda do sistema operacional |
| Trazer contatos que não usam WhatsApp | A agenda sincronizada é a do WhatsApp; **não verificado** se itens sem conta entram no app state |
| Garantir o telefone de todo item | Itens chaveados por LID chegam sem número (`redacted_phone` no store; a evolution-go devolve só o `Jid`). Mitigação condicionada ao gate B0: patch B1b |
| Forçar uma nova sincronização completa da agenda pelo botão | A evolution-go não expõe `FetchAppState(fullSync)`; o full sync só ocorre no pareamento ou na recuperação (`appstate.go:42-66`). O botão lê o estado atual do store |
| Usar o "pedido de histórico" como sincronização de contatos | `POST /chat/history-sync` pede mensagens antigas de um chat (`chat_service.go:219-243`), não a agenda |
| Gravar de volta no celular, trazer e-mail, foto ou outros campos da agenda | Não há rota de escrita; a ação de contato só tem nome, LID, PN, username e aniversário (proto `:1178-1186`). A foto continua no fluxo de avatar existente |
| Sincronizar em tempo real | Por decisão (B-D1): o evento `CONTACT` segue fora da assinatura (`provider.rs:898-917`); o acompanhamento de nomes é do plano `contact-sync` |

---

## 6. Dependências e paralelismo

```
A1 ──► A2
C0 (independente, pode ir primeiro: corrige recusa de CNPJ com letras)
B0 (gate) ──► B1 ──► B2 ──► B3            (B2 usa a lista branca de A1 para classificar)
C1 ──► C2 ──► C3 ──► C4 (opcional)        C5 fora do ciclo (decisão do dono)
```

- Ordem de entrega pedida pelo dono ("primeiramente" a lista branca): **A1 → A2**, com **C0** em paralelo, depois **B0 → B1 → B2 → B3** e por fim **C1 → C2 → C3**.
- Em paralelo sem conflito:
  - C0 com qualquer fase;
  - B0 e B1 durante A1 e A2;
  - C1 (porta, crate e RPC sem banco) durante B2 e B3.
- Conflito de arquivo a coordenar: `admin.proto`, `grpc_web.rs`, `rbac.rs` e `contatos_page.dart` mudam em A, B e C. Uma branch por vez faz merge na `dev`, e a seguinte faz rebase antes do PR. Os números de campo e de migração ficam reservados por este plano (`MyContato` 15; lote 7; `DadosMyCliente` 19–22; migrações 0060/0061/0062) e são reconferidos na execução.

---

## 7. Riscos

| Risco | Mitigação |
|---|---|
| Lista branca mal aplicada: o dono queria só calar a IA e perde a conversa no sistema | Diálogo explica a diferença e aponta o interruptor de IA (A-D4); retirar da lista é imediato; entrada é desativada, não apagada |
| Lista branca não reconhecer o contato por formato do telefone | Ingestão já casa variantes; selo por `contact_id` + telefone; backfill e vínculo na escrita (A-D9) |
| "Ativar todos" religar contato da lista | Lote exclui a lista e conta à parte; teste de integração |
| Contato duplicado na importação | Classificação pelas variantes; `ON CONFLICT DO NOTHING`; duplicata dentro do próprio lote eliminada |
| Importar agenda pessoal inteira com IA ligada | IA desligada por padrão nos importados (B-D6); prévia com contagens; desfazer em 30 dias |
| LGPD na importação (dado de terceiro) | Só nome e telefone; origem e lote; auditoria só com contagens; ação de administrador; aviso de responsabilidade do controlador; excluídos não voltam |
| LID sem telefone esvaziar a importação | Gate B0 com medição; patch B1b na imagem própria da evolution-go |
| Dado público errado ou desatualizado (Receita mensal; cache de 30 dias) | Fonte e data em toda informação; "Atualizar agora"; aviso de desatualização no texto; campo preenchido não é sobrescrito sem confirmar |
| Homônimo e dado da internet errado | Sem buscador (C-D8); o CNPJ é chave exata; resumo de site só do domínio informado e sob confirmação (C5) |
| Fonte gratuita fora do ar, mudança de formato ou bloqueio | Cascata de três fontes; fixtures por fonte; limite e semáforo; cadastro manual sempre funciona; opção paga registrada (C-D2) |
| Dado pessoal de sócio ou MEI | QSA fora do contrato e do banco; CNPJ fora de log e auditoria |
| CNPJ alfanumérico recusado | C0 antes de tudo |
| Conflito de merge entre as frentes | Ordem serial nos arquivos compartilhados; números reservados |

---

## 8. O que não foi verificado e por quê

- **Conteúdo real do store da conexão da dev** (proporção de LID, itens com nome da agenda): exigiria chamar a instância e manipular dado de terceiro, fora do escopo de leitura desta etapa. Vira o gate B0, só com contagens.
- **Se a agenda sincronizada inclui contatos sem WhatsApp:** depende do comportamento do aparelho principal, que não está documentado no whatsmeow.
- **Se o whatsmeow grava o mapeamento LID → PN a partir do `pnJID` da ação de contato:** não li `dispatchAppState` inteiro nesse ponto. A B0/B1b decide.
- **Limite de requisições e termos de uso comercial da BrasilAPI e da OpenCNPJ:** não estão publicados. A Minha Receita afirma não recusar por limite, sem SLA. Por isso existem a cascata, o cache e o limite próprio.
- **Preço exato dos planos pagos (CNPJá, Serpro):** a página de preços da CNPJá respondeu 403 ao pesquisador; o Serpro tem tabela por faixa na loja. Fica como decisão do dono.
- **Licença do conjunto de dados abertos da Receita:** a página pediu autenticação. Não se aplica à solução adotada (APIs de terceiros); importa só para a auto-hospedagem.
- **Teto de tamanho de mensagem do `transport::MuxClient`:** não conferido; afeta a B1 com agendas grandes. Conferir na execução.
- **Saída de rede do container `runtime_api` para os domínios das fontes:** a rede é `bridge` e o serviço já fala com serviços externos, mas não houve teste de alcance para esses domínios. Conferir na C1, na dev.
- **Se `tenant:admin` passa automaticamente nas rotas com `operacional:admin`:** a regra geral do `rbac` não foi relida. Conferir na A1.
- **Semântica exata de `RegisterRateLimitAttempt`** (janela e chave livre?): ela existe para login. Se não aceitar janela configurável, a C1 usa `SetCache` com contador e TTL, que dá o mesmo efeito. Conferir na execução.
- **Se a mensagem que o atendente manda pelo celular a um número da lista também é descartada:** o `extrair_sender` de evento `from_me` não foi relido. Não afeta o bot, só o registro da conversa. Conferir na A1.
- **Algoritmo do DV alfanumérico:** pesos de 2 a 9 e "resto < 2 → 0" não estão na página do Serpro, mas foram **conferidos por cálculo** contra o CNPJ oficial `00000000E08G12` (DV `12`).

---

## 9. Relação com outros planos

- **`bot-por-contato-e-miniatura` (42):** sem contradição. `ia_ativa`, o padrão do tenant e o lote continuam como estão. A lista branca é estado separado, que o lote só passa a **pular** (A-D3). Decisão 13 (padrão do tenant para contato novo) continua valendo para contato que escreve e para `criar_manual`. A importação da agenda tem padrão próprio, desligado (B-D6), mas pode seguir o do tenant por escolha na tela.
- **`regras-do-bot-e-permissoes`:** a barreira da instância e a ordem das barreiras não mudam.
- **`contact-sync` (2026-10-02, não executado):** este plano resolve a D1 de lá (criar contato da agenda: **sim, sob demanda, por botão, administrador**) e absorve a listagem no provedor (B1). Continuam lá: nome com origem, divergências, polling e eventos `Contact`/`PushName`. A migração `0051` reservada lá já foi usada por outro plano; renumerar quando for executado.
- **`n11-operacao-cadastros`:** a foto do contato importado segue o fluxo de avatar existente.

---

## Pedido literal do dono

> "Eu preciso organizar melhor a questão dos contatos e dos clientes. Eu preciso de um plano completo para, primeiramente, na tela dos contatos, ter também a opção para adicioná-lo na lista branca, que é para não ter resposta, né, de forma alguma do bot. E eu preciso também de uma forma de sincronizar esses contatos com o celular. Por exemplo, eu clicar no botão e ele carregar todos os contatos que estão no celular do cliente para o sistema. E em relação aos clientes, ao cadastro de clientes, eu preciso também integrar uma API para a consulta desse cliente cadastro rápido. Por exemplo, eu pensei em digitar o CNPJ do cliente, mandar buscar e fazer automaticamente uma pesquisa desse cliente na internet, trazer os dados do cartão CNPJ dele, todas as informações, cadastrar e fazer também colocar nas observações algum conteúdo sobre esse cliente se encontrar. Por exemplo, o ramo que o cliente atua, algumas informações públicas dele, colocar nessas observações."

---

## Review do plano (skill code-review) e correções aplicadas

| # | Achado | Correção |
|---|---|---|
| 1 | O contrato da A1 tinha uma mensagem de contagem e depois a descartava | Simulação passou para a própria `DefinirListaBrancaDoContatoRequest` (`simulacao = 3`), com `alterado` na resposta |
| 2 | As contagens do lote de IA ficavam ambíguas com a lista branca (o contato da lista caía em `a_alterar` ou `ja_no_estado`) | Precedência disjunta (inativo → lista → demais) e identidade `total_no_filtro = a_alterar + ja_no_estado + na_lista_branca`, com teste |
| 3 | Contradição possível com o plano 42: "Ativar todos" religaria a lista branca? | Não religa: a lista é estado separado e o lote a pula (A-D2/A-D3); o `ia_ativa` guardado não muda |
| 4 | Contradição possível com a decisão 13 do plano 42 (contato novo segue o padrão do tenant) | A decisão 13 continua para quem escreve e para `criar_manual`. A importação tem padrão próprio (desligado), escolhido na tela (B-D6) e registrado no §9 |
| 5 | A A2 falava em "menu da linha", mas a linha usa `IconButton`s | Corrigido para botão de ícone, com a referência de linha |
| 6 | Fronteira de camadas: `runtime_api` importando adaptador | Explicitado que só o `main` registra o provedor, como o `infrastructure_email`; `application` e `domain_*` sem infra |
| 7 | Uma linha da tabela "consegue" tinha uma dúvida em aberto (`BusinessName`) | Reescrita: não é importado sozinho |
| 8 | Limite por tenant dependia de RPC feita para login | Registrado em "não verificado", com alternativa (`SetCache` com contador e TTL) |
| 9 | Interruptor individual num contato da lista | Servidor aceita (inofensivo) e o app desabilita; registrado na A1 |
