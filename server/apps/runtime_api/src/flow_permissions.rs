//! Provider de `flow_permissions` (RBAC fino por fluxo — WS-5a), único para as
//! duas bordas: o `transport::Server` (`main::resolver_flow_permissions`) e a
//! fachada gRPC-Web (`grpc_web::resolver_flow_permissions_web`).
//!
//! Decisão (confirmada com o dono): RPC ao `data_postgres` como fonte de verdade,
//! com cache curto no `data_redis` no caminho quente (cache-aside). Plano 43
//! (`fix-cache-stampede-coalescencia`, entrega E1) corrigiu duas falhas:
//!
//! 1. **Envenenamento.** A falha do `GetUserFlowPermissions` (timeout de 3 s, erro
//!    de transporte ou resposta de erro) virava `[]` e era GRAVADA no Redis por
//!    30 s: o atendente perdia todos os fluxos até o cache expirar. Agora a falha
//!    nunca é gravada; só a requisição que falhou sai sem fluxos (fail-closed).
//! 2. **Stampede.** N requisições do mesmo usuário no cache frio faziam N
//!    consultas ao banco. Agora uma janela de coalescência em memória (moka,
//!    2 s) garante uma única resolução em voo por (tenant, usuário).
//!
//! O TTL do Redis ganhou jitter (30 s ± 3 s) para as entradas de vários usuários
//! gravadas juntas não expirarem juntas.

use std::future::Future;
use std::hash::BuildHasher;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use application::auth::login::{montar_envelope_request, AuthDeps};
use contracts::MessageKind;
use uuid::Uuid;

/// Janela da coalescência em memória. Curta de propósito: a revogação de um
/// fluxo continua valendo em, no máximo, o TTL do Redis mais esta janela.
const JANELA_COALESCENCIA: Duration = Duration::from_secs(2);
/// Teto de entradas da coalescência (pares tenant/usuário ativos no processo).
const CAPACIDADE_COALESCENCIA: u64 = 10_000;
/// TTL-base do cache de permissões no `data_redis`, em segundos.
const TTL_REDIS_BASE_S: u64 = 30;
/// Jitter máximo, para mais ou para menos, sobre o TTL-base.
const TTL_REDIS_JITTER_S: u64 = 3;

const PRAZO_CACHE: Duration = Duration::from_secs(2);
const PRAZO_BANCO: Duration = Duration::from_secs(3);

/// Por que a resolução das permissões falhou. Nunca carrega token nem payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FalhaPermissoes {
    /// Erro do transporte até o `data_postgres` (timeout, conexão fechada…).
    Transporte(String),
    /// O `data_postgres` respondeu `MessageKind::Error` com este código.
    Servico(String),
    /// Resposta de sucesso sem a lista `permissions` legível. Antes virava `[]`
    /// gravado no cache — a mesma classe de envenenamento.
    PayloadInvalido,
}

impl FalhaPermissoes {
    /// Código estável para o campo `error_code` do log.
    fn codigo(&self) -> &str {
        match self {
            Self::Transporte(_) => "TRANSPORT_FAILURE",
            Self::Servico(codigo) => codigo.as_str(),
            Self::PayloadInvalido => "PAYLOAD_INVALIDO",
        }
    }
}

impl std::fmt::Display for FalhaPermissoes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transporte(detalhe) => write!(f, "falha de transporte: {detalhe}"),
            Self::Servico(codigo) => write!(f, "data_postgres respondeu erro {codigo}"),
            Self::PayloadInvalido => write!(f, "resposta sem lista de permissões legível"),
        }
    }
}

/// As três operações de que o resolvedor precisa. Separadas em trait para o
/// teste trocar o `data_redis`/`data_postgres` por um dublê com contadores.
pub(crate) trait FontePermissoes: Sync {
    /// Lê o cache curto; `None` em miss ou falha (o cache é só otimização).
    fn ler_cache(
        &self,
        tenant: Uuid,
        user_id: i32,
        traceparent: &str,
    ) -> impl Future<Output = Option<Vec<i32>>> + Send;

    /// Consulta a fonte de verdade.
    fn consultar_banco(
        &self,
        tenant: Uuid,
        user_id: i32,
        traceparent: &str,
    ) -> impl Future<Output = Result<Vec<i32>, FalhaPermissoes>> + Send;

    /// Repovoa o cache curto (best-effort).
    fn gravar_cache(
        &self,
        tenant: Uuid,
        user_id: i32,
        permissoes: &[i32],
        ttl_s: u64,
        traceparent: &str,
    ) -> impl Future<Output = ()> + Send;
}

/// Fonte de produção: RPC ao `data_redis` e ao `data_postgres` pelos
/// `MuxClient` do `AuthDeps`, com os mesmos métodos e prazos de antes.
struct FonteRpc<'a>(&'a AuthDeps);

impl FontePermissoes for FonteRpc<'_> {
    async fn ler_cache(&self, tenant: Uuid, user_id: i32, traceparent: &str) -> Option<Vec<i32>> {
        let req = montar_envelope_request(
            tenant,
            traceparent,
            "GetCache",
            &serde_json::json!({ "user_id": user_id }),
        );
        let resp = self.0.redis.call(req, PRAZO_CACHE).await.ok()?;
        if resp.kind == MessageKind::Error as i32 {
            return None;
        }
        extrair_permissoes(&resp.payload)
    }

    async fn consultar_banco(
        &self,
        tenant: Uuid,
        user_id: i32,
        traceparent: &str,
    ) -> Result<Vec<i32>, FalhaPermissoes> {
        let req = montar_envelope_request(
            tenant,
            traceparent,
            "GetUserFlowPermissions",
            &serde_json::json!({ "user_id": user_id }),
        );
        let resp = self
            .0
            .pg
            .call(req, PRAZO_BANCO)
            .await
            .map_err(|e| FalhaPermissoes::Transporte(e.to_string()))?;
        if resp.kind == MessageKind::Error as i32 {
            let codigo = resp
                .error
                .map(|e| e.code)
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| "UNKNOWN".to_string());
            return Err(FalhaPermissoes::Servico(codigo));
        }
        extrair_permissoes(&resp.payload).ok_or(FalhaPermissoes::PayloadInvalido)
    }

    async fn gravar_cache(
        &self,
        tenant: Uuid,
        user_id: i32,
        permissoes: &[i32],
        ttl_s: u64,
        traceparent: &str,
    ) {
        let req = montar_envelope_request(
            tenant,
            traceparent,
            "SetCache",
            &serde_json::json!({
                "user_id": user_id,
                "permissions": permissoes,
                "ttl": ttl_s,
            }),
        );
        // Best-effort: falha ao repovoar só custa uma consulta a mais depois.
        let _ = self.0.redis.call(req, PRAZO_CACHE).await;
    }
}

/// Resolvedor com coalescência: no máximo uma resolução em voo por
/// (tenant, usuário); as requisições simultâneas esperam por ela.
pub(crate) struct Resolvedor {
    coalescedor: moka::future::Cache<(Uuid, i32), Arc<Vec<i32>>>,
}

impl Resolvedor {
    pub(crate) fn novo(janela: Duration) -> Self {
        Self {
            coalescedor: moka::future::Cache::builder()
                .max_capacity(CAPACIDADE_COALESCENCIA)
                .time_to_live(janela)
                .build(),
        }
    }

    /// Resolve as permissões: Redis → banco (repovoando o Redis). Falha devolve
    /// lista vazia só para quem esperava esta resolução e não grava nada.
    pub(crate) async fn resolver_com<F: FontePermissoes>(
        &self,
        fonte: &F,
        tenant: Uuid,
        user_id: i32,
        traceparent: &str,
    ) -> Vec<i32> {
        let carga = async {
            if let Some(permissoes) = fonte.ler_cache(tenant, user_id, traceparent).await {
                tracing::debug!(tenant_id = %tenant, user_id, "flow_permissions: hit no data_redis");
                return Ok(Arc::new(permissoes));
            }
            let permissoes = fonte
                .consultar_banco(tenant, user_id, traceparent)
                .await
                .inspect_err(|falha| {
                    // Logado aqui, dentro da carga, que roda uma vez: as
                    // requisições coalescidas não repetem a mesma linha.
                    tracing::warn!(
                        tenant_id = %tenant,
                        user_id,
                        error_code = falha.codigo(),
                        erro = %falha,
                        "flow_permissions: resolução falhou; requisições em espera seguem sem fluxos e nada foi cacheado"
                    );
                })?;
            fonte
                .gravar_cache(
                    tenant,
                    user_id,
                    &permissoes,
                    ttl_redis_com_jitter(),
                    traceparent,
                )
                .await;
            Ok::<_, FalhaPermissoes>(Arc::new(permissoes))
        };
        // Em erro: fail-closed nesta requisição (já logado na carga); a próxima
        // tenta de novo, porque a falha não foi gravada nem aqui nem no data_redis.
        self.coalescedor
            .try_get_with((tenant, user_id), carga)
            .await
            .map(|permissoes| permissoes.as_ref().clone())
            .unwrap_or_default()
    }
}

/// Resolvedor do processo. Estático porque as duas bordas chamam com a mesma
/// assinatura de antes (`deps`, tenant, usuário, traceparent), sem estado extra.
static RESOLVEDOR: LazyLock<Resolvedor> = LazyLock::new(|| Resolvedor::novo(JANELA_COALESCENCIA));

/// Ponto de entrada das duas bordas. Superusuário não deve chegar aqui: o bypass
/// de fluxo dele já ocorre via escopo em `RequestContext::has_flow_permission`.
pub(crate) async fn resolver(
    deps: &AuthDeps,
    tenant_id: &str,
    user_id: i32,
    traceparent: &str,
) -> Vec<i32> {
    let tenant = Uuid::parse_str(tenant_id).unwrap_or_else(|_| Uuid::nil());
    RESOLVEDOR
        .resolver_com(&FonteRpc(deps), tenant, user_id, traceparent)
        .await
}

/// TTL do cache no Redis: `TTL_REDIS_BASE_S ± TTL_REDIS_JITTER_S`. O hash com
/// semente aleatória por chamada dispensa a crate `rand`.
fn ttl_redis_com_jitter() -> u64 {
    let amplitude = 2 * TTL_REDIS_JITTER_S + 1;
    let sorteio =
        std::collections::hash_map::RandomState::new().hash_one(std::time::Instant::now());
    TTL_REDIS_BASE_S - TTL_REDIS_JITTER_S + sorteio % amplitude
}

/// Lista `permissions` do payload JSON (`{"permissions": [1, 2]}`); `None` se o
/// payload não é JSON ou não tem a lista.
pub(crate) fn extrair_permissoes(payload: &[u8]) -> Option<Vec<i32>> {
    let json: serde_json::Value = serde_json::from_slice(payload).ok()?;
    let arr = json.get("permissions")?.as_array()?;
    Some(
        arr.iter()
            .filter_map(|v| v.as_i64())
            .map(|v| v as i32)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// Dublê da fonte: cache (por tenant e usuário, como o `data_redis`) e banco
    /// em memória, com contadores e atraso.
    #[derive(Default)]
    struct FonteFalsa {
        cache: Mutex<HashMap<(Uuid, i32), Vec<i32>>>,
        banco: Mutex<Option<Result<Vec<i32>, FalhaPermissoes>>>,
        atraso_banco: Duration,
        consultas_banco: AtomicUsize,
        gravacoes_cache: AtomicUsize,
        ttls_gravados: Mutex<Vec<u64>>,
    }

    impl FonteFalsa {
        fn com_banco(resultado: Result<Vec<i32>, FalhaPermissoes>) -> Self {
            Self {
                banco: Mutex::new(Some(resultado)),
                ..Self::default()
            }
        }

        fn trocar_banco(&self, resultado: Result<Vec<i32>, FalhaPermissoes>) {
            *self.banco.lock().expect("mutex do dublê") = Some(resultado);
        }

        fn cache_de(&self, tenant: Uuid, user_id: i32) -> Option<Vec<i32>> {
            self.cache
                .lock()
                .expect("mutex do dublê")
                .get(&(tenant, user_id))
                .cloned()
        }
    }

    impl FontePermissoes for FonteFalsa {
        async fn ler_cache(&self, t: Uuid, u: i32, _tp: &str) -> Option<Vec<i32>> {
            self.cache_de(t, u)
        }

        async fn consultar_banco(
            &self,
            _t: Uuid,
            _u: i32,
            _tp: &str,
        ) -> Result<Vec<i32>, FalhaPermissoes> {
            self.consultas_banco.fetch_add(1, Ordering::SeqCst);
            if !self.atraso_banco.is_zero() {
                tokio::time::sleep(self.atraso_banco).await;
            }
            self.banco
                .lock()
                .expect("mutex do dublê")
                .clone()
                .unwrap_or(Err(FalhaPermissoes::PayloadInvalido))
        }

        async fn gravar_cache(&self, t: Uuid, u: i32, p: &[i32], ttl_s: u64, _tp: &str) {
            self.gravacoes_cache.fetch_add(1, Ordering::SeqCst);
            self.ttls_gravados
                .lock()
                .expect("mutex do dublê")
                .push(ttl_s);
            self.cache
                .lock()
                .expect("mutex do dublê")
                .insert((t, u), p.to_vec());
        }
    }

    #[tokio::test]
    async fn falha_do_banco_nao_grava_cache_e_a_seguinte_se_recupera() {
        let fonte = FonteFalsa::com_banco(Err(FalhaPermissoes::Transporte(
            "Operação expirou (timeout)".into(),
        )));
        let resolvedor = Resolvedor::novo(Duration::from_secs(60));
        let tenant = Uuid::new_v4();

        // Fail-closed na requisição que falhou.
        assert!(resolvedor
            .resolver_com(&fonte, tenant, 7, "")
            .await
            .is_empty());
        // Nada foi gravado: nem no Redis…
        assert_eq!(fonte.gravacoes_cache.load(Ordering::SeqCst), 0);
        assert!(fonte.cache_de(tenant, 7).is_none());

        // …nem no moka: mesmo com janela de 60 s, a próxima chamada vai ao banco.
        fonte.trocar_banco(Ok(vec![3, 4]));
        assert_eq!(
            resolvedor.resolver_com(&fonte, tenant, 7, "").await,
            vec![3, 4]
        );
        assert_eq!(fonte.consultas_banco.load(Ordering::SeqCst), 2);
        assert_eq!(fonte.cache_de(tenant, 7), Some(vec![3, 4]));
    }

    #[tokio::test]
    async fn erro_do_servico_e_payload_invalido_tambem_nao_envenenam() {
        for falha in [
            FalhaPermissoes::Servico("DB_CONNECTION_FAILED".into()),
            FalhaPermissoes::PayloadInvalido,
        ] {
            let fonte = FonteFalsa::com_banco(Err(falha));
            let resolvedor = Resolvedor::novo(JANELA_COALESCENCIA);
            assert!(resolvedor
                .resolver_com(&fonte, Uuid::new_v4(), 1, "")
                .await
                .is_empty());
            assert_eq!(fonte.gravacoes_cache.load(Ordering::SeqCst), 0);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn chamadas_simultaneas_fazem_uma_unica_consulta() {
        const N: usize = 50;
        let fonte = Arc::new(FonteFalsa {
            atraso_banco: Duration::from_millis(100),
            ..FonteFalsa::com_banco(Ok(vec![1, 2]))
        });
        let resolvedor = Arc::new(Resolvedor::novo(JANELA_COALESCENCIA));
        let barreira = Arc::new(tokio::sync::Barrier::new(N));
        let tenant = Uuid::new_v4();

        let mut tarefas = tokio::task::JoinSet::new();
        for _ in 0..N {
            let (fonte, resolvedor, barreira) =
                (fonte.clone(), resolvedor.clone(), barreira.clone());
            tarefas.spawn(async move {
                barreira.wait().await;
                resolvedor.resolver_com(fonte.as_ref(), tenant, 9, "").await
            });
        }
        while let Some(resultado) = tarefas.join_next().await {
            assert_eq!(resultado.expect("tarefa do teste"), vec![1, 2]);
        }
        assert_eq!(fonte.consultas_banco.load(Ordering::SeqCst), 1);
        assert_eq!(fonte.gravacoes_cache.load(Ordering::SeqCst), 1);
        let ttls = fonte.ttls_gravados.lock().expect("mutex do dublê").clone();
        assert!(ttls.iter().all(|t| (27..=33).contains(t)), "TTLs: {ttls:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn falha_coalescida_e_fail_closed_para_todos_os_que_esperavam() {
        const N: usize = 20;
        let fonte = Arc::new(FonteFalsa {
            atraso_banco: Duration::from_millis(100),
            ..FonteFalsa::com_banco(Err(FalhaPermissoes::Transporte("timeout".into())))
        });
        let resolvedor = Arc::new(Resolvedor::novo(JANELA_COALESCENCIA));
        let barreira = Arc::new(tokio::sync::Barrier::new(N));
        let tenant = Uuid::new_v4();

        let mut tarefas = tokio::task::JoinSet::new();
        for _ in 0..N {
            let (fonte, resolvedor, barreira) =
                (fonte.clone(), resolvedor.clone(), barreira.clone());
            tarefas.spawn(async move {
                barreira.wait().await;
                resolvedor.resolver_com(fonte.as_ref(), tenant, 9, "").await
            });
        }
        while let Some(resultado) = tarefas.join_next().await {
            assert!(resultado.expect("tarefa do teste").is_empty());
        }
        assert_eq!(fonte.consultas_banco.load(Ordering::SeqCst), 1);
        assert_eq!(fonte.gravacoes_cache.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn hit_no_redis_nao_consulta_o_banco() {
        let fonte = FonteFalsa::com_banco(Ok(vec![99]));
        let tenant = Uuid::new_v4();
        fonte
            .cache
            .lock()
            .expect("mutex do dublê")
            .insert((tenant, 1), vec![5]);
        let resolvedor = Resolvedor::novo(JANELA_COALESCENCIA);
        assert_eq!(
            resolvedor.resolver_com(&fonte, tenant, 1, "").await,
            vec![5]
        );
        assert_eq!(fonte.consultas_banco.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn usuarios_diferentes_nao_compartilham_resolucao() {
        let fonte = FonteFalsa::com_banco(Ok(vec![1]));
        let resolvedor = Resolvedor::novo(Duration::from_secs(60));
        let tenant = Uuid::new_v4();
        resolvedor.resolver_com(&fonte, tenant, 1, "").await;
        resolvedor.resolver_com(&fonte, tenant, 2, "").await;
        resolvedor.resolver_com(&fonte, Uuid::new_v4(), 1, "").await;
        assert_eq!(fonte.consultas_banco.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn ttl_do_redis_fica_no_intervalo_com_jitter() {
        for _ in 0..500 {
            let ttl = ttl_redis_com_jitter();
            assert!((27..=33).contains(&ttl), "TTL fora do intervalo: {ttl}");
        }
    }

    #[test]
    fn falha_tem_codigo_estavel_para_o_log() {
        assert_eq!(
            FalhaPermissoes::Transporte("x".into()).codigo(),
            "TRANSPORT_FAILURE"
        );
        assert_eq!(
            FalhaPermissoes::Servico("DB_QUERY_FAILED".into()).codigo(),
            "DB_QUERY_FAILED"
        );
        assert_eq!(
            FalhaPermissoes::PayloadInvalido.codigo(),
            "PAYLOAD_INVALIDO"
        );
        assert!(FalhaPermissoes::PayloadInvalido
            .to_string()
            .contains("permissões"));
    }

    #[test]
    fn extrair_permissoes_le_array_de_inteiros() {
        let payload = serde_json::json!({ "permissions": [1, 2, 3] }).to_string();
        assert_eq!(extrair_permissoes(payload.as_bytes()), Some(vec![1, 2, 3]));
    }

    #[test]
    fn extrair_permissoes_retorna_none_para_payload_invalido() {
        assert_eq!(extrair_permissoes(b"not json"), None);
        assert_eq!(
            extrair_permissoes(serde_json::json!({}).to_string().as_bytes()),
            None
        );
        assert_eq!(
            extrair_permissoes(
                serde_json::json!({ "permissions": 5 })
                    .to_string()
                    .as_bytes()
            ),
            None
        );
    }
}
