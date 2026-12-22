# 44 — Plano: contatos e clientes (lista branca, agenda do celular, arquivo de contatos, cadastro por CNPJ)

> **Status:** plano (revisão 2) em 2026-12-16 — implementado na `dev` em 2026-12-22 (B3 e C4 por último); só a C5 aguarda decisão do dono. Revisão 2: pergunta de sincronização no pareamento, botão "Sincronizar contatos" que atualiza só o nome dos existentes, e importação de arquivo `.vcf`/`.csv`.
> **Canonizado:** a fonte da verdade é `.context/plans/contatos-lista-branca-agenda-cnpj.md` (plano completo e info_aux na pasta `.context/plans/contatos-lista-branca-agenda-cnpj/`); este arquivo é cópia de referência.

---

# Plano completo — Contatos e clientes: lista branca na tela de contatos, sincronização da agenda do celular, importação de arquivo de contatos e cadastro de cliente por CNPJ

Slug: `contatos-lista-branca-agenda-cnpj` · revisão 2 em 2026-12-16 (agenda: pergunta no pareamento, botão de sincronizar com atualização de nome e importação de arquivo `.vcf`/`.csv`) · revisão 1 em 2026-12-16 · base: `dev` em `47e372a2`; revisão 2 conferida em `72392591`.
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

### Frente B — Sincronizar os contatos da agenda do celular (revisão 2)

**Objetivo:** trazer para o sistema os contatos da agenda que o WhatsApp sincronizou com a conexão (só nome e número), por dois caminhos:
- **No pareamento:** quando o QR Code é lido e a conexão fica pareada, o sistema pergunta uma vez: "Deseja sincronizar os contatos do celular?". Com "Sim", faz a sincronização inicial. Com "Agora não", não importa nada.
- **Pelo botão "Sincronizar contatos"**, fixo no topo da tela de contatos: roda a sincronização de novo quando o atendente quiser.

A sincronização **só acrescenta e atualiza nomes**:
- cria quem é novo na agenda;
- atualiza o nome de quem já está cadastrado e tem outro nome na agenda;
- não apaga nem desativa ninguém;
- não mexe em IA nem na lista branca;
- não traz de volta contato excluído.

Antes de gravar, sempre mostra uma prévia com contagens e pede confirmação com o número exato. A regra completa está em B-D3 e na tabela de §3.

**Aceite:**
1. **Pergunta no pareamento.**
   - No diálogo de pareamento da tela **Conexões** e no passo "Conectar o WhatsApp" do onboarding (app Windows e painel web, que são o mesmo app Flutter), a pergunta aparece logo depois que o estado vira `connected`.
   - Ela aparece **uma vez por conexão**: a resposta fica gravada em `whatsapp_instance`, sem telefone, e não aparece de novo, nem no outro aparelho nem no painel.
   - Só aparece para quem tem `operacional:admin` ou `tenant:admin`. Para os demais, a conexão fica com a pergunta pendente até um administrador abrir a tela de contatos, onde ela aparece como faixa.
2. **"Sim" na pergunta.**
   - O diálogo mostra "Aguardando a agenda do WhatsApp… isso pode levar alguns minutos".
   - Quando a agenda chega, mostra a prévia e o botão "Sincronizar N contatos".
   - Fechar o diálogo antes disso não perde a resposta: a tela de contatos mostra a faixa "Sincronização pendente — revisar", que abre a mesma prévia.
3. **"Agora não".** Nada é importado, e o botão "Sincronizar contatos" continua disponível.
4. **Botão "Sincronizar contatos".** Fica no topo da tela de contatos, para quem é administrador e tem ao menos uma conexão com a capacidade `agenda`. Abre a prévia com as contagens:
   - novos;
   - com nome diferente (a atualizar);
   - sem alteração;
   - excluídos antes;
   - na lista branca;
   - sem telefone (LID), com a explicação;
   - só nome de perfil;
   - grupos e outros.

   A confirmação "Sincronizar N contatos" tem o número exato. Se o número mudou entre a prévia e a confirmação, nada é gravado e a prévia é refeita (`aplicado = false`).
5. **Regra de atualização** (teste de integração por linha da tabela de B-D3):
   - contato existente: só o nome muda, e o nome anterior vai para o histórico;
   - novo: é criado;
   - quem sumiu da agenda: continua como está;
   - excluído: não volta;
   - na lista branca: nada muda;
   - `ia_ativa` de contato existente: nunca muda.
6. **Desfazer** por 30 dias: apaga só os contatos **criados** pelo lote que nunca conversaram, não têm vínculo com cliente e não estão na lista branca. Nunca desfaz alteração de nome.
7. A tela diz: "Sincroniza com a agenda que o WhatsApp já enviou à conexão. Mudanças recentes no celular podem levar alguns minutos para aparecer."
8. Nenhum nome ou telefone aparece em log, span, métrica ou auditoria. A auditoria tem só contagens e o id do lote.
9. Conexão sem essa capacidade (Cloud API da Meta) não oferece a pergunta nem o botão.

### Frente D — Importar arquivo de contatos exportado do celular (revisão 2)

**Objetivo:** botão "Importar arquivo" na tela de contatos, que aceita o arquivo exportado pela agenda do celular ou por uma planilha:
- **vCard (`.vcf`)**, o formato padrão de exportação do Android e do iPhone;
- **CSV (`.csv`)**, de planilhas e do Google Contatos.

Interpretação registrada: o dono disse "VSV", que tomo como CSV; o vCard entra porque é o que o celular exporta de fato.

O servidor lê, valida e normaliza. A prévia e as regras de atualização são as mesmas da sincronização (B-D3). Funciona sem conexão de WhatsApp.

**Aceite:**
1. "Importar arquivo" abre o seletor do sistema com o filtro `.vcf` e `.csv`, no app Windows e no painel web.
2. **vCard 2.1, 3.0 e 4.0.**
   - Vários contatos no mesmo arquivo.
   - Nome por `FN`; sem `FN`, pelo `N` estruturado.
   - `TEL` múltiplo, com `TYPE=CELL`/`cell`/`CELL` sem `TYPE=` (2.1) e `tel:` URI (4.0).
   - Linhas dobradas; `QUOTED-PRINTABLE` e `CHARSET` (2.1).
   - Campo desconhecido é ignorado e contado como aviso. `PHOTO` é descartado.
3. **CSV.**
   - Separador `,` ou `;` detectado; codificação UTF-8 (com ou sem BOM) ou Windows-1252 detectada.
   - Cabeçalho reconhecido em pt-br e en: Nome, Name, First Name/Given Name, Last Name/Family Name, Telefone, Phone, Mobile, Celular, "Phone 1 - Value"…
   - Cabeçalho não reconhecido: a prévia mostra as colunas e as três primeiras linhas, e o administrador escolhe a coluna de nome (ou nome + sobrenome) e as de telefone antes de importar.
4. **Telefone.**
   - Aceita `+55`, espaços, parênteses e traços. Sem DDI, assume Brasil (`55`).
   - Número inválido é descartado e contado.
   - O cruzamento usa o número canônico com e sem o nono dígito (`domain_whatsapp::telefone::{normalizar, variantes}`).
5. **Prévia obrigatória**, com:
   - novos;
   - nomes a atualizar;
   - sem alteração;
   - ignorados por motivo: sem telefone válido, duplicado no próprio arquivo, na lista branca, excluído antes;
   - erros de linha (número da linha e motivo, sem o conteúdo).

   A confirmação tem o número exato, roda numa transação única e respeita o teto de 5.000 registros e 3 MB por arquivo.
6. **Origem e desfazer.** A origem `arquivo` fica gravada no contato e no lote. "Desfazer" vale por 30 dias, com a mesma regra da Frente B.
7. **Arquivo bruto.** O servidor não grava o arquivo em banco, disco, bucket ou cache. Ficam só os contatos normalizados e o lote. Nenhum nome ou telefone vai para log, span, métrica ou auditoria.
8. **Permissão.** Só `operacional:admin`/`tenant:admin` vê o botão, e o servidor recusa os demais.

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
| Plano anterior não executado | `.context/plans/contact-sync.md` (2026-10-02, `progress: 0`): a decisão D1 ("importar agenda? opt-in por conexão `whatsapp_instance.sincronizar_agenda`") ficou aberta. Este plano a resolve: **pergunta no pareamento (uma vez por conexão) + botão "Sincronizar contatos"**, sempre com prévia (revisão 2) |
| Quando a agenda chega ao store depois do pareamento (revisão 2; whatsmeow `54038813c47f` clonado e lido; evolution-go em `/tmp/evo_src`) | O whatsmeow **não** busca o app state no `PairSuccess` nem no `Connected`. A busca é disparada quando o aparelho principal envia as chaves (`AppStateSyncKeyShare`, `message.go:923-924` → `handleAppStateSyncKeyShare`, `:827-861`, que chama `FetchAppState` para todas as coleções na ordem de `appstate/keys.go:37`) ou por notificação `server_sync` (`notification.go:72-90`). A agenda fica na coleção `critical_unblock_low` (`appstate/keys.go:26`). Com versão local 0, a busca é um snapshot completo (`appstate.go:62-63`), gravado de uma vez por `PutAllContactNames`, **sem** `events.Contact` (`appstate.go:73-75,190-199`). Ao fim de cada coleção sai `events.AppStateSyncComplete`, que a evolution-go **não** repassa por webhook (`pkg/whatsmeow/service/whatsmeow.go:908-916`). Se a chave não chegar, o whatsmeow pede ao aparelho, e o mesmo pedido só se repete depois de 24 h (`appstate.go:172-174,505-545`). **Conclusão:** não há sinal de "agenda pronta". No caso normal ela chega em segundos ou dezenas de segundos (inferência). Com o aparelho offline, pode levar minutos ou não chegar |
| Telas de pareamento (revisão 2) | `clients/modulos/tenant_module/lib/src/features/conexoes/presentation/widgets/pareamento_dialog.dart:56-120` (polling `Timer.periodic`, `_conectado`, texto "WhatsApp conectado") e `clients/modulos/onboarding_module/lib/src/features/configuracao/presentation/pages/conexao_whatsapp_page.dart:63-112` (passo 5 do onboarding, `_Conectado`). O app `clients/apps/smart-core-tenant` tem `windows/` e `web/`: o "painel" é o mesmo app compilado para web, com as mesmas telas |
| Estado do pareamento no contrato | `admin.proto:1223-1233` (`GetMyWhatsappInstanceStatusResponse { connection_state = 1; qr_code = 2 }`), que é a consulta usada no polling. `MyWhatsappInstance` vai até o campo 10 (`admin.proto:2217-2241`) |
| Tabela da conexão | `whatsapp_instance` (`migrations/0008_whatsapp_sync.sql:4-25`, RLS + FORCE), alterada depois em `0023`, `0030`, `0038`, `0045` e `0054` |

**Importação de arquivo (revisão 2):**

| Peça | Evidência |
|---|---|
| Seleção de arquivo no Flutter | `file_picker: ^11.0.2` já é dependência de `operacional_module` e `treinamento_module` (`pubspec.yaml:44` e `:30`); o `tenant_module` passa a declará-la |
| Tamanho de mensagem na borda | `runtime_api/src/grpc_web.rs:12118-12127`: `tonic::transport::Server` sem `max_decoding_message_size`, então vale o padrão de **4 MB** do tonic por mensagem (`DEFAULT_MAX_RECV_MESSAGE_SIZE = 4 * 1024 * 1024` em `tonic-0.12.3/src/codec/mod.rs:100` e `tonic-0.14.6/src/codec/mod.rs:101`, as duas versões do lock). O `transport` interno usa prefixo `u32` (`crates/transport/src/framing.rs:25-44`), sem teto próprio |
| Upload hoje | `admin.proto` já tem `bytes` em mensagens (`ExportarQuadroResponse.csv`, `:894-898`) e upload por URL pré-assinada para mídia e treinamento (`:753-770`, `:2500-2507`). Esse segundo caminho grava objeto no bucket, o que esta frente evita de propósito (D-D2) |
| Decodificação Windows-1252 | `encoding_rs 0.8.35` já está no `Cargo.lock` (`:1387`) como dependência transitiva; passa a ser direta do crate de domínio. O crate `csv` **não** está no lock |
| Telefone canônico | `crates/domain_whatsapp/src/telefone.rs:33-41` (`normalizar`: 10–11 dígitos ganham `55`, 12–15 ficam), `:51-55` (`do_jid`) e `:67-90` (`variantes`, com e sem o nono dígito) |
| Exclusão definitiva | `crates/infrastructure_postgres/src/exclusao.rs:1-15`: o excluído "não volta", e a linha fica para auditoria. O índice único `(tenant_id, telefone) WHERE excluido_em IS NULL` (`0045:52-53`) permite recriar o número pelo cadastro manual |
| `tenant:admin` nas rotas `operacional:admin` | `runtime_api/src/rbac.rs:30-36,208`: `tenant:admin` implica todas as permissões (resolve o item que estava em "não verificado") |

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

### 2.5 Números livres (reconferidos na revisão 2, `dev` em `72392591`)
- **Migrações:**
  - A última em **todas** as 45 branches remotas continua sendo `0059_remetente_sem_sufixo_de_aparelho.sql`; nenhuma branch tem `0060`+.
  - Reservas deste plano:
    - `0060`: A1, lista branca;
    - `0062`: C2, cartão CNPJ;
    - **`0063`: origem, lote e histórico de nome**, entregue com a D1. Fica com o próximo número depois da `0062` reservada, por instrução do dono;
    - **`0064`: resposta da pergunta do pareamento**, entregue com a B2.
  - A `0061`, que a revisão 1 reservava para "origem e importação", fica **liberada**.
  - Convenção do repositório: o número cresce na ordem de merge. Se a D1 for mergeada antes da C2, a C2 passa a usar o próximo número livre no momento do merge, e não a `0062`.
  - Ponto técnico, conferido em `sqlx-core 0.9.1`, `src/migrate/migrator.rs:254-272,363-375`: o sqlx aplica toda migração ainda não aplicada, em ordem de versão, e só recusa quando uma **já aplicada** sumiu. Um número menor que chega depois não quebra o deploy, mas a regra acima evita a confusão.
- **Contrato:** reservados `MyContato.na_lista_branca = 15` (A1), `MyContato.origem = 16` (D1), `MyWhatsappInstance.agenda_pergunta_pendente = 11` e `agenda_sincronizacao_pendente = 12` e `GetMyWhatsappInstanceStatusResponse.agenda_pergunta_pendente = 3` (B2). As mensagens e RPCs novas não usam números de campo de mensagens existentes.
- **Plano:** o maior número em `doc_dev/planejamento/` é `44`, que é este plano.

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

### Agenda do celular (revisão 2: pergunta no pareamento + botão de sincronizar)
- **B-D1. Dois gatilhos, sempre a partir do store da conexão (`GET /user/contacts`):**
  - a pergunta "Deseja sincronizar os contatos do celular?" logo após o pareamento, **uma vez por conexão**;
  - o botão "Sincronizar contatos", fixo no topo da tela de contatos.

  Não há importação automática por evento nem em segundo plano: com "Sim", a sincronização ainda passa pela prévia. Motivo: é o pedido do dono (revisão 2). O pareamento grava a agenda no store sem emitir evento, e a prévia evita criar ou renomear contatos em silêncio. *Muda a revisão 1*, que tinha "importação só por botão".
- **B-D2. Só entram itens com nome da agenda (`FullName` ou `FirstName`) e JID de telefone (`@s.whatsapp.net`).** O cruzamento é pelo número canônico (`do_jid`, sem sufixo de aparelho; `variantes`, com e sem o nono dígito). Ficam fora e são contados à parte:
  - itens só com nome de perfil;
  - `@lid` sem telefone, com a explicação na prévia: "o WhatsApp não informou o número destes contatos";
  - grupos, `@broadcast` e `@newsletter`.

  Motivo: "contatos do celular" são os da agenda, e nome de perfil sem agenda é desconhecido do dono (LGPD, minimização).
- **B-D3. Regra de atualização** (vale para a sincronização e para o arquivo, D-D5). Cada item é classificado **na ordem abaixo**, e vale a primeira linha que casar:

  | # | Caso | Ação | Motivo |
  |---|---|---|---|
  | 1 | Sem telefone válido (LID sem número, número inválido, grupo) | Não entra; contado à parte, com a explicação | Sem número não há contato no sistema, que é chaveado pelo telefone |
  | 2 | Repetido no próprio lote (mesmo número canônico) | Fica a primeira ocorrência com nome; as demais são contadas como duplicadas | Evita duas linhas para a mesma pessoa e nome que oscila |
  | 3 | Número na lista branca (entrada ativa, por `contact_id` ou variantes) | Nada muda: não cria, não renomeia | O dono mandou o sistema ignorar esse número (A-D1); sincronizar não pode reabrir a porta |
  | 4 | Contato vivo (ativo ou inativo) já cadastrado, com o mesmo nome (comparado sem espaços nas pontas e com espaços internos colapsados) | Nada muda; conta como "sem alteração" | Nada a fazer |
  | 5 | Contato vivo (ativo ou inativo) já cadastrado, com outro nome na agenda | Atualiza **só** `nome_contato`; o contato **não** recebe `importacao_id`, que marca só quem o lote criou. O nome anterior vai para `contato_nome_historico`, com origem e lote. Ativo/inativo, `ia_ativa`, vínculo com cliente, telefone e lista branca não mudam | Pedido do dono: o nome do celular prevalece quando ele manda sincronizar; o histórico permite voltar atrás à mão |
  | 6 | Nome vazio na agenda para contato existente | Nada muda | Não se apaga nome com vazio |
  | 7 | Só existe contato **excluído** com esse número | Não recria; conta como "excluído antes" | A exclusão "não volta" (`exclusao.rs:1-15`) e pode ter sido pedido de eliminação do titular. O atendente pode recriá-lo de propósito pelo cadastro manual, como hoje |
  | 8 | Número que não está no sistema | Cria o contato com `nome_contato` da agenda, `origem` (`agenda_whatsapp` ou `arquivo`), `importacao_id` do lote e a IA padrão (B-D6) | Pedido do dono: quem entrou na agenda passa a existir no sistema |
  | 9 | Contato do sistema que **sumiu** da agenda | Nada muda: não apaga, não desativa | A sincronização nunca remove nada (pedido do dono). Sumir da agenda não é decisão sobre o atendimento |

  *Muda a revisão 1*, que dizia "contato existente nunca é alterado, nem o nome". Agora o contato existente tem o nome atualizado, e o resto não muda.
- **B-D3a. Opção na prévia: "Não atualizar nomes de contatos vinculados a clientes"**, desmarcada por padrão. A prévia mostra quantos dos "nomes a atualizar" estão vinculados a cliente. Motivo: o padrão segue o pedido do dono (atualizar), mas o contato de cliente costuma ter nome digitado pelo atendente ("João — Financeiro ACME"). É a regra "o sistema ganha" do `contact-sync`, oferecida como escolha explícita.
- **B-D4.** Absorvida pela linha 7 da tabela.
- **B-D5.** Absorvida pela linha 3 da tabela.
- **B-D6. A IA de contato existente nunca muda.** Contato **novo** criado pela sincronização ou pelo arquivo nasce com a IA **desligada**. A prévia oferece "seguir o padrão do tenant" (`tenants_tenantconfig.ia_contato_novo`). Motivo: a agenda do dono traz família, amigos e fornecedores, e ligar a IA para eles por padrão é o erro mais caro. É diferente da decisão 13 do plano 42, que vale para quem **escreve** ao tenant.
- **B-D7. Dois passos (simulação → confirmação com `esperado`), uma transação, trava consultiva por tenant e teto de 5.000 alterações por lote**, no molde do lote de IA. O `esperado` compara `novos + nomes_a_atualizar`.
  - **As opções fazem parte da prévia.** Mudar "IA dos novos" ou "não renomear clientes" refaz a simulação, e o `esperado` vale só para as opções com que foi calculado.
  - **O teto conta alterações** (novos + renomeados), e não itens lidos. "Sem alteração" não conta, para que uma agenda grande já sincronizada não fique travada.
    - Na **agenda**, acima do teto, a confirmação aplica as 5.000 primeiras alterações, ordenadas pelo telefone canônico, num lote atômico. A prévia avisa: "serão sincronizados 5.000 agora; clique de novo para o restante". O clique seguinte só encontra o restante, porque o que já foi aplicado vira "sem alteração".
    - No **arquivo**, o teto é de 5.000 registros, e o arquivo maior é recusado (D-D7).
  - **Confirmação com zero alterações** é aceita (`esperado = 0`). Ela registra um lote vazio, para tirar a pendência do pareamento (B2).

  Motivo: reuso do padrão já revisado, sem falha parcial. A agenda não pode ser "dividida" pelo usuário como um arquivo. Se as contagens mudarem entre a prévia e a confirmação, nada é gravado.
- **B-D8. Lote registrado (`contato_importacao`) com "Desfazer" por 30 dias.**
  - Apaga (DELETE) **só os contatos criados** pelo lote que nunca conversaram (`NOT EXISTS oraculo_atendimento`), não têm vínculo com cliente e não estão na lista branca.
  - **Nunca desfaz alteração de nome.** O histórico fica disponível para correção manual.
  - Lote que só renomeou não tem o que desfazer: o botão fica desabilitado, com "este lote só atualizou nomes".

  Motivo: importação por engano deve sumir de verdade (minimização). Reverter nome por lote poderia apagar correção feita depois.
- **B-D9. Permissão: `operacional:admin` ou `tenant:admin`** (`tenant:admin` implica todas, `rbac.rs:208`), para a pergunta, o botão, o arquivo e o desfazer. Motivo: importar dados de terceiros em massa é decisão do controlador (o tenant), no nível de quem administra a conexão.
- **B-D10. Capacidade opcional `AgendaDoAparelho` em `infrastructure_messaging`**, implementada só pela Evolution. Motivo: regra de honestidade do descritor (`canal.rs:1-13`); a Meta não tem agenda.
- **B-D11. A pergunta do pareamento fica gravada em `whatsapp_instance`** (`agenda_pareamento_resposta BOOLEAN NULL`, `agenda_pareamento_respondida_em`, `agenda_pareamento_respondida_por_id`). `NULL` quer dizer "ainda não perguntado". A resposta não guarda telefone. Ela só reaparece se a conexão for removida e criada de novo. Motivo: "uma vez por conexão" (pedido do dono). A coluna substitui o `sincronizar_agenda` proposto no `contact-sync`, sem ligar sincronização automática.
- **B-D12. A agenda não chega na hora do pareamento.** O app consulta `ContarAgendaDaConexao` a cada 5 s, a partir do "Sim", e considera a agenda pronta quando a contagem de itens com nome da agenda é maior que zero e duas leituras seguidas são iguais. O teto é de 3 min.
  - No teto com zero, mostra: "A agenda ainda não chegou do WhatsApp. Deixe o celular conectado à internet e tente de novo em alguns minutos pelo botão Sincronizar contatos."
  - Motivo: a evolution-go 0.7.3 não repassa nenhum sinal de "agenda pronta" nem tem rota para forçar a sincronização (§2.3). Medir com contagem é a única forma confiável.
- **B-D13. Limite declarado na tela:** "Sincroniza com a agenda que o WhatsApp já enviou à conexão. Mudanças recentes no celular podem levar alguns minutos para aparecer." Motivo: o botão lê o store; não força nova sincronização (§5).

### Arquivo de contatos (revisão 2)
- **D-D1. Formatos: vCard (`.vcf`, versões 2.1, 3.0 e 4.0) e CSV (`.csv`).** Motivo: vCard é o que o Android e o iPhone exportam, e CSV é o das planilhas, do Google Contatos e do Outlook. Juntos, cobrem os dois caminhos que o dono descreveu.
- **D-D2. O servidor lê, valida e normaliza.**
  - O app manda os bytes numa RPC (`bytes conteudo`, até 3 MB).
  - O `runtime_api` passa o conteúdo ao parser puro do crate novo `domain_contatos` e repassa ao `data_postgres` só a lista normalizada `{telefone, nome}`.
  - O app não interpreta o arquivo. A única exceção é remover `PHOTO`/`LOGO`/`SOUND` do vCard antes de enviar (D-D8).

  Motivo, em uma linha: uma regra só, testada no CI e igual para Windows e web, que o app não consegue contornar, sem o app guardar nada.
- **D-D3. Sem estado entre a prévia e a confirmação.** A confirmação reenvia o mesmo arquivo, com `esperado` e o SHA-256 do conteúdo devolvido pela prévia. Divergência gera `aplicado = false`. Motivo: nada de terceiros fica guardado no servidor entre os dois passos, nem em Redis, e reenviar o arquivo que o usuário acabou de escolher custa só uma requisição.
- **D-D4. Telefone.**
  - Tira `+`, espaços, parênteses, pontos e traços. Prefixo `00` de discagem internacional também sai.
  - Aplica `domain_whatsapp::telefone::normalizar`: 10–11 dígitos ganham `55`, 12–15 ficam.
  - Prefixo de operadora (`0 XX DDD …`, por exemplo `0 15 11 9…`) é reconhecido e removido.
  - O resto é inválido, descartado e contado.
  - O cruzamento usa `variantes`.

  Motivo: é a mesma regra da sincronização e do cadastro manual. O prefixo de operadora é comum em agendas antigas.
- **D-D5. Mesmas regras de atualização da sincronização (tabela de B-D3).** Origem `arquivo` no contato e no lote, IA desligada para novos (B-D6) e desfazer de 30 dias (B-D8). Motivo: o atendente não deve precisar aprender duas regras.
- **D-D6. Vários telefones no mesmo contato:** cada número válido e distinto vira um contato com o mesmo nome, porque o sistema é chaveado por telefone e cada número pode conversar. A prévia mostra "N contatos do arquivo geraram M números". Motivo: descartar o segundo número perderia o contato de quem usa dois aparelhos. **Substituída pelo plano 47 (F4b):** a importação cria um contato só, com todos os números; números que já são de contatos diferentes viram sugestão de duplicado, sem juntar sozinho.
- **D-D7. Tetos: 3 MB por arquivo, depois de tirar as fotos, e 5.000 registros (números) por arquivo.** Motivo: 3 MB fica abaixo dos 4 MB padrão do tonic por mensagem (`grpc_web.rs:12118`), com folga para o envelope. Uma agenda de 5.000 contatos sem foto ocupa em torno de 1 MB. 5.000 é o teto do lote de B-D7. Arquivo maior recebe a mensagem "divida o arquivo", e não há importação parcial, por atomicidade.
- **D-D8. Fotos embutidas: o app remove as propriedades `PHOTO`, `LOGO` e `SOUND`** (com as linhas de continuação) antes de enviar. A remoção é uma função pura e testada, e o arquivo de entrada aceita até 20 MB. O servidor ignora essas propriedades de qualquer forma. Motivo: a exportação do Android e do iPhone embute a foto em base64 e passa fácil de 3 MB. Remover a foto não é interpretar o contato.
- **D-D9. Codificação.**
  - O BOM UTF-8 é removido.
  - Sem BOM: UTF-8 válido é lido como UTF-8; inválido é lido como Windows-1252, com `encoding_rs`.
  - No vCard 2.1, valem `CHARSET=` e `ENCODING=QUOTED-PRINTABLE` por propriedade.
  - Nome com caractere de substituição (`U+FFFD`) ou com sinais de dupla decodificação (`Ã©`, `Ã£`) gera o aviso "N nomes podem estar com acentos quebrados", e a prévia mostra os três primeiros exemplos.

  Motivo: a exportação do Excel em pt-br sai em Windows-1252, e a do Google, em UTF-8.
- **D-D10. CSV.**
  - O separador é detectado entre `,` e `;`, pelo que dá o mesmo número de colunas nas primeiras linhas.
  - Aspas seguem a RFC 4180.
  - O cabeçalho é reconhecido por dicionário (pt-br e en, sem acento e sem maiúsculas): `nome`/`name`/`nome completo`/`display name`; `first name`/`given name`/`primeiro nome` + `last name`/`family name`/`sobrenome`; `telefone`/`phone`/`mobile`/`celular`/`mobile phone`/`phone N - value`, entre outros.
  - Célula com vários números separados por ` ::: ` (padrão do Google) é dividida.
  - Coluna `e-mail` é reconhecida e **descartada** (minimização, B-D2).
  - Sem nome e telefone reconhecidos, a prévia devolve as colunas e as 3 primeiras linhas, e o administrador escolhe o mapeamento, que vai no `mapeamento` da RPC.

  Motivo: a ferramenta tem que funcionar com a exportação do Google, do Outlook e de planilha feita à mão.
- **D-D11. Fórmula no CSV é texto.**
  - Nada é avaliado.
  - Nome que começa com `=`, `+`, `-` ou `@` é gravado como veio.
  - Qualquer exportação futura de contatos para CSV deve escapar esses prefixos (anotado no §7).

  Motivo: não há execução no servidor. O risco é a injeção de fórmula na reexportação para planilha.
- **D-D12. LGPD: o arquivo bruto não é guardado** em banco, disco, bucket, Redis, log ou span. A requisição vive só na memória do `runtime_api` durante a chamada. Ficam os contatos normalizados (nome e número) e o lote, com formato, contagens e hash do conteúdo, que não identifica ninguém. Motivo: o arquivo tem dados de terceiros e campos que não interessam (e-mail, endereço, aniversário, foto).
- **D-D13. Ordem de entrega: a importação por arquivo entra logo depois da A1**, antes da sincronização pela conexão. Motivo: não depende do WhatsApp nem do gate B0. É útil mesmo sem conexão e constrói o motor comum (classificação, lote, histórico, desfazer) que a B2 reaproveita só trocando a fonte dos itens.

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

### D1 — Importação de arquivo no servidor + motor comum de importação (`feature/importar-contatos-arquivo-servidor`)

- **Objetivo:** ler vCard e CSV, classificar pela tabela de B-D3, simular, aplicar e desfazer. É o motor que a B2 reaproveita.
- **Domínio:** crate novo `server/crates/domain_contatos`, sem I/O, com dependências `encoding_rs` (já no lock), `csv` 1.x (nova; conferir a API pelo Context7 na execução), `sha2` (já no `Cargo.lock`) e `domain_whatsapp` (telefone).
  - `item.rs`: `ItemDeAgenda { telefone: String, nome: String }`, o formato comum das duas fontes.
  - `vcard.rs`: `ler_vcard(&[u8]) -> Leitura`. Faz o desdobramento de linhas, lê 2.1/3.0/4.0, `FN` com `N` como alternativa, `TEL` múltiplo, `CHARSET` e `QUOTED-PRINTABLE`, `tel:` URI, propriedades agrupadas (`item1.TEL`). Propriedade desconhecida vira aviso contado; `PHOTO`/`LOGO`/`SOUND` são ignoradas.
  - `planilha.rs`: `ler_csv(&[u8], Option<Mapeamento>) -> Leitura | PrecisaMapeamento { colunas, amostra }`. Detecta separador e codificação, usa o dicionário de cabeçalhos (D-D10), divide ` ::: ` e trata fórmula como texto.
  - `telefone_br.rs`: `do_texto(&str) -> Option<String>`. Faz a limpeza, remove `00` e o prefixo de operadora e chama `domain_whatsapp::telefone::normalizar`.
  - `classificar.rs`: regra pura da tabela de B-D3, sobre `{ itens, existentes_por_variante, excluidos, lista_branca }` → contagens e ações. Fica separada do SQL para ser testada sem banco.
  - `Leitura { itens, descartes: { sem_telefone, invalidos, duplicados }, avisos: { campos_desconhecidos, acentos_suspeitos, exemplos_acentos }, erros_de_linha: Vec<(linha, motivo)> }`. Erros e avisos nunca carregam o conteúdo da linha, exceto os 3 exemplos de acento, que voltam só para a tela de quem enviou.
- **Banco — `0063_origem_lote_e_historico_do_contato.sql`:**
  - `contato_importacao`:
    - colunas: `id`, `tenant_id`, `origem VARCHAR(20)` (`agenda_whatsapp` | `arquivo`), `gatilho VARCHAR(20)` (`pareamento` | `botao` | `arquivo`), `instance_id INT NULL REFERENCES whatsapp_instance(id) ON DELETE SET NULL`, `formato VARCHAR(10) NULL` (`vcf` | `csv`), `conteudo_sha256 CHAR(64) NULL`, `criado_por_id`, `criado_em`, `contagens JSONB`, `ia_ativa BOOLEAN`, `desfeita_em`, `desfeita_por_id`;
    - RLS + FORCE e política de tenant.
  - `oraculo_contato`:
    - `origem VARCHAR(20) NULL` (`NULL` = legado; `mensagem`, `manual`, `agenda_whatsapp`, `arquivo`);
    - `importacao_id INT NULL REFERENCES contato_importacao(id) ON DELETE SET NULL`;
    - índice `(tenant_id, importacao_id) WHERE importacao_id IS NOT NULL`.
  - `contato_nome_historico`:
    - colunas: `id`, `tenant_id`, `contato_id REFERENCES oraculo_contato(id) ON DELETE CASCADE`, `nome_anterior`, `nome_novo`, `origem`, `importacao_id NULL`, `alterado_por_id`, `alterado_em`;
    - RLS + FORCE;
    - índice `(tenant_id, contato_id, alterado_em DESC)`.
  - Colunas nullable, sem default que reescreva linhas.
  - Os GRANTs vêm do `ALTER DEFAULT PRIVILEGES` da `0018` (ver o README das migrations).
- **Repositório:** `src/clientes/importacao.rs` (novo), com o motor comum.
  - `aplicar_itens(tx, ctx, fonte: FonteDoLote, itens, ia_ativa, nao_renomear_de_clientes, simulacao, esperado, teto)`:
    - trava consultiva `hashtext('importacao:' || tenant)`;
    - carrega existentes vivos, excluídos e lista branca pelas variantes de todos os números, numa consulta por classe com `tenant_id = $tenant AND telefone = ANY($)`. O `tenant_id` fica explícito em toda query, além do RLS;
    - chama `domain_contatos::classificar`;
    - aplica o teto de alterações (B-D7);
    - `INSERT ... ON CONFLICT (tenant_id, telefone) WHERE excluido_em IS NULL DO NOTHING` para os novos;
    - `UPDATE oraculo_contato SET nome_contato` para os renomeados, mais `INSERT` em `contato_nome_historico`;
    - grava o lote com as contagens.
  - `desfazer(tx, ctx, importacao_id)`:
    - faz DELETE dos contatos **criados** pelo lote (`tenant_id = $tenant AND importacao_id = $1 AND origem IN ('agenda_whatsapp','arquivo')`) sem atendimento, sem `oraculo_cliente_contatos` e fora da lista branca;
    - não toca em `contato_nome_historico` de contatos que ficam;
    - marca `desfeita_em`;
    - recusa depois de 30 dias e em lote de outro tenant (RLS).
  - `salvar` (contato que escreve) e `criar_manual` passam a gravar `origem` (`mensagem`/`manual`), e o renomear manual (`atualizar`) passa a gravar histórico com origem `manual`.
- **Borda:** `runtime_api/src/grpc_web.rs`, RPC `ImportarContatosDeArquivo`. Valida o tamanho (3 MB) antes de ler, chama `domain_contatos` na própria `runtime_api` (puro, sem I/O) e encaminha `{itens, fonte}` ao `data_postgres` (rota `AplicarContatosImportados`). O tenant vem das claims.
- **Contrato (`admin.proto`, só acréscimos):**
  ```proto
  // MyContato
  optional string origem = 16;   // mensagem | manual | agenda_whatsapp | arquivo; vazio = legado
  message MapeamentoDeColunas { int32 coluna_nome = 1; int32 coluna_sobrenome = 2; repeated int32 colunas_telefone = 3; } // -1 = ausente
  message ImportarContatosDeArquivoRequest {
    string nome_arquivo = 1;      // só para detectar o formato pela extensão; não é gravado
    bytes conteudo = 2;           // até 3 MB, já sem PHOTO/LOGO/SOUND
    bool simulacao = 3;
    int32 esperado = 4;           // novos + nomes_a_atualizar; obrigatório fora da simulação
    string conteudo_sha256 = 5;   // devolvido pela prévia; obrigatório fora da simulação
    bool ia_ativa = 6;            // padrão da tela: false (B-D6)
    bool nao_renomear_de_clientes = 7;
    MapeamentoDeColunas mapeamento = 8; // só CSV sem cabeçalho reconhecido
  }
  message ContagensDeImportacao {
    int32 novos = 1; int32 nomes_a_atualizar = 2; int32 sem_alteracao = 3;
    int32 excluidos_antes = 4; int32 na_lista_branca = 5; int32 sem_telefone = 6;
    int32 duplicados = 7; int32 nomes_de_clientes_a_atualizar = 8;
    int32 so_nome_de_perfil = 9; int32 grupos_e_outros = 10; // só agenda
    int32 acima_do_teto = 11;   // alterações que ficam para o próximo clique (agenda)
  }
  message ErroDeLinha { int32 linha = 1; string motivo = 2; }
  message ImportarContatosDeArquivoResponse {
    bool simulacao = 1; bool aplicado = 2; ContagensDeImportacao contagens = 3;
    string formato = 4; string conteudo_sha256 = 5; int32 importacao_id = 6;
    repeated ErroDeLinha erros = 7;            // no máximo 50; o total vem em `total_erros`
    int32 total_erros = 8; int32 campos_desconhecidos = 9; int32 acentos_suspeitos = 10;
    repeated string exemplos_acentos = 11;     // até 3, só nesta resposta
    bool precisa_mapeamento = 12; repeated string colunas = 13;
    repeated LinhaDeAmostra amostra = 14;      // até 3 linhas, só nesta resposta
    int32 registros_no_arquivo = 15; int32 numeros_gerados = 16;
  }
  message LinhaDeAmostra { repeated string celulas = 1; }
  message ImportacaoDeContatos {
    int32 id = 1; int64 criado_em = 2; string origem = 3; string gatilho = 4;
    int32 criados = 5; int32 renomeados = 6; int32 removiveis = 7;
    bool desfeita = 8; bool pode_desfazer = 9;
  }
  message ListarImportacoesDeContatosResponse { repeated ImportacaoDeContatos itens = 1; }
  message DesfazerImportacaoDeContatosRequest { int32 importacao_id = 1; }
  message DesfazerImportacaoDeContatosResponse { int32 removidos = 1; int32 mantidos = 2; }
  rpc ImportarContatosDeArquivo(ImportarContatosDeArquivoRequest) returns (ImportarContatosDeArquivoResponse);
  rpc ListarImportacoesDeContatos(SimpleEmptyRequest) returns (ListarImportacoesDeContatosResponse);
  rpc DesfazerImportacaoDeContatos(DesfazerImportacaoDeContatosRequest) returns (DesfazerImportacaoDeContatosResponse);
  ```
  Usar o nome de mensagem vazia que o proto já tem; conferir na execução.
- **`rbac.rs`:** as três com `["operacional:admin"]`, mais testes (`clientes:write` sozinho é negado).
- **Risco:**
  - Variedade dos arquivos reais. Mitigação: dicionário de cabeçalhos, mapeamento manual e fixtures de cada exportador.
  - Nome quebrado por codificação. Mitigação: detecção e aviso (D-D9).
  - Arquivo grande. Mitigação: tetos (D-D7) e remoção de fotos no app (D-D8).
  - Corrida. Mitigação: `esperado`, SHA-256 e `aplicado = false`.
- **LGPD:**
  - Arquivo bruto não guardado (D-D12).
  - Só nome e telefone; e-mail descartado.
  - Origem e lote rastreáveis.
  - Desfazer apaga de verdade.
  - O histórico de nome segue o contato (`ON DELETE CASCADE`). Se um dia houver anonimização por pedido do titular, ela precisa limpar também `contato_nome_historico`, o que fica registrado no README das migrations.
  - Aviso na tela: "o arquivo contém dados de terceiros; o tenant responde pela finalidade".
- **Observabilidade e auditoria:**
  - a) Spans `ImportarContatosDeArquivo` (runtime; campos `formato`, `simulacao`, `aplicado`, `registros`, `tamanho_bytes`, sem nome do arquivo) e `contatos.importar` (`skip_all`, contagens).
  - b) `audit_log` com `importacao_id`, `origem`, `gatilho`, `formato`, contagens, `ia_ativa`, `user_id` e `user_agent`:
    - `contato.importacao_aplicada`, só quando aplica;
    - `contato.importacao_desfeita`, com `removidos` e `mantidos`.
  - c) Nenhum nome, telefone, nome de arquivo ou conteúdo em log, span, métrica ou auditoria.
  - Métrica `smartcore_contatos_importados_total{origem,resultado}`, com `resultado` = `criado` | `renomeado`.
- **Validação (CI, sem compilar no servidor):**
  - Unitários do `domain_contatos`, com fixtures fictícias (telefones `5500000000xxx`, nomes inventados):
    - vCard 2.1 com `QUOTED-PRINTABLE` e `CHARSET=UTF-8`, e com `TEL;CELL:`;
    - vCard 3.0 com `TYPE=CELL`, `item1.TEL` e linha dobrada;
    - vCard 4.0 com `tel:` URI;
    - vCard com `PHOTO` base64 e campo desconhecido;
    - CSV com vírgula e com ponto e vírgula, com aspas e quebra de linha na célula;
    - CSV UTF-8 com BOM e Windows-1252 (`João`, `Conceição`);
    - CSV do Google (`Phone 1 - Value` com ` ::: `) e do Outlook (`Mobile Phone`);
    - cabeçalho desconhecido → `PrecisaMapeamento`;
    - fórmula `=HYPERLINK(...)` como texto;
    - telefone com `+55`, sem DDI, com `00`, com prefixo de operadora, fixo, inválido;
    - duplicado com e sem o nono dígito;
    - acento suspeito detectado.
  - `classificar`: uma linha da tabela de B-D3 por teste.
  - Integração com banco real:
    - contagens de cada classe;
    - existente com outro nome → renomeado e histórico gravado, com `ia_ativa`, `ativo` e vínculo intactos;
    - `nao_renomear_de_clientes`;
    - excluído não volta;
    - lista branca intacta;
    - `esperado`/SHA divergentes não gravam;
    - teto de alterações (arquivo recusado acima de 5.000; agenda aplicada em cliques sucessivos, sem repetir);
    - confirmação com zero alterações grava lote vazio;
    - mudar opção depois da prévia invalida o `esperado`;
    - RLS;
    - desfazer apaga só os criados elegíveis, não reverte nome e recusa depois de 30 dias e em lote de outro tenant.
  - `rbac`.

### D2 — Importação de arquivo no app (`feature/importar-contatos-arquivo-app`)

- **Arquivos:**
  - `clients/modulos/tenant_module/pubspec.yaml`: `file_picker: ^11.0.2`, a mesma versão do `operacional_module`.
  - `tenant_module/lib/src/features/contatos/...`: datasource, repository, usecase e parameters para `importarArquivo`, `listarImportacoes` e `desfazerImportacao`.
  - `.../domain/services/remover_fotos_vcard.dart` (novo): função pura de D-D8, com teste.
  - `.../presentation/widgets/dialogo_importar_arquivo.dart` (novo):
    - seleção (`FileType.custom`, `allowedExtensions: ['vcf','csv']`, `withData: true`, para funcionar no web);
    - teto local de 20 MB e remoção das fotos;
    - prévia com as contagens, os erros de linha, os avisos de acento e, para CSV não reconhecido, o passo de mapeamento com a amostra;
    - opções "IA dos novos" (desligada) e "Não atualizar nomes de contatos vinculados a clientes";
    - aviso de LGPD;
    - botão "Importar N contatos".
  - `.../presentation/widgets/dialogo_importacoes.dart` (novo): histórico dos lotes (sincronização e arquivo) com "Desfazer". Lote que só renomeou fica com o botão desabilitado.
  - `contatos_page.dart`: ações "Importar arquivo" e "Importações" no `actions` do `AppScaffold`, com a chave nova `'/tenant/contatos/importar': ['operacional:admin']` em `permissoes_de_tela.dart`. Selo de origem na linha (`origem`).
- **Validação (CI):**
  - Widget tests:
    - sem permissão, sem botão;
    - arquivo acima de 20 MB recusado no app;
    - prévia com contagens;
    - fluxo de mapeamento;
    - `aplicado = false` refaz a prévia;
    - desfazer.
  - Teste unitário de `remover_fotos_vcard`.
  - `flutter analyze`.
- **Na dev:** importar um `.vcf` e um `.csv` **fictícios**, gerados para o teste e commitados como fixtures. Conferir no banco por contagem (`origem = 'arquivo'`) e desfazer. Nunca usar agenda real.

### B0 — Gate: medir o store da conexão da dev (meio dia, sem código de produto)

- **Objetivo:** confirmar com dado real, **só com contagens**, o que `GET /user/contacts` devolve:
  - total;
  - `@s.whatsapp.net` × `@lid`;
  - com `FullName`/`FirstName`;
  - só `PushName`;
  - grupos.
- **Revisão 2:** medir também **quanto tempo a agenda leva para chegar depois de um pareamento**. Num pareamento de teste com um aparelho do time (nunca o número de cliente), contar a cada 5 s os itens com nome da agenda, desde o `connected` até a contagem estabilizar, e registrar só os tempos e as contagens. O resultado calibra o teto de 3 min de B-D12.
- **Como:** script de leitura executado dentro da rede `evolution_net`, que imprime só as contagens (nenhum nome ou número na saída nem em arquivo). Token lido do banco cifrado pelo caminho do `data_whatsapp`. Nada é gravado.
- **Gate:** se `@lid` sem telefone passar de ~30% dos itens com nome da agenda, entra a **B1b**: patch `contacts-pn.patch` na imagem `evolution-go-wa`, que devolve também o `pnJID`/telefone resolvido por `Store.LIDs.GetPNForLID`. Pelo molde de `docker/evolution/wa-version/` e `evolution-wa-version.yml`, isso é infra compartilhada e exige `deploy-infra.yml` com aprovação.
- **Registro:** contagens e tempos no `info_aux` deste plano.

### B1 — Agenda no provedor (`feature/agenda-do-aparelho-provedor`)

- **Objetivo:** o `data_whatsapp` sabe listar e contar a agenda de uma conexão.
- **Arquivos:**
  - `server/crates/infrastructure_messaging/src/lib.rs`: trait opcional `AgendaDoAparelho { async fn listar_agenda(&self, instancia: &str, token: &SecretString) -> Result<Vec<ItemBrutoDaAgenda>, MessagingProviderError> }` e `fn agenda(&self) -> Option<&dyn AgendaDoAparelho>` na fachada.
  - `canal.rs`: `Capacidade::Agenda`, derivada pela descoberta de traits.
  - `server/crates/infrastructure_evolution/src/provider.rs`: `GET {base}/user/contacts` com `apikey`, timeout de 30 s, desembrulho de `{data}` e parse tolerante de `Jid`, `FullName`, `FirstName`, `PushName` e `BusinessName`. Corpo de erro truncado e nunca logado.
  - `server/apps/data_whatsapp/src/main.rs`:
    - rota `ListarAgendaDaConexao { instance_id }`: decifra o token, chama e **filtra no servidor** (B-D2) com `domain_whatsapp::agenda`. Devolve `{ itens: [ItemDeAgenda {telefone, nome}], descartados: {so_perfil, lid, grupos, outros} }`;
    - rota `ContarAgendaDaConexao { instance_id }` (revisão 2): a mesma leitura, mas devolve só `{ com_nome_da_agenda, total }`, sem nenhum item, para o polling de B-D12.
  - Regra pura de filtragem em `domain_whatsapp::agenda` (novo módulo, sem I/O). Ela produz o `domain_contatos::ItemDeAgenda` da D1. Se a dependência `domain_whatsapp → domain_contatos` criar ciclo (o `domain_contatos` usa o telefone do `domain_whatsapp`), o tipo comum fica em `domain_whatsapp::agenda` e o `domain_contatos` o reexporta. Decidir na execução pelo grafo de crates.
- **Contrato:** interno, JSON do `transport`. Nada no `admin.proto` ainda.
- **Migração:** nenhuma.
- **Risco:** resposta grande (milhares de itens). Mitigação: o `transport` não tem teto próprio (prefixo `u32`, `framing.rs:25-44`), e 10.000 itens dão ~1 MB.
- **LGPD:** nomes e números atravessam a memória, sem persistir e sem log.
- **Observabilidade:** spans `agenda.listar` e `agenda.contar`, com `err` só aqui, porque todo erro é de infra. Corpo truncado e contagens como campos.
- **Validação (CI):**
  - Fixture anonimizada (telefones `5500000000xxx`) no formato real da B0.
  - Testes do filtro: PN, LID, grupo, só perfil, `FirstName` sem `FullName`, sufixo de aparelho.
  - Testes do parse.
  - Teste de capacidade: a Meta não declara `Agenda`.

### B2 — Sincronização no servidor (`feature/sincronizar-agenda-servidor`)

- **Objetivo:** simular e aplicar a sincronização da agenda com o motor da D1, além de gravar a resposta da pergunta do pareamento.
- **Banco — `0064_pergunta_agenda_no_pareamento.sql`:**
  - `whatsapp_instance`: `agenda_pareamento_resposta BOOLEAN NULL`, `agenda_pareamento_respondida_em TIMESTAMPTZ NULL`, `agenda_pareamento_respondida_por_id INT NULL`.
  - Conexões que **já existem** recebem `agenda_pareamento_resposta = FALSE` no backfill, para não serem perguntadas de repente. O botão continua disponível para elas.
  - Nenhuma outra linha muda.
- **Repositório:**
  - `importacao.rs` (D1) ganha a fonte `FonteDoLote::Agenda { instance_id, gatilho }`, sem regra nova.
  - `src/integracoes/instancias.rs` (ou o módulo atual de `whatsapp_instance`): `responder_pergunta_agenda(tx, ctx, instance_id, sincronizar)`, idempotente. A primeira resposta vale, e as seguintes são ignoradas com `alterado = false`.
  - A listagem e o status de conexão passam a calcular:
    - `agenda_pergunta_pendente = resposta IS NULL AND connection_state = 'connected' AND capacidade agenda`;
    - `agenda_sincronizacao_pendente = resposta AND NOT EXISTS (lote aplicado desta conexão)`.
- **Borda (orquestração):** `runtime_api/src/grpc_web.rs`:
  - `SincronizarContatosDaAgenda`: chama `ListarAgendaDaConexao` no `data_whatsapp` e depois `AplicarContatosImportados` no `data_postgres`, com os itens e `gatilho`. O tenant vem das claims, e a conexão é conferida como do tenant.
  - `ContarAgendaDaConexao`: só repassa a contagem.
  - `ResponderPerguntaDaAgenda`: grava a resposta.
- **Contrato (`admin.proto`, só acréscimos):**
  ```proto
  // MyWhatsappInstance
  bool agenda_pergunta_pendente = 11;      // conectada, com capacidade e sem resposta
  bool agenda_sincronizacao_pendente = 12; // respondeu "sim" e nenhum lote desta conexão foi aplicado
  // GetMyWhatsappInstanceStatusResponse
  bool agenda_pergunta_pendente = 3;   // true logo após o pareamento, até alguém responder
  message SincronizarContatosDaAgendaRequest {
    int32 instance_id = 1;
    bool simulacao = 2;
    int32 esperado = 3;               // novos + nomes_a_atualizar; obrigatório fora da simulação
    bool ia_ativa = 4;                // padrão da tela: false (B-D6)
    bool nao_renomear_de_clientes = 5;
    string gatilho = 6;               // "pareamento" | "botao"
  }
  message SincronizarContatosDaAgendaResponse {
    bool simulacao = 1; bool aplicado = 2; ContagensDeImportacao contagens = 3; int32 importacao_id = 4;
  }
  message ContarAgendaDaConexaoResponse { int32 com_nome_da_agenda = 1; int32 total = 2; }
  message ResponderPerguntaDaAgendaRequest { int32 instance_id = 1; bool sincronizar = 2; }
  message ResponderPerguntaDaAgendaResponse { bool alterado = 1; }
  rpc SincronizarContatosDaAgenda(SincronizarContatosDaAgendaRequest) returns (SincronizarContatosDaAgendaResponse);
  rpc ContarAgendaDaConexao(MyWhatsappInstanceIdRequest) returns (ContarAgendaDaConexaoResponse);
  rpc ResponderPerguntaDaAgenda(ResponderPerguntaDaAgendaRequest) returns (ResponderPerguntaDaAgendaResponse);
  ```
  O `ImportarContatosDaAgenda` da revisão 1 deixa de existir; o nome passa a ser `SincronizarContatosDaAgenda`, que é o termo do dono.
- **`rbac.rs`:** as três com `["operacional:admin"]`, mais testes.
- **Risco:**
  - Agenda vazia logo após o pareamento. Mitigação: polling com teto e mensagem (B-D12); a resposta "sim" fica gravada e a faixa da tela de contatos retoma depois.
  - Renomear em massa por engano. Mitigação: prévia com a contagem de nomes a atualizar e de vinculados a clientes, opção B-D3a e histórico.
  - Corrida. Mitigação: `esperado` e `aplicado = false`.
- **LGPD:** as mesmas da D1. A resposta da pergunta não leva telefone. A auditoria `contato.pergunta_agenda_respondida` registra `instance_id`, `sincronizar` e `user_id`.
- **Observabilidade e auditoria:**
  - Spans `SincronizarContatosDaAgenda` e `ContarAgendaDaConexao` (só `instance_id`, `tenant_id` e contagens).
  - Auditoria `contato.importacao_aplicada` com `origem = agenda_whatsapp` e `gatilho`, mais `contato.pergunta_agenda_respondida`.
  - Métrica `smartcore_contatos_importados_total{origem="agenda_whatsapp",…}`.
- **Validação (CI):**
  - Integração com banco real, além da D1:
    - resposta da pergunta idempotente, com a primeira valendo;
    - backfill das conexões existentes = `FALSE`;
    - `agenda_pergunta_pendente` só para conexão conectada, com capacidade e sem resposta;
    - lote com `gatilho = pareamento`.
  - Teste do orquestrador com mock do `data_whatsapp`.
  - `rbac`.

### B3 — Sincronização no app (`feature/sincronizar-agenda-app`)

- **Arquivos:**
  - `tenant_module/lib/src/features/contatos/...`: datasource, repository e usecase `sincronizarAgenda`, `contarAgenda` e `responderPerguntaAgenda`.
  - `presentation/widgets/dialogo_sincronizar_agenda.dart` (novo), usado pelo botão, pela faixa e pelo pareamento:
    - escolha da conexão, só as com capacidade `agenda`, com seleção automática quando houver uma só;
    - estado "aguardando a agenda" com o polling de B-D12 e o texto "isso pode levar alguns minutos";
    - prévia com as contagens e a explicação do LID;
    - opções "IA dos novos" (desligada) e "Não atualizar nomes de contatos vinculados a clientes";
    - aviso de LGPD e o texto de limite de B-D13;
    - botão "Sincronizar N contatos".
  - `contatos_page.dart`: botão "Sincronizar contatos" fixo no `actions` do `AppScaffold`, com ícone de sincronizar e tooltip com o texto de B-D13, sob a chave `'/tenant/contatos/importar'`. Faixa "Sincronização pendente — revisar" quando alguma conexão tem `agenda_sincronizacao_pendente` ou `agenda_pergunta_pendente`; no segundo caso, a faixa faz a pergunta.
  - `clients/modulos/tenant_module/lib/src/features/conexoes/presentation/widgets/pareamento_dialog.dart`: quando `_conectado` vira `true` e o status traz `agenda_pergunta_pendente`, mostra a pergunta "Deseja sincronizar os contatos do celular?" com "Sim, sincronizar" e "Agora não". A resposta vai por `ResponderPerguntaDaAgenda`; com "Sim", abre o `dialogo_sincronizar_agenda` com `gatilho = pareamento`.
  - `clients/modulos/onboarding_module/lib/src/features/configuracao/presentation/pages/conexao_whatsapp_page.dart` (`_Conectado`), mais o datasource e os models do `configuracao`: a mesma pergunta. Com "Sim", o onboarding **não espera** a agenda: grava a resposta e segue. A sincronização fica pendente e aparece como faixa na tela de contatos. Motivo: não prender o passo do onboarding em até 3 min.
- **Validação (CI):**
  - Widget tests:
    - pergunta só com `agenda_pergunta_pendente` e permissão;
    - "Agora não" grava e fecha;
    - "Sim" mostra o aguardando e depois a prévia;
    - teto de 3 min com a mensagem;
    - faixa pendente;
    - botão sem permissão some;
    - `aplicado = false` refaz a prévia.
  - `flutter analyze`.
- **Na dev:** parear uma conexão de teste com aparelho do time, responder "Sim", acompanhar o tempo até a prévia (só contagens no relatório), sincronizar, renomear um contato de teste no celular, clicar em "Sincronizar contatos" e conferir no banco por contagem a linha no `contato_nome_historico`. Depois desfazer. Nada de nome ou número no relatório.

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
| Ler os contatos que a conexão conhece, com o nome da agenda do aparelho principal, quando o administrador responde "Sim" no pareamento ou clica em "Sincronizar contatos" | `routes.go:136`, `user_service.go:366-391`, whatsmeow `appstate.go:190-199,301-306` |
| Refletir alterações feitas na agenda depois do pareamento: o whatsmeow aplica os patches incrementais ao store mesmo sem webhook | `appstate.go:231-306` (`dispatchAppState` grava no store) |
| Distinguir "da agenda" (`FullName`/`FirstName`) de "só nome de perfil" (`PushName`) | `ContactInfo`, `user_service.go:41-48` |
| Ver o nome comercial do WhatsApp Business (`BusinessName`) | Mesmo `ContactInfo`. Não é importado sozinho: B-D2 exige o nome da agenda |
| Saber quando a agenda chegou depois do pareamento, pela contagem | `ContarAgendaDaConexao` com polling de 5 s e teto de 3 min (B-D12). Não há evento de "pronto" (§2.3) |
| Atualizar o nome de contato existente e criar os novos, sem apagar ninguém | Regra de B-D3, aplicada no banco do Smart Core; a agenda é só a fonte |
| Importar a agenda exportada do celular como arquivo `.vcf` ou `.csv`, sem depender da conexão | Frente D |

| Não consegue | Por quê |
|---|---|
| Ler a agenda do telefone diretamente | O servidor só vê o que o WhatsApp sincroniza com o aparelho vinculado (app state); não há rota de agenda do sistema operacional |
| Trazer contatos que não usam WhatsApp | A agenda sincronizada é a do WhatsApp; **não verificado** se itens sem conta entram no app state |
| Garantir o telefone de todo item | Itens chaveados por LID chegam sem número (`redacted_phone` no store; a evolution-go devolve só o `Jid`). Mitigação condicionada ao gate B0: patch B1b |
| Forçar uma nova sincronização completa da agenda pelo botão | A evolution-go não expõe `FetchAppState` (nenhuma rota; `routes.go` só tem `/user/contacts` e `/chat/history-sync`). A busca completa só acontece quando o aparelho envia as chaves do app state ou o servidor manda `server_sync` (`message.go:923-924`, `notification.go:72-90`). O botão lê o estado atual do store, e a tela diz isso (B-D13) |
| Saber na hora do pareamento que a agenda está pronta | Nenhum evento de "agenda pronta" chega ao Smart Core: `AppStateSyncComplete` não vira webhook (`whatsmeow.go:908-916`), e o snapshot inicial não emite `events.Contact`. Por isso há o polling por contagem (B-D12). Com o celular offline, a agenda pode demorar minutos ou não chegar até o próximo envio de chaves |
| Desfazer uma renomeação pelo lote | Por decisão (B-D8): o desfazer só apaga contatos criados; o nome anterior fica em `contato_nome_historico` para correção manual |
| Usar o "pedido de histórico" como sincronização de contatos | `POST /chat/history-sync` pede mensagens antigas de um chat (`chat_service.go:219-243`), não a agenda |
| Gravar de volta no celular, trazer e-mail, foto ou outros campos da agenda | Não há rota de escrita; a ação de contato só tem nome, LID, PN, username e aniversário (proto `:1178-1186`). A foto continua no fluxo de avatar existente |
| Sincronizar em tempo real | Por decisão (B-D1): o evento `CONTACT` segue fora da assinatura (`provider.rs:898-917`); o acompanhamento de nomes é do plano `contact-sync` |

---

## 6. Dependências e paralelismo

```
A1 ──► A2
A1 ──► D1 ──► D2                          (D1: motor comum de importação + arquivo; migração 0063)
C0 (independente, pode ir primeiro: corrige recusa de CNPJ com letras)
B0 (gate) ──► B1 ──► B2 ──► B3            (B2 reaproveita o motor da D1; migração 0064)
              D1 ────┘
C1 ──► C2 ──► C3 ──► C4 (opcional)        C5 fora do ciclo (decisão do dono)
```

- Ordem de entrega (revisão 2):
  - **A1** primeiro, porque o dono pediu "primeiramente" a lista branca;
  - **A2** e **D1** em paralelo;
  - **D2**, depois da A2, porque as duas mexem em `contatos_page.dart`;
  - **B0 → B1 → B2 → B3**;
  - por fim **C1 → C2 → C3**;
  - **C0** em paralelo com tudo.

  A importação por arquivo vem antes da sincronização pela conexão (D-D13).
- Em paralelo sem conflito:
  - C0 com qualquer fase;
  - B0 e B1 durante A2, D1 e D2;
  - C1 (porta, crate e RPC sem banco) durante B2 e B3.
- Conflito de arquivo a coordenar: `admin.proto`, `grpc_web.rs`, `rbac.rs`, `permissoes_de_tela.dart` e `contatos_page.dart` mudam em A, D, B e C. Uma branch por vez faz merge na `dev`, e a seguinte faz rebase antes do PR. Os números ficam reservados por este plano e são reconferidos na execução:
  - `MyContato`: 15 e 16;
  - lote de IA: 7;
  - `MyWhatsappInstance`: 11 e 12;
  - status da conexão: 3;
  - `DadosMyCliente`: 19–22;
  - migrações: 0060, 0062, 0063 e 0064; a 0061 fica liberada (§2.5).

---

## 7. Riscos

| Risco | Mitigação |
|---|---|
| Lista branca mal aplicada: o dono queria só calar a IA e perde a conversa no sistema | Diálogo explica a diferença e aponta o interruptor de IA (A-D4); retirar da lista é imediato; entrada é desativada, não apagada |
| Lista branca não reconhecer o contato por formato do telefone | Ingestão já casa variantes; selo por `contact_id` + telefone; backfill e vínculo na escrita (A-D9) |
| "Ativar todos" religar contato da lista | Lote exclui a lista e conta à parte; teste de integração |
| Contato duplicado na importação | Classificação pelas variantes; `ON CONFLICT DO NOTHING`; duplicata dentro do próprio lote eliminada |
| Importar agenda pessoal inteira com IA ligada | IA desligada por padrão nos novos (B-D6); IA de existentes nunca muda; prévia com contagens; desfazer em 30 dias |
| Sincronização renomear em massa contatos com nome melhor no sistema (cliente, apelido do atendente) | Prévia mostra "nomes a atualizar" e quantos são de clientes; opção de não renomear vinculados a clientes (B-D3a); histórico do nome anterior; o desfazer não reverte nome, de propósito (B-D8) |
| Agenda demorar ou não chegar depois do pareamento | Polling por contagem com teto de 3 min e mensagem; resposta "sim" gravada; faixa "Sincronização pendente" na tela de contatos (B-D12) |
| Pergunta do pareamento reaparecer ou aparecer para conexões antigas | Resposta gravada por conexão; primeira resposta vale; conexões existentes recebem `FALSE` no backfill (B2) |
| Arquivo com formato inesperado (exportador diferente, cabeçalho desconhecido) | Dicionário de cabeçalhos pt-br/en, mapeamento manual com amostra, fixtures por exportador, erros de linha na prévia (D-D10) |
| Acentos quebrados por codificação errada | Detecção UTF-8 → Windows-1252, aviso com exemplos antes de importar (D-D9) |
| Arquivo pesado por fotos embutidas | App remove `PHOTO`/`LOGO`/`SOUND` antes de enviar; teto de 3 MB e 5.000 registros (D-D7, D-D8) |
| Fórmula em CSV | Tratada como texto; exportação futura de contatos para CSV deve escapar `=`, `+`, `-` e `@` iniciais (D-D11) |
| Arquivo bruto com dados de terceiros ficar guardado | Nunca é gravado; prévia e confirmação sem estado (D-D3, D-D12) |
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
- **Teto de tamanho de mensagem do `transport::MuxClient`:** resolvido na revisão 2. O enquadramento usa prefixo `u32`, sem teto próprio (`framing.rs:25-44`). Na borda gRPC-Web vale o padrão de 4 MB do tonic, que define o teto de 3 MB do arquivo (D-D7). **Não conferido:** se o Caddy da borda impõe limite de corpo menor. Conferir na D1, na dev.
- **Saída de rede do container `runtime_api` para os domínios das fontes:** a rede é `bridge` e o serviço já fala com serviços externos, mas não houve teste de alcance para esses domínios. Conferir na C1, na dev.
- **Se `tenant:admin` passa automaticamente nas rotas com `operacional:admin`:** resolvido na revisão 2. Passa: `rbac.rs:30-36,208` ("`tenant:admin` implica todos os demais").
- **Quanto tempo a agenda leva para chegar depois do pareamento (revisão 2):** só por leitura de código (§2.3). A conclusão é que não há evento de "pronto" e que o caso normal deve levar segundos, mas isso é inferência. Medir exige parear uma conexão de teste e contar no store, o que esta etapa (só plano, sem mexer no servidor) não fez. Vira item da B0, só com tempos e contagens, e calibra o teto de 3 min de B-D12.
- **Se o aparelho reenvia as chaves do app state ao reconectar** (o que permitiria a "tentar de novo" provocar nova busca): inferência, não confirmada. O plano não depende disso: o botão só lê o store.
- **Variedade real dos arquivos exportados pelos celulares (revisão 2):**
  - versão do vCard por fabricante: Android costuma exportar 2.1 com `QUOTED-PRINTABLE`, iPhone 3.0;
  - cabeçalhos do CSV do Google (formato novo `First Name`/`Phone 1 - Value` e antigo `Name`/`Given Name`) e do Outlook;
  - codificação das exportações do Excel em pt-br.

  Tudo isso é conhecimento de referência, sem arquivo real conferido. Só se confirma com exemplos reais, que não podem ser commitados. A D1 gera fixtures fictícias em cada formato, e a tela tem o mapeamento manual como saída.
- **Se o crate `csv` 1.x entra sem conflito no lock:** ele não está no `Cargo.lock` (o `sha2` e o `encoding_rs` já estão). A alternativa sem dependência nova é um leitor RFC 4180 próprio no `domain_contatos`. Decidir na D1 pelo CI.
- **Semântica exata de `RegisterRateLimitAttempt`** (janela e chave livre?): ela existe para login. Se não aceitar janela configurável, a C1 usa `SetCache` com contador e TTL, que dá o mesmo efeito. Conferir na execução.
- **Se a mensagem que o atendente manda pelo celular a um número da lista também é descartada:** o `extrair_sender` de evento `from_me` não foi relido. Não afeta o bot, só o registro da conversa. Conferir na A1.
- **Algoritmo do DV alfanumérico:** pesos de 2 a 9 e "resto < 2 → 0" não estão na página do Serpro, mas foram **conferidos por cálculo** contra o CNPJ oficial `00000000E08G12` (DV `12`).

---

## 9. Relação com outros planos

- **`bot-por-contato-e-miniatura` (42):** sem contradição. `ia_ativa`, o padrão do tenant e o lote continuam como estão. A lista branca é estado separado, que o lote só passa a **pular** (A-D3). Decisão 13 (padrão do tenant para contato novo) continua valendo para contato que escreve e para `criar_manual`. A sincronização da agenda e o arquivo têm padrão próprio para contato **novo**, desligado (B-D6), que pode seguir o do tenant por escolha na tela. A IA de contato existente nunca é tocada pela sincronização, então ela não interfere no "Ativar/Desativar IA de todos". O lote de IA e o lote de importação usam travas consultivas diferentes. Se a importação criar contatos entre a prévia e a confirmação do lote de IA, a recontagem do `esperado` detecta, e nada é gravado (`aplicado = false`), como já acontece hoje com qualquer concorrência.
- **`regras-do-bot-e-permissoes`:** a barreira da instância e a ordem das barreiras não mudam.
- **`contact-sync` (2026-10-02, não executado):**
  - Este plano resolve a D1 de lá: criar contato da agenda, **sim**, pela pergunta no pareamento (uma vez por conexão, gravada em `whatsapp_instance.agenda_pareamento_*`, que substitui o `sincronizar_agenda` proposto lá) ou pelo botão "Sincronizar contatos", sempre com prévia e por administrador.
  - Também absorve a listagem no provedor (B1), o histórico de nome (`contato_nome_historico`, D1) e a coluna `origem` do contato.
  - **Correção registrada:** a regra de lá "contato de cliente: o WhatsApp nunca sobrescreve `nome_contato`" vale para a atualização **automática** (eventos e polling). A sincronização deste plano é uma ação **manual e confirmada** do administrador, que atualiza o nome por pedido do dono, com a opção B-D3a de proteger os vinculados a clientes e com histórico.
  - Continuam lá: divergências, polling e eventos `Contact`/`PushName`. A migração `0051` reservada lá já foi usada por outro plano; renumerar quando for executado.
- **`n11-operacao-cadastros`:** a foto do contato importado segue o fluxo de avatar existente.

---

## Revisão 2 — o que mudou e verificação de contradições

**Pedidos do dono incorporados:**
- pergunta "Deseja sincronizar os contatos do celular?" no pareamento;
- botão "Sincronizar contatos";
- atualização de nome sem apagar nada;
- importação de arquivo exportado do celular (`.vcf`/`.csv`).

Os pedidos literais estão no fim deste arquivo.

| O que era (revisão 1) | O que passa a ser (revisão 2) |
|---|---|
| B-D1: importação **só por botão** | Pergunta no pareamento, uma vez por conexão e com resposta gravada, **e** botão "Sincronizar contatos" fixo no topo da tela de contatos (B-D1, B-D11) |
| B-D3: "contato existente nunca é alterado, nem o nome" | Contato existente tem **só o nome** atualizado, com histórico e origem. O resto não muda: IA, ativo, vínculo, lista branca (tabela de B-D3). Opção para proteger os vinculados a clientes (B-D3a) |
| B-D4/B-D5 como decisões soltas | Absorvidas na tabela ordenada de B-D3 (linhas 7 e 3) |
| B-D8: desfazer apaga os importados | Desfazer apaga só os **criados** pelo lote e nunca reverte nome; lote só de renomeação não tem desfazer |
| Botão "Importar do celular" e RPC `ImportarContatosDaAgenda` | Botão "Sincronizar contatos" e RPC `SincronizarContatosDaAgenda`, mais `ContarAgendaDaConexao` (polling) e `ResponderPerguntaDaAgenda` |
| Prévia com "já existentes" | Prévia com "nomes a atualizar", "sem alteração" e "de clientes a atualizar"; o `esperado` compara `novos + nomes_a_atualizar` |
| Migração `0061` (origem e importação) na B2 | `0063` (origem, lote e histórico de nome) na **D1**, mais `0064` (resposta do pareamento) na B2; a `0061` fica liberada (§2.5) |
| Sem importação de arquivo | Frente D nova (D1, D2): vCard 2.1/3.0/4.0 e CSV, lidos no servidor, com as mesmas regras, e entregue logo depois da A1 |
| Motor de importação dentro da B2 | Motor comum na D1 (`importacao.rs` + `domain_contatos::classificar`), reaproveitado pela B2 |
| Não verificado: `tenant:admin` e teto do `transport` | Resolvidos (§8) |

**Contradições conferidas:**
- **Com "Ativar/Desativar IA de todos" (plano 42 e A-D3): nenhuma.**
  - A sincronização e o arquivo nunca mudam `ia_ativa` de contato existente.
  - O contato novo nasce desligado (ou no padrão do tenant, por escolha).
  - O lote de IA continua pulando a lista branca.
  - A concorrência entre os dois lotes é coberta pelo `esperado`. A frase do §9 sobre isso foi corrigida na revisão 2: ela dizia que as travas impediam a interferência, quando quem impede é o `esperado`.
- **Com a lista branca (A-D1 a A-D9): nenhuma.**
  - Número na lista branca não é criado nem renomeado (linha 3 da tabela, avaliada antes de "existente").
  - O desfazer não apaga contato que está na lista.
  - O vínculo da entrada órfã (A-D9) só ocorre em `criar_manual` e na RPC da lista, e a importação nunca cria contato para número da lista.
- **Com o `contact-sync`: havia contradição, agora corrigida.** A regra de lá ("o WhatsApp nunca sobrescreve nome de contato de cliente") colidia com o pedido do dono. A correção, registrada no §9, separa a atualização automática (regra de lá) da sincronização manual e confirmada (regra daqui), com a opção B-D3a.

---

## Pedido literal do dono

> "Eu preciso organizar melhor a questão dos contatos e dos clientes. Eu preciso de um plano completo para, primeiramente, na tela dos contatos, ter também a opção para adicioná-lo na lista branca, que é para não ter resposta, né, de forma alguma do bot. E eu preciso também de uma forma de sincronizar esses contatos com o celular. Por exemplo, eu clicar no botão e ele carregar todos os contatos que estão no celular do cliente para o sistema. E em relação aos clientes, ao cadastro de clientes, eu preciso também integrar uma API para a consulta desse cliente cadastro rápido. Por exemplo, eu pensei em digitar o CNPJ do cliente, mandar buscar e fazer automaticamente uma pesquisa desse cliente na internet, trazer os dados do cartão CNPJ dele, todas as informações, cadastrar e fazer também colocar nas observações algum conteúdo sobre esse cliente se encontrar. Por exemplo, o ramo que o cliente atua, algumas informações públicas dele, colocar nessas observações."


**Revisão 2 — pergunta no pareamento e sincronização:**

> "Fazer uma correção no plano em relação à sincronização com o celular. Eu acho que poderia fazer o seguinte, né? Na hora de escanear o QR Code, farei o escaneamento e poderia aparecer uma pergunta, né? Deseja sincronizar os contatos com o celular? A pessoa dá sim, aí ele cadastrava os contatos que estão no celular no sistema e faria todo esse processo. E manteria um botão no topo ou em algum local de sincronização. Aí quando a pessoa clicasse em sincronizar, sincronizaria com o celular, sempre mantendo os contatos, né, que já estão cadastrados, apenas atualizando, né? Por exemplo, se no celular tiver o número com nome diferente, aí faria essa atualização, ou se tivesse incluído mais algum item, mais alguma pessoa no celular e quisesse colocar no sistema, clicar em atualizar, ele já carregaria esse contato."

**Revisão 2 — importação de arquivo:**

> "Outra coisa, na sincronização, por exemplo, ele carrega os contatos, mas também tem que ter uma opção de importar, por exemplo, o contato, né? Acho que é com VSV. Tem um padrão que você exporta os contatos do celular, né? Gera um arquivo e você poderia também importar do sistema. Então seria bom ter essa opção também."

Interpretação registrada: "VSV" foi lido como CSV, e o vCard (`.vcf`), que é o formato que o Android e o iPhone exportam, também entra (D-D1).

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

### Review da revisão 2 (skill code-review) e correções aplicadas

| # | Achado | Correção |
|---|---|---|
| 10 | O teto de 5.000 "itens por lote" travaria para sempre uma agenda grande, que não pode ser dividida como um arquivo | B-D7: o teto conta **alterações** (novos + renomeados). Na agenda, aplica 5.000 por clique, em lotes atômicos e ordenados. No arquivo, recusa acima de 5.000 registros |
| 11 | A pendência do pareamento ("respondeu sim e nenhum lote aplicado") nunca sumiria se a agenda não tivesse nada a mudar | B-D7: confirmação com `esperado = 0` grava lote vazio |
| 12 | As opções da prévia ("IA dos novos", "não renomear clientes") podiam mudar depois da simulação, e o `esperado` deixaria de valer | B-D7: mudar uma opção refaz a simulação, e o `esperado` vale só para as opções com que foi calculado |
| 13 | Queries do motor sem `tenant_id` explícito (regra do projeto: `tenant_id` além do RLS) | `tenant_id = $tenant` explícito na carga por variantes e no DELETE do desfazer |
| 14 | Ambiguidade: o contato renomeado receberia `importacao_id`, e o desfazer poderia apagá-lo | Linha 5 da tabela: renomeado **não** recebe `importacao_id`; só o histórico aponta o lote |
| 15 | Não ficava claro se contato inativo é renomeado | Linhas 4 e 5: "ativo ou inativo"; o estado não muda |
| 16 | Frase do §9 atribuía às travas consultivas a proteção entre o lote de IA e a importação | Corrigida: quem protege é a recontagem do `esperado` (`aplicado = false`) |
| 17 | `sha2` e o limite de 4 MB do tonic estavam como suposição | Conferidos no `Cargo.lock` e em `tonic-*/src/codec/mod.rs` (`DEFAULT_MAX_RECV_MESSAGE_SIZE`) |
