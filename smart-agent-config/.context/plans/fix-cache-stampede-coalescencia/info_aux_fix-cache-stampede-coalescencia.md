# Documentação Auxiliar — Correção de cache stampede e concorrência nos caches

> Gerado em: 2026-12-13
> Plano canônico: `.context/plans/fix-cache-stampede-coalescencia.md`
> Plano completo: `.context/plans/fix-cache-stampede-coalescencia/plano_completo_fix-cache-stampede-coalescencia.md`

## Triagem da central local (etapa 2a)

| Lib | Stack | Doc local | Estado | Ação |
|---|---|---|---|---|
| moka 0.12 (`future`) | rust | não existia | CRIAR | Context7 `/moka-rs/moka` → criado `doc_dev/libs/rust/moka.md` |
| dashmap 6.1 | rust | `doc_dev/libs/rust/dashmap.md` (2026-06-01) | USAR LOCAL | Continua só para o mapa de gerações do `TenantConfigCache` |
| tokio 1.x | rust | `doc_dev/libs/rust/tokio.md` | USAR LOCAL | `sync::Barrier`, `task::JoinSet`, `#[tokio::test(flavor = "multi_thread")]` — APIs estáveis |
| tracing 0.1 | rust | `doc_dev/libs/rust/tracing.md` | USAR LOCAL | `warn!`/`debug!` com campos estruturados |
| sqlx 0.9.1 | rust | `doc_dev/libs/rust/sqlx.md` | USAR LOCAL (conferido no fonte) | Variantes de `sqlx::Error` usadas pela réplica do erro |

Serviços externos (Grupo B): **nenhum**. Toda a mudança é interna aos processos
`runtime_api`, `worker` e à crate `infrastructure_postgres` (usada pelo
`data_postgres`). As chamadas a `data_redis`/`data_postgres` continuam pelo
`transport::MuxClient` existente, sem contrato novo.

## Libs Rust

### moka (0.12, feature `future`) — fonte: Context7 `/moka-rs/moka`, docs 0.12.8

Resumo completo e exemplos em `doc_dev/libs/rust/moka.md`. Pontos que o plano usa:

- `Cache::builder().max_capacity(n).time_to_live(d).expire_after(e).support_invalidation_closures().build()`.
- `try_get_with(key, fut) -> Result<V, Arc<E>>` com `E: Send + Sync + 'static`;
  em erro nada é gravado; concorrentes da mesma chave compartilham a carga e o erro.
- `invalidate(&k).await` (async), `invalidate_all()` e
  `invalidate_entries_if(pred) -> Result<PredicateId, PredicateError>` (síncronos).
- `invalidate_entries_if` exige `support_invalidation_closures()`; o predicado só
  alcança entradas inseridas antes do registro — carga em voo pode gravar depois.
- `Expiry::expire_after_create(&self, &K, &V, std::time::Instant) -> Option<Duration>`;
  os outros dois métodos têm padrão.
- `get(&k).await` devolve `None` para entrada expirada antes da limpeza.

### sqlx 0.9.1 — variantes de `sqlx::Error` (conferidas no fonte `sqlx-core-0.9.1/src/error.rs`)

`Configuration`, `InvalidArgument(String)`, `Database(Box<dyn DatabaseError>)`,
`Io(io::Error)`, `Tls`, `Protocol(String)`, `RowNotFound`, `TypeNotFound`,
`ColumnIndexOutOfBounds`, `ColumnNotFound(String)`, `ColumnDecode`, `Encode`,
`Decode`, `AnyDriverError`, `PoolTimedOut`, `PoolClosed`, `WorkerCrashed`,
`Migrate`, … — `sqlx::Error` não é `Clone`; `DbError` também não. A réplica
(`replicar_erro`) reconstrói só o que muda a classificação de `DbError::code()`:
`RowNotFound`, `PoolTimedOut`, `PoolClosed`, `Io(kind)`, violação 23xxx →
`UniqueViolation(msg)`, resto → `Protocol(msg)` (classifica como `DbQueryFailed`).

### tokio (USAR LOCAL — `doc_dev/libs/rust/tokio.md`)

`tokio::sync::Barrier::new(n)` + `wait().await`; `tokio::task::JoinSet`
(`spawn`, `join_next().await`); `#[tokio::test(flavor = "multi_thread", worker_threads = 4)]`.
O CI roda `--test-threads=1` (serializa testes, não as threads do runtime de cada teste).

## Notas Gerais

- O CI não usa `--locked` no build/testes, mas o `cargo audit` lê o `Cargo.lock`
  versionado: o lockfile **tem** de entrar no commit com a moka e as transitivas,
  senão o audit não as enxerga. O lockfile é atualizado sem compilar
  (`cargo metadata` num contêiner `rust`), respeitando a regra de não compilar no
  servidor.
- `RandomState::new().hash_one(x)` (std, estável desde 1.71) dá o jitter sem
  depender da crate `rand`.
