# 43 — Plano: correção de cache stampede e concorrência nos caches (moka)

> **Status:** concluído. E1 a E3 na `dev` (último merge `c75b14ad`, `v0.2.5-beta.24`); registro fechado em 2026-12-27.
> **Origem:** auditoria de performance de 13/12 (relatório na conversa, não salvo;
> reconstruído e conferido no código da `dev` em `562d8d6d`).
> **Fonte da verdade:** `.context/plans/fix-cache-stampede-coalescencia.md` (plano
> completo e info_aux em `.context/plans/fix-cache-stampede-coalescencia/`). Este
> arquivo é cópia de referência e fica como histórico.

---

## Objetivo

Tirar dos três caches em memória do backend o padrão check-then-act que causa
cache stampede e, no caso das permissões de fluxo, **envenenamento**: uma falha
transitória do `data_postgres` hoje some com os fluxos do atendente por 30 s.

## Diagnóstico conferido no código

| # | Onde (dev `562d8d6d`) | Problema |
|---|---|---|
| 1 | `server/apps/runtime_api/src/main.rs` `resolver_flow_permissions` (l. 481-533) e `extrair_permissoes` (535-544); `server/apps/runtime_api/src/grpc_web.rs` `resolver_flow_permissions_web` (1254-1318) e `extrair_permissoes_web` (1320-1329) | Falha do `GetUserFlowPermissions` (timeout de 3 s, erro de transporte ou `MessageKind::Error`) vira `Vec::new()` e **é gravada** no Redis com `ttl: 30`. O atendente perde todos os fluxos por 30 s. Sem coalescência: N requisições no miss fazem N consultas. Código duplicado nos dois arquivos. A função web é chamada em 12 rotas. |
| 2 | `server/crates/infrastructure_postgres/src/config_cache.rs` `get_config` (l. 126-136) | `DashMap::get` → miss → `resolve_from_db` → `insert`: N resoluções simultâneas no cache frio; um `invalidate` que chega durante uma carga em voo é desfeito pelo `insert` do valor velho. Sem TTL. |
| 3 | `server/apps/worker/src/main.rs` `FluxosCache`/`IntentsCache` (l. 31-109), `carregar_intents` (425-457), `carregar_fluxos_disponiveis` (647-702); `transferencia_ia.rs` `impl FluxosCache { invalidar }` (106-113) | Mesmo check-then-act sobre `Mutex<HashMap>`: N RPCs `ListarFluxosDoTenant`/`ListIntents` simultâneas por tenant no miss. Dois tipos idênticos duplicados. |

Fora do escopo (recomendações 4-6 da auditoria, ficam registradas):
`apps/worker/src/config_tenant.rs` (TTL lido do ambiente a cada chamada → `OnceLock`),
`control_plane` OAuth CIMD (cache de metadados) e `local_engine` `media_cache`
(`.tmp` com nome único; cliente Windows, pipeline próprio).

## Decisões

1. **moka 0.12 (`future`)** em `[workspace.dependencies]`, referenciada só em
   `infrastructure_postgres`, `worker` e `runtime_api`. Motivo: coalescência por
   chave (`try_get_with`) e expiração por entrada prontas e testadas; não
   reimplementar single-flight à mão.
2. **Falha nunca é gravada** (nem no moka, nem no Redis). Fail-closed só para as
   requisições que esperavam aquela carga.
3. **Jitter sem `rand`**: `RandomState::new().hash_one(...)` (std).
4. **Assinaturas públicas preservadas** (`TenantConfigCache::new/get_config/invalidate/invalidate_all`;
   `resolver_flow_permissions` e `resolver_flow_permissions_web` viram delegações
   de uma linha), para o diff não se espalhar pelas 12 rotas e pelos consumidores
   do cache de config.
5. `Cargo.lock` atualizado sem compilar (`cargo metadata` em contêiner `rust`),
   para o `cargo audit` do CI enxergar a moka e as transitivas.

## Fases

### Fase P — Planejamento (este documento)
Entrega: plano canônico + artefatos + cópia `doc_dev/planejamento/43-plano-fix-cache-stampede-coalescencia.md`
+ `doc_dev/libs/rust/moka.md`. Branch `docs/fix-cache-stampede-plano`.
**Aceite:** arquivos no `dev`, CI da `dev` verde (deploy da dev sem implantar, só docs).

### Fase R — Revisão do desenho
Revisão técnica feita na própria execução (o dono pediu execução de ponta a
ponta, sem gate humano). Pontos revisados: chave versionada contra a corrida de
invalidação; erro não-`Clone`; cache global estático no `runtime_api` (as
assinaturas não carregam estado); risco de contaminação entre testes pelo cache
estático (nenhum teste do `runtime_api` simula `GetUserFlowPermissions` com
sucesso — conferido por grep — e a janela é de 2 s).

### Fase E — Execução (três entregas, nesta ordem)

#### E1 — `fix/flow-permissions-sem-envenenamento` (slug de execução `fix-cache-flow-permissions`)

Arquivos: `server/Cargo.toml` (moka no workspace), `server/Cargo.lock`,
`server/apps/runtime_api/Cargo.toml`, novo `server/apps/runtime_api/src/flow_permissions.rs`,
`main.rs` (`mod flow_permissions;`, delegação, remove `extrair_permissoes`),
`grpc_web.rs` (delegação, remove `extrair_permissoes_web` e move seus testes).

Desenho:
- `trait FontePermissoes` (pub(crate), `async fn` em trait): `ler_cache`,
  `consultar_banco -> Result<Vec<i32>, FalhaPermissoes>`, `gravar_cache(perms, ttl_s)`.
  `FonteRpc<'a>(&'a AuthDeps)` implementa com os mesmos envelopes e prazos de hoje
  (`GetCache` 2 s, `GetUserFlowPermissions` 3 s, `SetCache` 2 s).
- `Resolvedor { coalescedor: moka::future::Cache<(Uuid, i32), Arc<Vec<i32>>> }`,
  TTL 2 s, capacidade 10.000; `static RESOLVEDOR: LazyLock<Resolvedor>`.
- `resolver_com(fonte, tenant, user, traceparent)`: `try_get_with` sobre
  {Redis hit → devolve; senão banco → em sucesso grava no Redis com TTL
  `30 ± 3 s` → devolve}. Erro → `warn!` com `error_code` e `Vec::new()` só para
  esta(s) requisição(ões); nada gravado.
- `pub(crate) fn extrair_permissoes(payload) -> Option<Vec<i32>>` única.
- Payload de sucesso sem `permissions` legível passa a ser **falha** (antes virava
  lista vazia gravada).

Testes (unitários, dublê de `FontePermissoes` com contadores):
1. falha do banco não grava no Redis nem no moka, devolve `[]`, e a chamada
   seguinte com o banco saudável devolve as permissões;
2. 50 chamadas simultâneas (multi_thread, `Barrier`, `JoinSet`, 100 ms no dublê)
   → 1 consulta ao banco e 1 gravação no Redis;
3. hit no Redis não consulta o banco;
4. TTL do Redis sempre em `27..=33`;
5. `extrair_permissoes` (testes movidos do `grpc_web.rs`).

**Aceite:** CI verde na branch e na `dev` (fmt, clippy `-D warnings`, testes,
llvm-cov, `cargo audit` com a moka), deploy da dev verde com smoke, review sem
achado aberto.

#### E2 — `fix/tenant-config-cache-coalescencia` (slug `fix-cache-tenant-config`)

Arquivos: `server/crates/infrastructure_postgres/Cargo.toml`,
`server/crates/infrastructure_postgres/src/config_cache.rs`.

Desenho:
- `cache: moka::future::Cache<ChaveConfig, Arc<RuntimeConfig>>` com
  `ChaveConfig = (Uuid, u64 /*época*/, u64 /*geração*/)`, `max_capacity(10_000)`,
  `expire_after(ExpiracaoComJitter { base: 600 s, jitter até 120 s })`,
  `support_invalidation_closures()`.
- `epoca: AtomicU64`, `geracoes: DashMap<Uuid, u64>`.
- `get_config`: monta a chave com época e geração atuais e chama `try_get_with`;
  erro `Arc<DbError>` → `replicar_erro(&e)`.
- `invalidate(&t)`: incrementa a geração do tenant e
  `invalidate_entries_if(|k, _| k.0 == t)` (falha do predicado só é logada: a
  geração nova já garante que ninguém lê o velho).
- `invalidate_all()`: incrementa a época e `invalidate_all()`.
- `trait CarregadorConfig` interno (`Pin<Box<dyn Future…>>`), `CarregadorPg`
  com `resolve_runtime_config`; construtor de teste `com_carregador`.
- Assinaturas públicas intactas.

Testes:
1. 100 `get_config` simultâneos com cache frio (multi_thread, `Barrier`,
   `JoinSet`, dublê com 100 ms) → carregador chamado **1** vez, todos com o mesmo `Arc`;
2. falha coalescida: 20 chamadas simultâneas com o dublê devolvendo
   `PoolTimedOut` → todas `Err` com `code() == ErrorCode::DbConnectionFailed`,
   carregador 1 vez; a chamada seguinte recarrega (cache não envenenado);
3. invalidação durante carga em voo: carga 1 segura num `Notify`, `invalidate`,
   libera → a próxima leitura dispara carga 2 e devolve o valor novo;
4. `invalidate_all` força recarga; `replicar_erro` preserva `code()` de todas as variantes.

**Aceite:** igual a E1.

#### E3 — `fix/worker-catalogos-coalescencia` (slug `fix-cache-worker-catalogos`)

Arquivos: `server/apps/worker/Cargo.toml`, `server/apps/worker/src/main.rs`,
`server/apps/worker/src/transferencia_ia.rs`.

Desenho:
- `struct CachePorTenant<T>` sobre `moka::future::Cache<Uuid, Arc<T>>`,
  `time_to_live` = `SMARTCORE_FLUXOS_CACHE_TTL_SEGUNDOS` (padrão 30),
  capacidade 10.000; `novo()`, `com_ttl(d)`, `obter_ou_carregar(tenant, fut)`
  (`try_get_with`), `invalidar(tenant)`; `obter`/`gravar` só em `#[cfg(test)]`.
- `type FluxosCache = CachePorTenant<Vec<FluxoItem>>`,
  `type IntentsCache = CachePorTenant<Vec<IntentDefInput>>` — os 17 pontos que
  montam `AppState` nos testes seguem com `::novo()`.
- `carregar_intents`/`carregar_fluxos_disponiveis`: a RPC vai para dentro da
  carga; erro → `warn!` + lista vazia **não gravada**.
- `transferencia_ia.rs`: remove o `impl FluxosCache { invalidar }` duplicado e
  ajusta imports/testes. `fluxos_cache_respeita_ttl` passa a usar `com_ttl`.

Testes: 100 `obter_ou_carregar` simultâneos → 1 carga; erro não gravado
(seguinte recarrega); TTL; invalidar por tenant.

**Aceite:** igual a E1; e, após o último deploy, `runtime_api`, `worker` e
`data_postgres` healthy na dev e `deploys.log` com `status=ok` para o commit final.

### Fase V — Verificação
Por entrega: CI da branch, CI da `dev`, `Deploy → DEV` (smoke) e beta
`vX.Y.Z-beta.N`. Review com `.context/skills/code-review/SKILL.md` antes do merge.
**Verificado por CI:** compilação, fmt, clippy, testes unitários e de integração,
cobertura (relatório), `cargo audit`. **Não verificado:** comportamento sob carga
real (não há teste de carga na dev).

### Fase C — Conclusão
Atualizar `.context/docs/architecture.md` (seção de caches), registrar SHAs e
runs neste plano, marcar fases e arquivar o plano (etapa 7 do plan-restructuring).

## Observabilidade & Auditoria (por fase)

| Fase | a) Logs/traces | b) audit_log | c) Sanitização |
|---|---|---|---|
| E1 | `warn!` em falha de resolução com `tenant_id`, `user_id`, `error_code` (`TRANSPORT_*`/código do `ErrorEnvelope`/`PAYLOAD_INVALIDO`) e `trace_id` herdado do span; `debug!` em hit do Redis. Sem `instrument(err)`: a falha é tratada (fail-closed), não propagada. | Sem evento de auditoria: leitura de permissões já existente, sem mudança de estado sensível. | Só IDs numéricos e UUID; nenhum token/JWT logado. |
| E2 | Mantém `#[instrument(skip(self), fields(tenant_id), err)]` em `get_config` (todo erro é falha real de infra); `debug!` de miss/carga; `warn!` se `invalidate_entries_if` falhar. | Sem evento de auditoria: cache de leitura; mudanças de `TenantConfig` já são auditadas por quem grava. | `RuntimeConfig` mantém chaves em `SecretString`; o `Debug` do cache só mostra contagem. |
| E3 | `warn!` em falha de `ListIntents`/`ListarFluxosDoTenant` (como hoje), agora com a garantia de que a falha não é cacheada. | Sem evento de auditoria. | Sem PII: só `tenant_id` e a mensagem de erro do transporte. |

## Correções aplicadas (em relação ao resumo da auditoria)

- Linhas conferidas: o resumo citava o cache do worker em ~31-105; o bloco real vai
  até a linha 109 (`IntentsCache::gravar`). As demais faixas bateram.
- O resumo dizia que `obter`/`gravar` "só existem para teste"; hoje eles são usados
  em produção (`carregar_*`). Depois da E3 passam a ser `#[cfg(test)]`.
- Acrescentado: payload de sucesso ilegível no `GetUserFlowPermissions` passa a ser
  falha (antes virava `[]` gravado — mesma classe de envenenamento).
- Acrescentado: o `Cargo.lock` precisa entrar no commit para o `cargo audit`
  enxergar a moka (o audit lê o lockfile versionado).
- O plano completo foi redigido pela sessão principal (já em modelo Opus), sem
  subagente separado para a etapa 4.
