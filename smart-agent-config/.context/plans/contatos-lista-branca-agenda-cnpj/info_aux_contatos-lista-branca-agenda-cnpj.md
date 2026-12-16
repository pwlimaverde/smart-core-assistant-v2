# Documentação auxiliar — Contatos e clientes: lista branca, agenda do celular e CNPJ

> Gerado em: 2026-12-16
> Plano canônico: `.context/plans/contatos-lista-branca-agenda-cnpj.md`
> Plano completo: `.context/plans/contatos-lista-branca-agenda-cnpj/plano_completo_contatos-lista-branca-agenda-cnpj.md`

## Triagem da central local (etapa 2a)

| Lib | Stack | Doc local | Estado | Ação |
|---|---|---|---|---|
| reqwest 0.12 (lock) | rust | `doc_dev/libs/rust/reqwest.md` (2026-09-06) | USAR LOCAL | Cliente HTTP do `infrastructure_cnpj`; manter 0.12, igual ao `infrastructure_evolution` |
| redis 0.25 | rust | `doc_dev/libs/rust/redis.md` (2026-10-01) | USAR LOCAL | Cache e limite são feitos via RPC do `data_redis` (`GetCache`/`SetCache`/`RegisterRateLimitAttempt`), sem uso direto |
| secrecy | rust | `doc_dev/libs/rust/secrecy.md` | USAR LOCAL | Token da instância na B1 |
| sqlx, tracing, tonic | rust | central | USAR LOCAL | Sem API nova |

## Serviços externos (Grupo B)

### evolution-go 0.7.3 (imagem `evolution-go-wa:0.7.3-wa2`), fonte lida em `/tmp/evo_src` (commit `80d7c72`, "sync: 0.7.3")

- `GET /user/contacts` (`pkg/routes/routes.go:136`), autenticado com o `apikey` da instância, sem paginação (`docs/swagger.yaml:9619-9637`).
- A resposta é `{"message":"success","data":[{Jid, Found, FirstName, FullName, PushName, BusinessName}]}` (`pkg/user/service/user_service.go:41-48,366-391`), lida de `client.Store.Contacts.GetAllContacts`.
- `POST /chat/history-sync` (`routes.go:171`) monta `BuildHistorySyncRequest` para **um chat**. Não traz agenda.
- Eventos `Contact`, `PushName` e `HistorySync` repassados ao webhook (`pkg/whatsmeow/service/whatsmeow.go:1868-1872,2058-2063`). O Smart Core não assina `CONTACT` (`infrastructure_evolution/src/provider.rs:898-917`).

### whatsmeow `54038813c47f` (`go.mod:24` da evolution-go), lido via `gh api`

- `appstate.go:301-306`: a mutação `contact` vira `events.Contact` e grava `PutContactName(first, full)`.
- `appstate.go:190-199`: no full sync com `EmitAppStateEventsOnFullSync = false` (padrão; a evolution-go não liga a opção), os contatos são gravados em massa (`PutAllContactNames`) **sem evento**.
- `types/events/appstate.go:17-24`: "Contact is emitted when an entry in the user's contact list is modified from another device."
- `proto/waSyncAction/WAWebProtobufSyncAction.proto:1178-1186`: `ContactAction { fullName, firstName, lidJID, saveOnPrimaryAddressbook, pnJID, username, birthday }`.
- `store/sqlstore/store.go:585-605`: tabela `whatsmeow_contacts` com `redacted_phone` (contato por LID sem número).

### whatsmeow — quando a agenda chega depois do pareamento (revisão 2; repositório clonado no commit `54038813c47f`)

- **Nenhuma busca de app state no `PairSuccess` nem no `Connected`.** Há só dois gatilhos:
  - `AppStateSyncKeyShare` vindo do aparelho (`message.go:923-924` → `handleAppStateSyncKeyShare`, `:827-861`), que chama `FetchAppState` para todas as coleções;
  - a notificação `server_sync` (`notification.go:72-90`).
- **Ordem das coleções:** `critical_block`, `critical_unblock_low`, `regular_high`, `regular`, `regular_low` (`appstate/keys.go:37`). A agenda está em `critical_unblock_low` (`:26`).
- **Primeira busca:** com versão local 0, é um snapshot completo (`appstate.go:62-63`), gravado em massa por `PutAllContactNames`, sem `events.Contact` (`appstate.go:73-75,190-199`).
- **Fim de coleção:** `events.AppStateSyncComplete{Name}` (`appstate.go:31-40,101-103`). Na evolution-go, só marca presença quando `Name=critical_block`, sem webhook (`pkg/whatsmeow/service/whatsmeow.go:908-916`). `events.AppState` só gera log (`:1873-1874`).
- **Chave ausente:** `ErrKeyNotFound` (`appstate/errors.go:18`). O whatsmeow pede a chave ao aparelho (`appstate.go:172-174,522-545`), e o mesmo pedido só se repete depois de 24 h (`:505-518`). Quando a chave chega, a busca é refeita (`message.go:838-841,855-856`). Falha real no envio do pedido: https://github.com/tulir/whatsmeow/issues/821
- **Rotas da evolution-go:** nenhuma força `FetchAppState`. `routes.go` só tem `/user/contacts` (`:136`) e `/chat/history-sync` (`:171`, histórico de mensagens).
- **Tempo:** não há número documentado. Por inferência, segundos a dezenas de segundos no caso normal, e minutos (ou nunca, até o próximo envio de chaves) com o aparelho offline. A B0 mede.

### Consulta de CNPJ (pesquisa de 16/12/2026; só GET; teste com o CNPJ alfanumérico oficial `00000000E08G12`)

| Fonte | Origem | Limite | Termos | Alfanumérico |
|---|---|---|---|---|
| BrasilAPI `/api/cnpj/v1/{cnpj}` | Minha Receita (dados abertos RFB); timeout 5 s → 503 | não publicado | código MIT; princípio "custos devem ser zero" | aceita |
| Minha Receita (API pública) | dados abertos RFB | "nenhuma consulta recusada por limite"; sem SLA | MIT; mudou para o Codeberg (GitHub arquivado em 04/01/2026) | aceita |
| CNPJá pública `open.cnpja.com` | cache ≤ 45 d + RFB em tempo real | 5 req/s e 5 simultâneas por IP | cortesia revogável, sem SLA | aceita, em maiúsculas |
| OpenCNPJ | dados abertos RFB e outros | não publicado | sem termos no README | aceita |
| ReceitaWS | — | `x-ratelimit-limit: 3` | termos não obtidos | aceita |
| Serpro Consulta CNPJ (paga) | base oficial | contrato | Loja Serpro, preço por faixa | não testado |

Fontes:
- https://raw.githubusercontent.com/BrasilAPI/BrasilAPI/main/pages/docs/doc/cnpj.json
- https://github.com/BrasilAPI/BrasilAPI
- https://docs.minhareceita.org/ ; https://docs.minhareceita.org/servidor/instalacao/ (~180 GB para auto-hospedar)
- https://cnpja.com/docs/api/public-access.md ; https://cnpja.com/legal/terms
- https://raw.githubusercontent.com/Hitmasu/OpenCNPJ/main/README.md
- https://www.gov.br/pt-br/servicos/obter-solucao-de-consulta-de-dados-do-cadastro-nacional-de-pessoas-juridicas-cnpj

Campos da BrasilAPI usados pelo plano: `razao_social`, `nome_fantasia`, `descricao_situacao_cadastral`, `data_situacao_cadastral`, `cnae_fiscal`, `cnae_fiscal_descricao`, `cnaes_secundarios[]`, `porte`, `natureza_juridica`, `data_inicio_atividade`, `capital_social`, `cep`, `logradouro`, `numero`, `complemento`, `bairro`, `municipio`, `uf`, `ddd_telefone_1`, `email`. O `qsa[]` é **descartado** no adaptador. Nomes exatos a conferir com a fixture na C1.

### CNPJ alfanumérico

- IN RFB 2.229/2024, vigente desde julho de 2026. Primeiro CNPJ emitido em 31/07/2026: `00.000.000/E08G-12`. Os numéricos continuam válidos.
  - https://serpro.gov.br/menu/noticias/noticias-2024/cnpj-alfanumerico
  - https://www.gov.br/fazenda/pt-br/assuntos/noticias/2026/julho/receita-federal-gera-o-primeiro-cnpj-em-formato-alfanumerico/
- DV: valor = ASCII − 48 (A = 17), pesos de 2 a 9 ciclando da direita para a esquerda, módulo 11, "resto < 2 → 0". Conferido por cálculo neste planejamento: `00000000E08G` → DV `12`.

### Busca na internet

- Google Custom Search JSON API: fechada para novos clientes, desliga em 01/01/2027; 100/dia grátis e US$ 5 por mil. https://developers.google.com/custom-search/v1/overview
- Bing Search API: aposentada em 11/08/2025. https://learn.microsoft.com/en-us/lifecycle/announcements/bing-search-api-retirement
- Brave Search API: US$ 5 por mil, US$ 5 de crédito por mês, exige cartão. https://api-dashboard.search.brave.com/documentation/pricing
- Raspagem do Google viola os termos. https://policies.google.com/terms/archive/20240522

### LGPD

- Art. 7º §3º (dado de acesso público: finalidade, boa-fé e interesse público), §4º, §6º e §7º. https://www.planalto.gov.br/ccivil_03/_ato2015-2018/2018/lei/l13709.htm
- Guia de Legítimo Interesse da ANPD (2024): teste de balanceamento e legítima expectativa do titular.

### Arquivos de contatos (revisão 2) — referência de formato, a confirmar com fixtures na D1

- **vCard 4.0:** RFC 6350 (https://www.rfc-editor.org/rfc/rfc6350).
  - `FN` obrigatório, `N` estruturado (`Sobrenome;Nome;Meio;Prefixo;Sufixo`).
  - `TEL;TYPE=cell;VALUE=uri:tel:+55…`.
  - Linhas dobradas com CRLF + espaço ou tab (§3.2).
  - UTF-8 obrigatório.
- **vCard 3.0:** RFC 2426 (https://www.rfc-editor.org/rfc/rfc2426), com `TEL;TYPE=CELL:…` e grupos `item1.TEL`.
- **vCard 2.1:** especificação do Internet Mail Consortium (versit).
  - `TEL;CELL:…`, com o tipo sem `TYPE=`.
  - `ENCODING=QUOTED-PRINTABLE` e `CHARSET=` por propriedade.
  - É o formato que o app de contatos do Android costuma exportar. O iPhone exporta 3.0.
  - Conhecimento de referência, não conferido com arquivo real.
- **CSV:** RFC 4180 (https://www.rfc-editor.org/rfc/rfc4180).
  - Aspas duplas, aspas escapadas por duplicação, quebra de linha dentro de aspas.
  - O Excel em pt-br salva com `;` e em Windows-1252.
  - O Google Contatos exporta em UTF-8, com cabeçalhos como `First Name`, `Last Name`, `Phone 1 - Label`, `Phone 1 - Value`, e vários números na célula separados por ` ::: `. O formato antigo usava `Name`, `Given Name`, `Family Name`, `Phone 1 - Type`.
  - O Outlook usa `First Name`, `Last Name`, `Mobile Phone`, `Business Phone`.
  - Conhecimento de referência, não conferido com arquivo real.
- **Bibliotecas:**
  - `encoding_rs` 0.8.35 já está no `Cargo.lock`.
  - O crate `csv` 1.x (BurntSushi) não está; conferir a API pelo Context7 na D1 ou usar leitor RFC 4180 próprio.
  - `file_picker ^11.0.2` já é usado em `operacional_module` e `treinamento_module`; usar `withData: true` para ter os bytes no web.
- **Tamanho:** a borda gRPC-Web não define `max_decoding_message_size` (`runtime_api/src/grpc_web.rs:12118-12127`), então vale o padrão do tonic, 4 MB por mensagem decodificada (`DEFAULT_MAX_RECV_MESSAGE_SIZE`, `tonic-0.12.3/src/codec/mod.rs:100`, conferido no registro local do cargo). Daí o teto de 3 MB.

## B0 — medição do store da conexão da dev (2026-12-16)

Só contagens, lidas direto de `whatsmeow_contacts` (a tabela que o
`GetAllContacts` da evolution-go lê) para o aparelho da conexão 181 da dev.
Nenhum nome ou número saiu da consulta.

| Medida | Itens |
|---|---|
| Total no store | 2.974 |
| `@s.whatsapp.net` | 2.871 |
| `@lid` | 103 |
| Grupos, broadcast, newsletter | 0 |
| Com nome da agenda (`FullName`/`FirstName`) | 2.482 |
| … com telefone (`@s.whatsapp.net`) | 2.482 |
| … por LID, sem telefone | 0 |
| Só nome de perfil | 467 |

- **Gate:** LID sem telefone entre os itens com nome da agenda = 0% (limite
  ~30%). A B1b (patch `contacts-pn.patch` na imagem `evolution-go-wa`) **não é
  necessária**.
- **Escala:** 2.482 itens a sincronizar cabem num clique (teto de 5.000
  alterações por lote).
- **Pendente (ação do dono):** o tempo até a agenda chegar depois de um
  pareamento novo. Exige parear uma conexão de teste lendo o QR no celular do
  dono; não foi contornado. Passo: na dev, Conexões → Nova conexão → ler o QR →
  responder "Sim" na pergunta e anotar quanto tempo o diálogo fica em
  "Aguardando a agenda do WhatsApp" (o polling de 5 s com teto de 3 min de
  B-D12 continua valendo até essa medida).
