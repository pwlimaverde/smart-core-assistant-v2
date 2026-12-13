# Moka

- **Versão Recomendada:** 0.12 (feature `future`)
- **Status de Atualização:** 🔍 EM_HOMOLOGACAO
- **Última Verificação:** 2026-12-13
- **Propósito no Projeto:** Cache concorrente em memória com coalescência de carga (uma única carga por chave em voo), expiração por entrada e invalidação por predicado — usado contra cache stampede nos caches de config de tenant, catálogos do worker e permissões de fluxo da borda.
- **Documentação Oficial:** [https://docs.rs/moka](https://docs.rs/moka) · [https://github.com/moka-rs/moka](https://github.com/moka-rs/moka)
- **Library ID (Context7):** `/moka-rs/moka`

---

## 1. Por que moka (e não DashMap/Mutex<HashMap>)

O padrão "lê, se faltar carrega, grava" sobre `DashMap` ou `Mutex<HashMap>` é
**check-then-act**: com o cache frio, N requisições simultâneas fazem N cargas
(cache stampede). O `moka::future::Cache` resolve isso no próprio cache:
`get_with`/`try_get_with` garantem que só **uma** future de carga roda por chave;
as demais chamadas esperam e recebem o mesmo valor.

Plano de origem: `.context/plans/fix-cache-stampede-coalescencia.md`.

## 2. Guia de uso rápido (0.12, feature `future`)

```toml
# server/Cargo.toml — [workspace.dependencies]
moka = { version = "0.12", features = ["future"] }
# crate consumidora
moka = { workspace = true }
```

### 2.1 Construção

```rust
use std::time::Duration;
use moka::future::Cache;

let cache: Cache<Uuid, Arc<Valor>> = Cache::builder()
    .max_capacity(10_000)
    .time_to_live(Duration::from_secs(30))
    .build();
```

- `max_capacity(u64)`, `initial_capacity(usize)`.
- `time_to_live(Duration)` (desde a inserção), `time_to_idle(Duration)`.
- `expire_after(impl Expiry<K, V> + Send + Sync + 'static)` — expiração por entrada.
- `support_invalidation_closures()` — obrigatório para `invalidate_entries_if`.

### 2.2 Carga coalescida

```rust
pub async fn try_get_with<F, E>(&self, key: K, init: F) -> Result<V, Arc<E>>
where
    F: Future<Output = Result<V, E>>,
    E: Send + Sync + 'static;
```

- Só uma `init` roda por chave; as chamadas concorrentes esperam por ela.
- Em `Err(_)` **nada é gravado** e o erro volta como `Arc<E>` para todas as
  chamadas que esperavam aquela carga. Se `E` não é `Clone` (ex.: `DbError`),
  replique o erro a partir do `&E` preservando a classificação.
- `get_with(key, init)` é a variante infalível.

### 2.3 Invalidação

```rust
pub async fn invalidate<Q>(&self, key: &Q);            // async
pub fn invalidate_all(&self);                           // síncrono
pub fn invalidate_entries_if<F>(&self, predicate: F)    // síncrono
    -> Result<PredicateId, PredicateError>
where F: Fn(&K, &V) -> bool + Send + Sync + 'static;
```

- `invalidate_entries_if` só funciona com `support_invalidation_closures()`;
  sem isso devolve `PredicateError::InvalidationClosuresDisabled`.
- O predicado vale para entradas inseridas **antes** do registro. Uma carga em
  voo que termina depois pode gravar o valor velho: por isso o
  `TenantConfigCache` usa **chave versionada** (época global + geração do
  tenant); quem lê depois da invalidação usa a chave nova e nunca vê o valor
  velho.

### 2.4 Expiração por entrada (jitter)

```rust
use moka::Expiry;
use std::time::{Duration, Instant};

struct ExpiracaoComJitter { base: Duration, jitter_max_s: u64 }

impl<K: std::hash::Hash, V> Expiry<K, V> for ExpiracaoComJitter {
    fn expire_after_create(&self, chave: &K, _v: &V, _em: Instant) -> Option<Duration> {
        use std::hash::BuildHasher;
        let extra = std::collections::hash_map::RandomState::new().hash_one(chave)
            % (self.jitter_max_s + 1);
        Some(self.base + Duration::from_secs(extra))
    }
}
```

`expire_after_read`/`expire_after_update` têm implementação padrão (mantêm a
expiração), então basta `expire_after_create`. Na 0.12 o `Instant` é o
`std::time::Instant`.

### 2.5 Leitura e escrita diretas

`get(&key).await -> Option<V>` (entrada expirada volta `None` mesmo antes da
limpeza) e `insert(key, value).await`. No projeto, só os testes usam essas duas.

## 3. Cuidados

- `Cache` é `Clone` barato (Arc interno): clone para compartilhar entre tasks.
- A limpeza é preguiçosa (tarefas de manutenção nas próprias chamadas); `entry_count()`
  pode ficar defasado — não use em assert de teste sem `run_pending_tasks().await`.
- Testes com coalescência: `#[tokio::test(flavor = "multi_thread")]` + `Barrier`
  para disparar as chamadas juntas, e atraso no dublê para manter a carga em voo.

## Histórico de Atualizações

- 2026-12-13 — criado (plano `fix-cache-stampede-coalescencia`). Fonte: Context7
  `/moka-rs/moka` (docs da 0.12.8). Status `EM_HOMOLOGACAO` até o primeiro deploy
  verde com a lib; o `cargo audit` do CI é o gate das dependências transitivas.
