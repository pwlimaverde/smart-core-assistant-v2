# Documentação auxiliar — Reformulação dos contatos

> Coletado em 2026-12-22. Plano: `plano_completo_contatos-reformulacao.md`. Referências de produto, vCard e LGPD: `pesquisa.md`, §2, §3.2 e §7.

## Libs
| Lib | Fonte | O que o plano usa |
|---|---|---|
| sqlx 0.9.1 | `doc_dev/libs/rust/sqlx.md` (2026-10-01) e Context7 `/transact-rs/sqlx` | `Transaction` com `&mut *tx`; `Migrator::run_to(versao, conn)` aplica até uma versão e `run` completa depois (teste de salto). Migração de número menor ainda não aplicada é aplicada normalmente. Migração aplicada e ausente do binário é erro, salvo `set_ignore_missing` |
| protobuf (Dart) 6.1.0 (`^6.0.0` no `api_client`) | fonte do pacote no pub-cache | `_writeToCodedBufferWriter` grava todo campo não nulo, inclusive texto vazio; campo não informado não vai. Por isso `optional` no servidor distingue os dois casos também para o app instalado |
| prost / tonic | `doc_dev/libs/rust/{prost,tonic}.md` | `optional string` vira `Option<String>`; padrão já usado no `admin.proto` |
| Flutter 3.47.9 (CI) | Context7 `/websites/api_flutter_dev` | `RadioGroup<T>(groupValue, onChanged, child)` para a escolha por campo; `groupValue` em `RadioListTile` está obsoleto desde a 3.32 |
| Stubs Dart | `doc_dev/planejamento/39-plano-exclusao-definitiva.md` | `protoc_plugin` 25.0.0, com o SDK em `/opt/dart-sdk` |
| Stubs Python | `mcp_server/scripts/gen_proto.py` | gerados no CI, fora do git |

`prost.md` está com verificação de junho; não foi renovada porque o plano não usa API nova dela.

## PostgreSQL
- Índice único por expressão exige função `IMMUTABLE`; `telefone_chave` (0066) é.
- Índice parcial único não é adiável: rebaixar o principal antigo antes de promover o novo.
- `UPDATE OF coluna` dispara mesmo com valor igual: o gatilho usa `WHEN (OLD.x IS DISTINCT FROM NEW.x)`.
- `INSERT ... ON CONFLICT` no contato não cobre a violação gerada pelo gatilho em outra tabela: filtrar antes os números já cadastrados.
- Superusuário ignora RLS, mesmo com `FORCE`.

## Pontos do código a alterar por causa do número (F3)
- `infrastructure_postgres/src/clientes/contatos.rs`: `telefone_gravado`, `salvar`, `criar_manual`, `atualizar`, `buscar_por_telefone`, `atualizar_perfil_whatsapp`, `filtro_da_busca!`
- `.../clientes/importacao.rs`: `carregar_base`, `removivel_do_lote!`, criação em lote
- `.../atendimentos/atendimentos.rs`: `criar`, `criar_manual`, `buscar_ativo_por_contato`, `atendimento_para_mensagem_do_contato`, `buscar_ativo_por_telefone`, `atendimento_do_contato_no_instante`, `contatos_do_quadro`, `contato_do_atendimento`, `listar_ativos_do_tenant`, exportação do quadro
- `.../atendimentos/mensagens.rs`: destino do envio, reprocesso, leitura, `resolver_destino_do_atendimento`, `importar_conversa_do_historico`
- `.../atendimentos/encaminhamento.rs`: `avaliar_destinos`, `listar_destinos`
- `.../integracoes/whitelist.rs`: `contato_na_lista_branca!`, `contato_unico_do_telefone`, `definir_para_contato`, `listar_todas`
- `.../exclusao.rs`: descrição e aba "Excluídos"
- `data_postgres/src/adapters/atendimento.rs`: `resolver_atendimento_para_contato`, `iniciar_atendimento_manual`, consulta do pedido de avaliação
- `webhook_ingress/src/main.rs`: `extrair_sender`; `domain_whatsapp/src/lib.rs`: normalização do remetente

## Observabilidade e auditoria
Resolvidas por fatia no plano completo. Regra comum: ids, contagens e nomes de campo; nunca valor.
