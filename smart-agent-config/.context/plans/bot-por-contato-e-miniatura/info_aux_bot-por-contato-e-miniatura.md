# Documentação Auxiliar — IA por contato, ativar/desativar todos e miniatura

> Gerado em: 2026-12-11
> Plano canônico: `.context/plans/bot-por-contato-e-miniatura.md`
> Plano completo: `.context/plans/bot-por-contato-e-miniatura/plano_completo_bot-por-contato-e-miniatura.md`

## Triagem da central local (`doc_dev/libs/`)

| Lib | Stack | Versão no manifest | Doc local | Estado | Ação |
|---|---|---|---|---|---|
| sqlx | rust | 0.9 (`server/Cargo.toml`) | `doc_dev/libs/rust/sqlx.md` — ✅ ATUALIZADA, 0.9.0, verificada em 2026-10-01 | USAR LOCAL | Reaproveitada (transação, `query`/`bind`, `RETURNING`) |
| tonic | rust | 0.14.6 | `doc_dev/libs/rust/tonic.md` — verificada em 2026-06-04 (> 90 dias) | ATUALIZAR | Context7 `/websites/rs_tonic`; doc local atualizado em 2026-12-11 |
| prost | rust | 0.14.3 | `doc_dev/libs/rust/prost.md` | USAR LOCAL | Só campos escalares e `repeated`; nada novo |
| grpc (Dart) / flutter | flutter | do `pubspec` | `doc_dev/libs/flutter/grpc.md`, `flutter.md` | USAR LOCAL | `PopupMenuButton`, `AlertDialog`, `Switch`: API estável do Material, já usada no app |

Sem lib nova em nenhuma fase.

## Libs Rust

### sqlx (0.9) — fonte: `doc_dev/libs/rust/sqlx.md` (2026-10-01)

- Transação por tenant já encapsulada em `run_in_tenant_transaction` (fixa
  `app.current_tenant` para o RLS). O lote usa o `tx` recebido.
- `UPDATE ... RETURNING id` com `query_scalar::<_, i32>(...).fetch_all(&mut *tx)`.
- Trava consultiva de transação: `SELECT pg_advisory_xact_lock(hashtext($1))`
  (função do Postgres; liberada no fim da transação).

### tonic (0.14.6) — Context7 `/websites/rs_tonic` (2026-12-11)

- Construtores: `Status::invalid_argument`, `Status::failed_precondition`,
  `Status::resource_exhausted`, `Status::new(Code, msg)`.
- Critério oficial: `Unavailable` = repetir só a chamada; `Aborted` = repetir a
  sequência leitura-modificação-escrita; `FailedPrecondition` = não repetir até o
  estado ser corrigido. O plano usa resposta tipada (`aplicado = false`) para a
  corrida e `FAILED_PRECONDITION` (já mapeado de `CONFLICT` em
  `status_do_erro_interno`, `grpc_web.rs:1265`) para o teto.

## Serviços externos

### evolution-go 0.7.3 (WhatsApp) — só F5

- Webhook de mensagem de imagem traz `imageMessage.jpegThumbnail` (base64) —
  exemplo em `.context/plans/n9-conversa-completa/ref_evolution_go.md:140`.
- F0–F4 e F6 não chamam serviço externo.

## Grupo C — observabilidade e auditoria (levantamento)

| Fase | Log/trace | Auditoria | Vazamento |
|---|---|---|---|
| F0 | — | sem evento | telefone só mascarado |
| F1 | `runtime.fotos_da_lista{agendadas}` | sem evento | URL assinada não logada |
| F2 | span da RPC; `bot.silenciado{motivo=contato}` | `contato.ia_alterada` | sem telefone |
| F3 | erros na UI sem detalhe técnico | (servidor) | — |
| F4 | — | sem evento | URL não logada |
| F5 | `debug` ao descartar miniatura grande | sem evento | conteúdo de mídia fora de log |
| F6 | `DefinirIaDosContatosEmLote` + `contatos.ia_em_lote` com contagens | `contato.ia_alterada_em_lote` (1 por lote, `contato_ids`) | busca, telefone e nome fora de log/auditoria |

## Pontos do código conferidos (dev `51e78875`)

| O quê | Onde |
|---|---|
| Barreiras do bot (instância → conversa → humano → texto) | `server/apps/worker/src/main.rs:3574-3583` |
| Handler de referência (bot da instância, auditoria, "outro tenant responde igual") | `server/apps/data_postgres/src/main.rs:3907` |
| Auditoria do bot da conversa | `server/apps/data_postgres/src/main.rs:3873` |
| Listagem de contatos (excluídos fora, inativos dentro, `LIMIT`) | `server/crates/infrastructure_postgres/src/clientes/contatos.rs:416-429` |
| Teto da listagem (200) | `server/apps/data_postgres/src/adapters/cliente.rs:240` |
| Escopos de contato | `server/apps/runtime_api/src/rbac.rs:130-140` |
| Mapeamento de erro → `Status` | `server/apps/runtime_api/src/grpc_web.rs:1265` |
| `MyContato` (último campo = 12) | `server/crates/contracts/schemas/queries/admin.proto:1785` |
| Última migração | `0054_contrato_de_canal.sql` |
| Tela e permissão no app | `clients/modulos/tenant_module/lib/src/features/contatos/presentation/pages/contatos_page.dart:64-79` (`sessaoPodeAlterar`) |
