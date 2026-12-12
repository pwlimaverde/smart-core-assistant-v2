# Plano completo — IA por contato na lista de contatos, com ativar/desativar todos e miniatura de imagem

Slug: `bot-por-contato-e-miniatura` · revisão 2 em 2026-12-11 · origem: conversa
(plano F0–F5 entregue ao dono pelo agente de planejamento) + requisito novo do
dono: *"Tem que ter a opção de desativar todos ou ativar todos também."*
Docs externas e da central de libs: `info_aux_bot-por-contato-e-miniatura.md`
(mesma pasta). Plano canônico: `.context/plans/bot-por-contato-e-miniatura.md`.

> A revisão 1 (F0–F5) só existia na entrega da conversa: não havia arquivo em
> `.context/plans/` nem em `doc_dev/`. As fases F0–F5 abaixo foram reescritas a
> partir daquele resumo e conferidas contra o código atual da `dev` (`51e78875`).
> Onde a revisão 1 não fixou nome de campo ou rota, este documento fixa (ver
> "Decisões").

## Objetivo

Na tela **Contatos** do app, cada contato mostra a foto (ou as iniciais) e um
interruptor **IA ligada/desligada**. Contato com a IA desligada não recebe
resposta automática em nenhuma conversa; o operador atende normalmente. Além do
interruptor individual, a tela oferece **Ativar IA de todos** e **Desativar IA de
todos**, sempre com confirmação que mostra a contagem exata. As mensagens de
imagem passam a exibir miniatura.

## Critério de aceite (do plano inteiro)

1. Desligar a IA de um contato na lista faz o worker não responder a próxima
   mensagem dele (log `bot.silenciado` com `motivo=contato`), em qualquer
   conversa e em qualquer conexão do tenant; religar volta a responder.
2. **Desativar todos / Ativar todos** altera, numa única transação, todos os
   contatos não excluídos e ativos que casam com a busca atual (busca vazia =
   todos do tenant), depois de uma confirmação que mostra quantos serão
   alterados, quantos já estavam no estado pedido e quantos inativos ficam de
   fora. Um único registro de auditoria por lote, sem telefone.
3. A lista mostra a foto quando existe (F1/F4) e mensagens de imagem mostram a
   miniatura `JPEGThumbnail` (F5) antes do download.
4. CI verde na branch e na `dev`, deploy da dev verde, review sem achados
   abertos, verificação ponta a ponta na dev. Sem deploy de produção.

## Fases PREVC

| Fase | Conteúdo | Critério de aceite |
|---|---|---|
| P | Este plano, `info_aux`, canônico no dotcontext | Plano canônico + artefatos em `.context/plans/`; cópia em `doc_dev/planejamento/42-…` |
| R | Revisão das decisões (escopo do lote, confirmação, auditoria, teto, permissão, atomicidade) contra o código | Decisões registradas com motivo; nenhuma pergunta aberta ao dono |
| E | Entregas F0 → F1 → F2 → F3 → **F6** → F4 → F5, uma branch cada, pelo pipeline `entrega-continua` | CI verde na branch e na `dev`, deploy da dev verde, review sem achados abertos |
| V | Ponta a ponta na dev: interruptor individual, lote com contagem, auditoria, miniatura | Evidências registradas no canônico |
| C | Relatório ao dono, arquivamento em `archive/` | Relatório entregue |

Ordem e dependências:

```
F0 telefone canônico ──► F2 IA por contato (servidor) ──► F3 interruptor (app) ──► F6 ativar/desativar todos
F1 foto garantida ─────► F4 miniatura na lista
F5 JPEGThumbnail (independente; pode andar em paralelo a F2–F6)
```

---

## F0 — Telefone canônico (igual à revisão 1)

**Por quê**: a IA por contato é gravada na linha de `oraculo_contato`; se o
mesmo número existir em dois formatos (cadastro manual × JID do webhook), o
interruptor desliga uma linha e a mensagem chega pela outra.

**Arquivos**
- `server/apps/data_postgres/src/main.rs` — `normalizar_telefone` (hoje local ao
  handler de cadastro) passa a ser a única função de normalização.
- `server/crates/contracts` (módulo utilitário sem dependência de infra) — a
  função é movida para cá e usada pelo `data_postgres` e pelo `webhook_ingress`.
- Testes unitários dos formatos (nacional 10/11 dígitos, com DDI, JID
  `@s.whatsapp.net`, LID ignorado).

**Aceite**: um contato cadastrado como "(11) 99999-8888" e a mensagem do JID
`5511999998888@s.whatsapp.net` caem na mesma linha (teste de integração).

**Observabilidade & Auditoria**: a) sem novo span; b) sem evento de auditoria;
c) telefone nunca em log (só `mascarar_telefone`).

## F1 — Foto garantida na lista (igual à revisão 1)

Depende do plano `avatares-contatos-e-beta-windows` (concluído: 15 contatos com
foto na dev). Garante que `ListMyContatos` sempre devolva `foto_url` quando
`foto_perfil` existe e que contato sem verificação dispare
`contato.foto.sincronizar` ao listar (teto de 20 por listagem, já existente no
quadro). **Aceite**: contato de teste com foto aparece com `foto_url` na lista.
**O&A**: a) `runtime.fotos_da_lista` com `agendadas`; b) sem auditoria; c) URL
assinada não é logada.

## F2 — IA por contato no servidor (igual à revisão 1, nomes fixados)

**Arquivos**
- `server/crates/infrastructure_postgres/migrations/0055_ia_por_contato.sql`
  (número confirmado na execução: hoje o último é `0054`) —
  em duas etapas, na mesma migração: (1) `ALTER TABLE oraculo_contato ADD COLUMN IF NOT EXISTS ia_ativa BOOLEAN NOT NULL DEFAULT TRUE`
  (o backfill: todo contato **existente** fica com `TRUE`, o estado de hoje, e **nenhum muda**);
  (2) `ALTER TABLE oraculo_contato ALTER COLUMN ia_ativa SET DEFAULT FALSE`
  (fábrica: a linha nova que nenhum caminho de código decidir nasce desligada).
  Padrão por tenant: `ALTER TABLE tenants_tenantconfig ADD COLUMN IF NOT EXISTS ia_contato_novo BOOLEAN NOT NULL DEFAULT FALSE`
  (decisão 13) e, na mesma migração, `UPDATE tenants_tenantconfig SET ia_contato_novo = TRUE`
  **só para os tenants que já existem** (preserva o comportamento deles; tenant criado depois nasce `FALSE`).
  Escrita: `salvar` (primeira mensagem, `clientes/contatos.rs` ~linha 185) e `criar_manual`
  (~linha 220) passam a gravar `ia_ativa = COALESCE((SELECT ia_contato_novo FROM tenants_tenantconfig WHERE tenant_id = $1), FALSE)`;
  o `ON CONFLICT ... DO UPDATE` **não** toca `ia_ativa` (contato existente nunca muda de estado).
  Leitura/escrita do padrão: campo `ia_contato_novo` no `TenantConfig` (query e update do tenant, `admin.proto`) com o escopo
  de configuração do tenant já usado para `persona_bot`; sem escopo novo.
- `server/crates/infrastructure_postgres/src/clientes/contatos.rs` —
  `definir_ia(&mut tx, ctx, id, habilitado) -> bool`; `ia_ativa` no `SELECT` da
  listagem (`listar_por_tenant`, linha ~421).
- `server/apps/data_postgres/src/main.rs` — rota `DefinirIaDoContato` no molde de
  `handler_definir_resposta_bot_instancia` (validação, `audit.publish`,
  "inexistente ou de outro tenant responde igual"); a resolução de contexto do
  bot passa a devolver `contato_ia_ativa`.
- `server/apps/worker/src/main.rs` — `ContextoBot.contato_ia_ativa`; nova
  barreira em `acionar_bot`, entre a instância e a conversa:
  `1. instância → 2. contato → 3. conversa → 4. humano ativo → 5. sem texto`.
  `bot.silenciado` ganha `motivo=contato`.
- `server/apps/runtime_api/src/grpc_web.rs` + `rbac.rs` — RPC
  `DefinirIaDoContato` com escopo `clientes:write`.
- `server/crates/contracts/schemas/queries/admin.proto` —
  `MyContato.ia_ativa = 13`; `DefinirIaDoContatoRequest { int32 id = 1; bool habilitado = 2; }`;
  `rpc DefinirIaDoContato(...) returns (SimpleOkResponse)`.

**Regra de produto**: ligar a IA do contato **não** religa conversas em que um
humano assumiu (`bot_pode_atender = false` continua valendo): religar conversa é
ação deliberada na ficha (plano `regras-do-bot-e-permissoes`, D3).

**Aceite**: teste do worker para cada barreira; teste de integração do
`definir_ia` com RLS (tenant B não altera contato do tenant A).
Testes do padrão de contato novo (decisão 13), todos de integração com banco real no CI:
- tenant com `ia_contato_novo = FALSE`: `salvar` de telefone novo grava `ia_ativa = FALSE`; com `TRUE`, grava `TRUE`; tenant sem linha em `tenants_tenantconfig`, `FALSE`;
- `salvar` de telefone já existente (`ON CONFLICT`) **não altera** `ia_ativa`, nos dois sentidos;
- migração: contatos existentes mantêm exatamente o valor anterior (`TRUE`), tenants existentes ficam com `ia_contato_novo = TRUE`, tenant criado depois nasce `FALSE`;
- `criar_manual` segue o mesmo padrão do tenant; RLS: o padrão do tenant A não vale para o B;
- worker: primeira mensagem de contato novo com padrão `FALSE` silencia (`bot.silenciado{motivo=contato}`) e o contato aparece na lista com IA desligada.

**O&A**: a) span `DefinirIaDoContato` (`service`, `tenant_id`, `rpc`);
`bot.silenciado{motivo=contato}`; b) auditoria `contato.ia_alterada`
(`contato_id`, `habilitado`, `user_id`, `ip_address`, `user_agent`), assíncrona
pelo `transport::bus`; c) sem telefone em log/auditoria.

## F3 — Interruptor no app Flutter (igual à revisão 1)

**Arquivos**
- `clients/packages/api_client/lib/src/generated/queries/admin.pb{,json,grpc}.dart` — campo 13 e a RPC.
- `clients/modulos/tenant_module/lib/src/features/contatos/domain/model/contato.dart` — `iaAtiva`.
- `.../data/datasources/contatos_datasources.dart`, `.../domain/usecases/contatos_usecases.dart`,
  `.../presentation/controllers/contatos_controllers.dart` — `definirIa(id, habilitado)` com
  atualização otimista e reversão no erro.
- `.../presentation/pages/contatos_page.dart` — `Switch` por linha, só com
  `sessaoPodeAlterar('/tenant/contatos')`; sem permissão, ícone somente-leitura.

**Aceite**: widget test (liga/desliga, reversão no erro, sem permissão sem
switch). **O&A**: a) erro mostrado ao usuário sem detalhe técnico; b) a
auditoria é do servidor; c) nada de telefone em log do app.

## F4 — Miniatura (foto) na lista (igual à revisão 1)

`contatos_page.dart` usa `AvatarDoContato` (já exportado pelo
`operacional_module`, entrega E3 do plano de avatares) com `fotoUrl`; iniciais
quando vazia ou quando a imagem falha. **Aceite**: widget test com e sem foto.
**O&A**: sem auditoria; URL não logada.

## F5 — Miniatura leve `JPEGThumbnail` (igual à revisão 1)

A evolution-go entrega a miniatura da imagem no webhook (`imageMessage.jpegThumbnail`
no JSON de exemplo de `n9-conversa-completa/ref_evolution_go.md`; o nome Go do
campo é `JPEGThumbnail`), em base64, com poucos KB. O `webhook_ingress`/worker guarda a miniatura junto da mensagem de
mídia (campo novo na tabela de mensagem, migração própria, limite de 16 KB —
acima disso descarta) e o chat mostra a miniatura enquanto a imagem completa não
baixa. **Aceite**: mensagem de imagem de teste na dev aparece com miniatura.
**O&A**: a) `debug` quando a miniatura é descartada por tamanho; b) sem
auditoria; c) conteúdo de mídia e URL do CDN nunca em log nem em `conteudo` (mesmo
princípio da limpeza da migração `0051`).

---

## F6 — Ativar todos / Desativar todos (NOVA)

Depende de F2 (coluna, barreira e auditoria individual) e F3 (switch e
controller). Branch: `feature/ia-em-massa-contatos`. Servidor e tela no mesmo
ciclo (decisão D8 do projeto).

### Regras de negócio

| Tema | Regra |
|---|---|
| **Escopo** | Os contatos que casam com a **busca atual da tela** (mesmo critério do `ListMyContatos`: nome, telefone, nome do perfil). Busca vazia = **todos os contatos do tenant**. O servidor resolve o conjunto; o app não manda lista de ids. |
| **Excluídos** | `excluido_em IS NOT NULL` nunca entram (já estão fora da lista). |
| **Inativos** | `ativo = false` **não entram** no lote e são contados à parte (`ignorados_inativos`), para a confirmação dizer "2 inativos ficam de fora". O interruptor individual continua podendo mexer neles. |
| **Já no estado pedido** | Não são tocados (o `UPDATE` filtra `ia_ativa <> alvo`) e são contados em `ja_no_estado`. Desativar todos quando 5 já estão desligados: os 5 continuam desligados, sem nova escrita, sem entrar na lista de alterados da auditoria. |
| **Contatos novos depois do lote** | Nascem conforme o **padrão do tenant** (`ia_contato_novo`, fábrica `FALSE` = desligada; decisão 13). O lote não muda esse padrão e o padrão não muda contatos existentes. "Desativar todos" não é um modo do tenant; para calar a IA de um número inteiro existe o interruptor da **conexão** (`DefinirRespostaBotInstancia`). O diálogo diz isso. |
| **Conversas assumidas** | "Ativar todos" não religa `bot_pode_atender` de conversa assumida por humano (mesma regra de F2). |
| **Confirmação** | Sempre em dois passos: simulação (conta) → confirmação explícita com a contagem exata no botão ("Desligar a IA de 37 contatos"). Vale para desativar **e** ativar (ligar a IA para muitos contatos também muda o que o cliente recebe). Nunca lote silencioso. Com `a_alterar = 0`, a tela informa "nada a mudar" e não pede confirmação. |
| **Teto do lote** | 5.000 contatos **a alterar** (`a_alterar`) por operação. Acima disso o servidor recusa (`CONFLICT` → `FAILED_PRECONDITION`) com a mensagem "refine a busca"; nada é alterado. |
| **Permissão** | O mesmo escopo do interruptor individual: `clientes:write`. Sem ele a tela não mostra o menu; o servidor recusa de qualquer forma (`rbac::MAPA`). |
| **Atomicidade** | Uma transação (`run_in_tenant_transaction`): trava consultiva por tenant, recontagem, `UPDATE` único. Ou altera todos, ou nenhum. Não existe falha parcial. |
| **Corrida** | A confirmação leva `esperado = a_alterar` da simulação. Se, dentro da transação, a recontagem der outro número, nada é alterado e a resposta volta com `aplicado = false` e as contagens novas; a tela mostra o novo número e pede confirmação de novo. |
| **Concorrência** | `pg_advisory_xact_lock` por tenant (chave `hashtext('ia_lote:' || tenant_id)`): dois lotes do mesmo tenant não se intercalam. |

### Contrato (`server/crates/contracts/schemas/queries/admin.proto`)

```proto
// F6 — liga/desliga a IA de todos os contatos que casam com a busca da tela.
// O servidor resolve o conjunto: o app nunca manda lista de ids (a lista da
// tela tem teto de 200 e ficaria velha entre a simulação e a confirmação).
message DefinirIaDosContatosEmLoteRequest {
  bool habilitado = 1;
  // Mesmo critério do ListMyContatosRequest.busca. Vazio = todos do tenant.
  string busca = 2;
  // true = só conta, não altera nada (primeiro passo da confirmação).
  bool simulacao = 3;
  // Obrigatório quando simulacao = false: o `a_alterar` que a pessoa viu e
  // confirmou. Se a recontagem divergir, nada é alterado.
  int32 esperado = 4;
}

message DefinirIaDosContatosEmLoteResponse {
  bool simulacao = 1;
  // true só quando a confirmação alterou o banco. false na simulação e quando
  // a contagem mudou entre a simulação e a confirmação.
  bool aplicado = 2;
  // Contatos ativos e não excluídos que casam com a busca.
  int32 total_no_filtro = 3;
  // Quantos mudam (simulação) ou mudaram (confirmação aplicada).
  int32 a_alterar = 4;
  // Já estavam no estado pedido: não são tocados.
  int32 ja_no_estado = 5;
  // Inativos que casam com a busca: ficam fora do lote.
  int32 ignorados_inativos = 6;
}

rpc DefinirIaDosContatosEmLote(DefinirIaDosContatosEmLoteRequest)
    returns (DefinirIaDosContatosEmLoteResponse);
```

Campos novos só acrescentam: nenhum número de campo existente muda (contrato
compatível com o app atual).

### Servidor — arquivos e passos

1. `server/crates/infrastructure_postgres/src/clientes/contatos.rs`
   - `contar_para_ia_em_lote(&mut tx, ctx, busca, alvo) -> ContagemIaLote`
     (`total_no_filtro`, `a_alterar`, `ja_no_estado`, `ignorados_inativos`) com
     o mesmo `WHERE` de `listar_por_tenant` (`tenant_id = $1 AND excluido_em IS NULL`
     + `ILIKE` da busca), sem `LIMIT`.
   - `definir_ia_em_lote(&mut tx, ctx, busca, alvo) -> Vec<i32>`:
     `UPDATE oraculo_contato SET ia_ativa = $alvo WHERE <filtro> AND ativo AND ia_ativa <> $alvo RETURNING id`.
   - Extrair o `WHERE` da busca para uma função única usada pela listagem e pelo
     lote (o escopo do lote tem de ser exatamente o que a tela mostra).
2. `server/apps/data_postgres/src/ports/cliente.rs` e `adapters/cliente.rs` —
   `definir_ia_em_lote(ctx, busca, alvo, simulacao, esperado)` dentro de
   `run_in_tenant_transaction`: trava consultiva → contagem → teto (`a_alterar`
   acima de 5.000 → `Conflict`) → se simulação, devolve a contagem → se `a_alterar != esperado`,
   devolve `aplicado = false` com a contagem nova → senão `UPDATE` e devolve os
   ids alterados.
3. `server/apps/data_postgres/src/main.rs` — rota `DefinirIaDosContatosEmLote`
   no molde de `handler_definir_resposta_bot_instancia`: `habilitado` sem
   default (ausente = `Validation`), `esperado` obrigatório e `>= 0` fora da
   simulação, `busca` com `trim` e limite de 100 caracteres. Auditoria só quando
   `aplicado = true` e `a_alterar > 0`.
4. `server/apps/runtime_api/src/grpc_web.rs` — `definir_ia_dos_contatos_em_lote`
   via `encaminhar_tenant` (o `tenant_id` vem das claims, nunca do corpo).
5. `server/apps/runtime_api/src/rbac.rs` — `("DefinirIaDosContatosEmLote", &["clientes:write"])`
   + teste no molde de `escopos_da_rota("DefinirRespostaBotInstancia")`.
6. Worker: nada novo. A barreira de F2 lê `ia_ativa` a cada mensagem (pela
   resolução de contexto), então o lote vale para a próxima mensagem. Se F2
   introduzir cache dessa leitura, o lote publica a invalidação no mesmo
   caminho do individual.

### Tela — arquivos e passos

- `clients/packages/api_client/lib/src/generated/queries/admin.pb{,json,grpc}.dart` — mensagens e RPC (mesmo padrão dos campos vizinhos).
- `clients/modulos/tenant_module/lib/src/features/contatos/domain/parameters/contatos_parameters.dart` — `IaEmLoteParametros(habilitado, busca, simulacao, esperado)`.
- `.../domain/model/` — `ResultadoIaEmLote`.
- `.../data/datasources/contatos_datasources.dart`, `.../data/repositories/contatos_repositories.dart`,
  `.../domain/usecases/contatos_usecases.dart` — `definirIaEmLote`.
- `.../presentation/controllers/contatos_controllers.dart` — `simularIaEmLote` e
  `aplicarIaEmLote`; depois de aplicar, recarrega a lista com a mesma busca.
- `.../presentation/widgets/dialogo_ia_em_lote.dart` (novo) — diálogo de
  confirmação.
- `.../presentation/pages/contatos_page.dart` — `PopupMenuButton` nas `actions`
  do `AppScaffold` (ao lado de "Recarregar"), com "Ativar IA de todos" e
  "Desativar IA de todos", só com `sessaoPodeAlterar('/tenant/contatos')`. Com
  busca preenchida o rótulo vira "…de todos desta busca".

Fluxo do diálogo:
1. Abre carregando e chama a simulação com a busca atual.
2. Mostra: "Desligar a IA de **37** contatos? **5** já estão com a IA desligada.
   **2** inativos ficam de fora." + aviso "Contatos novos chegam com a IA
   ligada. Para calar a IA de um número inteiro, use a tela Conexões."
3. Botão de confirmação com a contagem no texto, estilo destrutivo para
   desativar; desabilitado até a simulação voltar.
4. `aplicado = false` → atualiza o texto com o número novo e mantém o diálogo
   aberto.
5. Sucesso → fecha, `SnackBar` "IA desligada para 37 contatos" e recarrega a
   lista. Erro de teto → mensagem "São mais de 5.000 contatos: refine a busca".
6. `a_alterar = 0` → "Nada a mudar: todos já estão com a IA desligada", só botão
   "Fechar".

Atualização em outras telas abertas: a lista de contatos não tem evento de
tempo real hoje (não verificado em profundidade); quem estiver com a tela
aberta vê o novo estado ao recarregar ou ao voltar à tela. Não se cria evento de
tempo real neste plano.

### Testes de F6

- Integração (`data_postgres`, banco real no CI):
  - simulação devolve as quatro contagens certas com contatos ativos, inativos,
    excluídos e já no estado; não altera nada;
  - confirmação altera só ativos que divergem, numa transação; inativos e
    excluídos intactos; `ja_no_estado` intactos;
  - `esperado` divergente → `aplicado = false`, zero linhas alteradas;
  - teto: `a_alterar` = 5.001 → `Conflict`, zero linhas alteradas (teto
    injetável no teste para não criar 5 mil linhas);
  - RLS: lote do tenant A não toca o tenant B;
  - busca: o lote alcança exatamente os contatos que `listar_por_tenant` (sem
    limite) devolve para a mesma busca.
- Unitários do handler: `habilitado` ausente, `esperado` ausente fora da
  simulação, busca longa demais; auditoria publicada uma vez quando aplica e
  nenhuma na simulação ou com `a_alterar = 0` (mock do `AuditPort`).
- `rbac`: rota exige `clientes:write`; `atendimentos:write` sozinho é negado.
- Contato criado depois do lote nasce conforme `ia_contato_novo` do tenant; o lote não altera `ia_contato_novo`; `ia_contato_novo` não altera contatos existentes.
- Worker: depois do lote, a barreira de contato de F2 silencia (teste reusa o
  de F2 com o contato alterado em lote).
- Flutter: widget test do diálogo (carregando → contagem → confirmar;
  `aplicado = false` atualiza o número; `a_alterar = 0` sem confirmação; sem
  permissão o menu não aparece).

### Observabilidade & Auditoria (F6)

- a) **Logs/trace**: span `DefinirIaDosContatosEmLote` no `runtime_api`
  (`service`, `rpc`, `traceparent`) e `contatos.ia_em_lote` no `data_postgres`
  (`skip_all`, `tenant_id`, `habilitado`, `simulacao`, `com_busca`,
  `total_no_filtro`, `a_alterar`, `ja_no_estado`, `ignorados_inativos`,
  `aplicado`). `info` quando aplica; `warn` com `error_code` no teto e no erro
  de banco. O texto da busca **não** vai para log (pode ser um telefone).
- b) **Auditoria**: **um** evento por lote aplicado, `contato.ia_alterada_em_lote`,
  com `user_id`, `ip_address`, `user_agent`, timestamp UTC, descrição "IA
  DESLIGADA para N contatos" / "IA LIGADA para N contatos" e metadados
  `{ habilitado, com_busca, a_alterar, ja_no_estado, ignorados_inativos, contato_ids }`.
  `contato_ids` são inteiros (até 5.000) para responder "quem desligou a IA do
  contato X?"; sem telefone, sem nome, sem o texto da busca. Simulação não
  audita. Publicado assíncrono pelo `transport::bus` → `data_postgres`.
- c) **Sanitização**: nenhum telefone, nome ou busca em log, span ou auditoria;
  sem segredo envolvido.

**Aceite de F6**: testes acima verdes no CI; na dev, com um tenant de teste,
"Desativar todos" com busca de 3 contatos mostra 3, altera 3, gera 1 linha em
`audit_log` com `contato_ids` de 3 itens e o worker não responde ao contato de
teste; "Ativar todos" desfaz.

---

## Arquivos (visão consolidada)

| Camada | Arquivos | Fases |
|---|---|---|
| Contrato | `server/crates/contracts/schemas/queries/admin.proto` | F2, F6 |
| Migração | `0055_ia_por_contato.sql` (F2), migração da miniatura (F5) | F2, F5 |
| Repositório | `server/crates/infrastructure_postgres/src/clientes/contatos.rs` | F2, F6 |
| Dados | `server/apps/data_postgres/src/{main.rs,ports/cliente.rs,adapters/cliente.rs}` | F0, F2, F6 |
| Borda | `server/apps/runtime_api/src/{grpc_web.rs,rbac.rs}` | F1, F2, F6 |
| Worker | `server/apps/worker/src/main.rs` | F2, F5 |
| Ingress | `server/apps/webhook_ingress/src/main.rs` | F0, F5 |
| App | `clients/packages/api_client/...`, `clients/modulos/tenant_module/lib/src/features/contatos/...`, chat do `operacional_module` | F3, F4, F5, F6 |

## Validação (sem compilar no servidor)

- Rust e Flutter só pelo CI (`ci.yml` na branch e na `dev`) e `deploy-dev.yml`.
- Ponta a ponta na dev com tenant e contatos de teste; conferência no banco da
  dev (`ia_ativa`, `audit_log`) e no log do worker (`bot.silenciado`). Sem dados
  de produção, sem deploy de produção.

## Riscos

| Risco | Mitigação |
|---|---|
| Desligar a IA de todos por engano | Dois passos, contagem exata no botão, auditoria com ids para desfazer com "Ativar todos" ou pelo individual |
| Lote alcançar contatos que a tela não mostra | Escopo = mesmo `WHERE` da listagem, função única; teste de equivalência |
| Contagem mudar entre simulação e confirmação | `esperado` + recontagem na mesma transação; `aplicado = false` sem alterar nada |
| Lote grande travar a tabela | Teto de 5.000, `UPDATE` único indexado por `tenant_id`, trava consultiva só do tenant |
| Ativar todos religar conversa assumida | Lote não toca `bot_pode_atender` |
| Padrão `FALSE` silenciar cliente novo sem o operador perceber | Contato novo aparece na lista com IA desligada; `bot.silenciado{motivo=contato}` no painel; tenants existentes migram com `TRUE`, só tenant novo nasce `FALSE`; ligar o padrão é um clique |
| Operador achar que "desativar todos" vale para contatos novos | Aviso no diálogo e indicação do interruptor da conexão |
| Auditoria grande | `contato_ids` limitado pelo teto (até ~30 KB de JSONB por evento) |
| Campo proto editado à mão no Dart | Mesmo padrão dos vizinhos; `flutter analyze` + testes no CI |

## Reversão

- Código: `git revert -m 1 <merge>` da entrega na `dev` (deploy automático).
- Dado: "Ativar todos" (ou o inverso) desfaz o lote; o `contato_ids` da
  auditoria permite restaurar exatamente os contatos de um lote.
- A coluna `ia_ativa` e o padrão `ia_contato_novo` ficam no banco: reverter F6 não exige migração. Reverter o padrão = pôr `ia_contato_novo = TRUE` no tenant (nenhum contato existente muda).

## Decisões (motivo em uma linha)

1. Escopo do lote = busca atual da tela, vazia = todos do tenant: é o que a pessoa vê e o que espera que "todos" signifique.
2. O servidor resolve o conjunto pela busca, sem lista de ids: a lista da tela tem teto de 200 e ficaria velha.
3. Confirmação em dois passos com contagem exata, para ativar e desativar: as duas direções mudam o que muitos clientes recebem.
4. Inativos e excluídos fora do lote, inativos contados à parte: inativo é contato posto de lado de propósito, e a contagem evita surpresa.
5. Já no estado pedido não são reescritos nem auditados como alterados: auditoria e `contato_ids` refletem só o que mudou.
6. Teto de 5.000 por operação com recusa total acima: preserva a atomicidade e mantém a transação curta.
7. Uma transação com trava consultiva por tenant e `UPDATE` único: elimina falha parcial e intercalação de lotes.
8. Corrida devolvida como `aplicado = false` com contagens novas, sem erro: a tela mostra o número novo sem uma segunda chamada (o critério do tonic indicaria `Aborted`; a resposta tipada evita mapear um código novo na borda).
9. Teto estourado vira `Conflict` → `FAILED_PRECONDITION`: o cliente não deve repetir até mudar a busca, e o mapeamento já existe.
10. Permissão `clientes:write`, igual ao individual: é o cadastro do contato, e o dono pediu o mesmo escopo.
11. Um evento de auditoria por lote com `contato_ids`, sem telefone nem busca: responde "quem desligou" sem expor PII.
12. Ativar todos não religa conversa assumida: religar conversa é ação deliberada na ficha (D3).
13. (revista em 2026-12-12, por questionamento do dono) Padrão de IA do contato novo **configurável por tenant, com fábrica desligada** (`tenants_tenantconfig.ia_contato_novo`, default `FALSE`; opção c): a IA só responde a quem o operador liberou, e quem quer o comportamento de hoje liga o padrão com um clique, sem migração por contato.
    - Descartada a opção a (default `FALSE` fixo, sem interruptor): obriga ligar contato a contato e silencia o cliente novo de um negócio que depende do auto-atendimento, sem saída.
    - Descartada a opção b (ligado como hoje, com interruptor): mantém o padrão que o dono contestou.
    - Tenants existentes recebem `TRUE` na migração (preservam o comportamento; o dono muda com um clique); tenants novos nascem `FALSE`. Contatos existentes não mudam de estado.
    - Contato novo desligado fica **visível** na lista (linha com IA desligada) e a primeira mensagem dele gera `bot.silenciado{motivo=contato}`; o operador liga o contato, ou liga o padrão do tenant.
    - O interruptor da conexão (`DefinirRespostaBotInstancia`) continua sendo o "desligar tudo" de verdade.
14. Sem evento de tempo real para a lista: a tela não tem esse canal hoje e recarregar ao voltar basta.
15. F6 vem depois de F3 e antes de F4/F5: é o pedido do dono e reusa a coluna, a barreira e o controller de F2/F3.

## O que não foi verificado

- O texto exato da revisão 1 (F0–F5): só havia o resumo na conversa; nomes de
  campo, rota e migração foram fixados aqui.
- Se a resolução de contexto do worker tem cache da linha do contato (F2 decide;
  F6 segue o mesmo caminho de invalidação).
- O canal de tempo real da lista de contatos (assumido inexistente).
- Se a ficha do tenant já tem uma tela de configuração onde o campo `ia_contato_novo` cabe (F3 decide o lugar; o servidor só expõe o campo).
- O tamanho real do maior tenant em contatos (dev: 209 ativos); o teto de 5.000
  é margem, não medição de produção.
- Formato e tamanho do `JPEGThumbnail` na evolution-go 0.7.3 (F5; a fonte
  confirma o campo em `imageMessage`, o limite de 16 KB é escolha do plano).

## Correções aplicadas (frente à revisão 1)

- **Nova F6** (ativar/desativar todos) com contrato, regras, testes e O&A.
- F2 fixa os nomes: `ia_ativa`, `DefinirIaDoContato`, `MyContato.ia_ativa = 13`,
  auditoria `contato.ia_alterada`, escopo `clientes:write`, barreira entre
  instância e conversa.
- Código de erro da corrida revisto contra a doc atual do tonic (`Aborted` ×
  `FailedPrecondition`); optou-se por resposta tipada (decisão 8).
- Ordem de entrega: F6 entra após F3.

## Execução (fase E, 2026-12-12)

Aprovação: o dono aprovou a execução na conversa de 2026-12-12 ("Execute o
plano de ponta a ponta..."); registrada no workflow dotcontext (R → E).

Decisões tomadas na execução (motivo em uma linha):

- F0: além de normalizar o número digitado, o repositório procura o contato
  pelas variantes com e sem o nono dígito (`domain_whatsapp::telefone::variantes`),
  porque na dev 175 contatos do DDD 88 vieram do JID sem o nove e o operador
  digita com ele; o formato gravado de cada linha não muda (sem juntar duplicados).
- F2: `ia_contato_novo` é lido e gravado pela configuração avançada
  (`UpdateMyConfigAvancada`, escopo `configuracoes:write`), que já é parcial e
  não sobrescreve campos ausentes; a 0056 também cria a linha de configuração
  (com `TRUE`) para tenant existente sem linha.
- F4: conforme a orientação de execução do dono, a "miniatura na lista" é a da
  última imagem que o contato mandou (não a foto de perfil, que já estava na
  lista): imagem do contato, no R2, não purgada, de conversa não excluída e de
  fluxo visível; só com `atendimentos:read`/`tenant:admin`. Usa a miniatura
  JPEG da F5 quando existe.
- F5: a miniatura vai ao R2 como `<chave da mídia>-miniatura` e entra no mesmo
  ponteiro da imagem; o app a mostra até o primeiro quadro da imagem completa.
- Filtro da busca como macro + `concat!`: o sqlx 0.9 só aceita SQL estático.

Code review (todas as fases): corrigidos em `fix/revisao-bot-por-contato` —
conversa excluída na miniatura, conversa sem fluxo, miniatura JPEG e
`cacheWidth` na lista, índice `(tenant_id, contato_id)` (0058), número ignorado
normalizado na gravação, texto de permissão negada no interruptor. Descartados:
gravar a miniatura antes do download (sem o ponteiro da mídia a bolha não tem
o que mostrar; exigiria estado novo na UI, fora do plano); fila de foto com
`foto_verificada_em` nulo e linha estreita em celular (mesma regra do quadro /
app é desktop); purga de miniatura compartilhada (mesmo padrão já aceito para a
mídia content-addressable).
