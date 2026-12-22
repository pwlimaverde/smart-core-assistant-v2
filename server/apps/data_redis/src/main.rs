//! Serviço data_redis: provê RPC síncrono para cache de configurações, permissões e
//! tokens de autenticação. Aplica Ports & Adapters (ISP): os handlers dependem apenas
//! de traits por capacidade (cache, refresh token, blocklist, rate limiter); os
//! adapters concretos encapsulam o acesso ao Redis.

use contracts::{Envelope, MessageKind};
use redis::aio::ConnectionManager;
use uuid::Uuid;

mod adapters;
mod ports;

/// Monta um Envelope de Reply com o payload serializado.
fn ok_reply(env: &Envelope, method: &str, payload: serde_json::Value) -> Envelope {
    Envelope {
        kind: MessageKind::Reply as i32,
        method: method.to_string(),
        payload: serde_json::to_vec(&payload).unwrap_or_default(),
        error: None,
        ..env.clone()
    }
}

/// Monta um Envelope de erro a partir de um AppError, preservando o método de resposta.
fn erro(env: &Envelope, method: &str, app_err: error_core::AppError) -> Envelope {
    let err_env = app_err.to_error_envelope(&env.traceparent, "data_redis");
    Envelope {
        kind: MessageKind::Error as i32,
        method: method.to_string(),
        error: Some(err_env),
        ..env.clone()
    }
}

#[derive(Clone)]
struct AppState {
    cache: std::sync::Arc<dyn ports::CacheStore>,
    refresh_token: std::sync::Arc<dyn ports::RefreshTokenPort>,
    blocklist: std::sync::Arc<dyn ports::TokenBlocklist>,
    rate_limiter: std::sync::Arc<dyn ports::LoginRateLimiter>,
    rate_limiter_generico: std::sync::Arc<dyn ports::RateLimiter>,
    cartao_cnpj: std::sync::Arc<dyn ports::CartaoCnpjStore>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 1. Inicializa observabilidade
    observability::init_telemetry("data_redis", "production")
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    // Panic em task de background mata so a task: o processo segue vivo e a
    // funcionalidade some sem deixar rastro. O hook garante o registro estruturado.
    observability::instalar_hook_de_panic("data_redis");
    tracing::info!("Iniciando serviço data_redis...");

    // 2. Conecta ao Redis
    let redis_url =
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string());
    let redis_client = redis::Client::open(redis_url)?;
    let redis_conn = ConnectionManager::new(redis_client).await?;
    tracing::info!("Conexão com Redis estabelecida.");

    // 3. Injeta as ports (DIP): adapters concretos encapsulam o ConnectionManager.
    let cache: std::sync::Arc<dyn ports::CacheStore> =
        std::sync::Arc::new(adapters::RedisCacheStore::new(redis_conn.clone()));
    let refresh_token: std::sync::Arc<dyn ports::RefreshTokenPort> =
        std::sync::Arc::new(adapters::RedisRefreshTokenStore::new(redis_conn.clone()));
    let blocklist: std::sync::Arc<dyn ports::TokenBlocklist> =
        std::sync::Arc::new(adapters::RedisTokenBlocklist::new(redis_conn.clone()));
    let rate_limiter: std::sync::Arc<dyn ports::LoginRateLimiter> =
        std::sync::Arc::new(adapters::RedisLoginRateLimiter::new(redis_conn.clone()));
    let rate_limiter_generico: std::sync::Arc<dyn ports::RateLimiter> =
        std::sync::Arc::new(adapters::RedisRateLimiter::new(redis_conn.clone()));
    let cartao_cnpj: std::sync::Arc<dyn ports::CartaoCnpjStore> =
        std::sync::Arc::new(adapters::RedisCartaoCnpjStore::new(redis_conn.clone()));

    let state = AppState {
        cache,
        refresh_token,
        blocklist,
        rate_limiter,
        rate_limiter_generico,
        cartao_cnpj,
    };

    // 4. Inicia o Servidor RPC síncrono nos 3 protocolos
    let state_clone = state.clone();
    let state_for_get = state_clone.clone();
    let state_for_set = state_clone.clone();
    let state_for_store = state_clone.clone();
    let state_for_validate = state_clone.clone();
    let state_for_inspect = state_clone.clone();
    let state_for_revoke = state_clone.clone();
    let state_for_revoke_user = state_clone.clone();
    let state_for_block = state_clone.clone();
    let state_for_is_blocked = state_clone.clone();
    let state_for_login_attempt = state_clone.clone();
    let state_for_rate_limit_attempt = state_clone.clone();
    let state_for_obter_cnpj = state_clone.clone();
    let state_for_gravar_cnpj = state_clone;

    let server = transport::Server::from_env("DATA_REDIS")
        .route("GetCache", move |env| {
            let state = state_for_get.clone();
            Box::pin(async move { handler_get_cache(state.cache.as_ref(), env).await })
        })
        .route("SetCache", move |env| {
            let state = state_for_set.clone();
            Box::pin(async move { handler_set_cache(state.cache.as_ref(), env).await })
        })
        .route("StoreRefreshToken", move |env| {
            let state = state_for_store.clone();
            Box::pin(
                async move { handler_store_refresh_token(state.refresh_token.as_ref(), env).await },
            )
        })
        .route("InspectRefreshToken", move |env| {
            let state = state_for_inspect.clone();
            Box::pin(async move {
                handler_inspect_refresh_token(state.refresh_token.as_ref(), env).await
            })
        })
        .route("ValidateAndRotate", move |env| {
            let state = state_for_validate.clone();
            Box::pin(
                async move { handler_validate_and_rotate(state.refresh_token.as_ref(), env).await },
            )
        })
        .route("RevokeFamily", move |env| {
            let state = state_for_revoke.clone();
            Box::pin(async move { handler_revoke_family(state.refresh_token.as_ref(), env).await })
        })
        .route("RevokeUserSessions", move |env| {
            let state = state_for_revoke_user.clone();
            Box::pin(async move {
                handler_revoke_user_sessions(state.refresh_token.as_ref(), env).await
            })
        })
        .route("BlockToken", move |env| {
            let state = state_for_block.clone();
            Box::pin(async move { handler_block_token(state.blocklist.as_ref(), env).await })
        })
        .route("IsTokenBlocked", move |env| {
            let state = state_for_is_blocked.clone();
            Box::pin(async move { handler_is_token_blocked(state.blocklist.as_ref(), env).await })
        })
        .route("RegisterLoginAttempt", move |env| {
            let state = state_for_login_attempt.clone();
            Box::pin(async move {
                handler_register_login_attempt(state.rate_limiter.as_ref(), env).await
            })
        })
        .route("RegisterRateLimitAttempt", move |env| {
            let state = state_for_rate_limit_attempt.clone();
            Box::pin(async move {
                handler_register_rate_limit_attempt(state.rate_limiter_generico.as_ref(), env).await
            })
        })
        .route("ObterCartaoCnpj", move |env| {
            let state = state_for_obter_cnpj.clone();
            Box::pin(
                async move { handler_obter_cartao_cnpj(state.cartao_cnpj.as_ref(), env).await },
            )
        })
        .route("GravarCartaoCnpj", move |env| {
            let state = state_for_gravar_cnpj.clone();
            Box::pin(
                async move { handler_gravar_cartao_cnpj(state.cartao_cnpj.as_ref(), env).await },
            )
        });

    tracing::info!("Servidor RPC do data_redis configurado e pronto.");

    // O `docker stop` manda SIGTERM e espera; sem escutá-lo, o processo era morto
    // no braço ao fim do prazo de graça — junto com os spans e logs ainda não
    // exportados, que são justamente os do encerramento.
    tokio::select! {
        res = server.run() => {
            if let Err(e) = res {
                tracing::error!("Servidor RPC parou com erro crítico: {:?}", e);
            }
        }
        _ = observability::aguardar_sinal_de_parada() => {}
    }

    observability::shutdown_telemetry();
    Ok(())
}

async fn handler_get_cache(cache: &dyn ports::CacheStore, env: Envelope) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let user_id = payload_json
        .get("user_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let tenant_id = Uuid::parse_str(&env.tenant_id).unwrap_or_else(|_| Uuid::nil());

    match cache.get_flow_permissions(tenant_id, user_id).await {
        Ok(Some(val)) => ok_reply(
            &env,
            "GetCacheReply",
            serde_json::json!({ "permissions": val }),
        ),
        Ok(None) => erro(
            &env,
            "GetCacheReply",
            error_core::AppError::Cache("Chave não encontrada no cache".to_string()),
        ),
        Err(e) => erro(
            &env,
            "GetCacheReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

async fn handler_set_cache(cache: &dyn ports::CacheStore, env: Envelope) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let user_id = payload_json
        .get("user_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let permissions: Vec<i32> = payload_json
        .get("permissions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_i64().map(|y| y as i32))
                .collect()
        })
        .unwrap_or_default();
    let ttl = payload_json
        .get("ttl")
        .and_then(|v| v.as_u64())
        .unwrap_or(60);
    let tenant_id = Uuid::parse_str(&env.tenant_id).unwrap_or_else(|_| Uuid::nil());

    match cache
        .set_flow_permissions(tenant_id, user_id, permissions, ttl)
        .await
    {
        Ok(()) => ok_reply(
            &env,
            "SetCacheReply",
            serde_json::json!({ "status": "success" }),
        ),
        Err(e) => erro(
            &env,
            "SetCacheReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

async fn handler_store_refresh_token(
    store: &dyn ports::RefreshTokenPort,
    env: Envelope,
) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let token_hash = payload_json
        .get("token_hash")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let user_id = payload_json
        .get("user_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let tenant_id = Uuid::parse_str(&env.tenant_id).ok();
    let family_id = payload_json
        .get("family_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ttl = payload_json
        .get("ttl")
        .and_then(|v| v.as_u64())
        .unwrap_or(86400);

    match store
        .store(token_hash, user_id, tenant_id, family_id, ttl)
        .await
    {
        Ok(()) => ok_reply(
            &env,
            "StoreRefreshTokenReply",
            serde_json::json!({ "status": "success" }),
        ),
        Err(e) => erro(
            &env,
            "StoreRefreshTokenReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

/// Reuso de token rotacionado é falha de autenticação (possível roubo de sessão),
/// não um simples miss de cache. Mapeia para AppError::Auth com marcador estável
/// ("token_reuse_detected") para que a runtime_api audite o evento de segurança.
///
/// Token inexistente é sessão vencida, e Redis com problema é falha
/// passageira. Os dois saíam com o mesmo código (CACHE_KEY_NOT_FOUND), e no
/// log uma sessão vencida parecia defeito do cache.
fn erro_do_refresh(e: infrastructure_redis::RedisError) -> error_core::AppError {
    match e {
        infrastructure_redis::RedisError::TokenReuse => {
            error_core::AppError::Auth("token_reuse_detected".to_string())
        }
        infrastructure_redis::RedisError::NotFound => {
            error_core::AppError::Auth("refresh token expirado ou revogado".to_string())
        }
        infrastructure_redis::RedisError::Redis(e) => {
            error_core::AppError::Cache(format!("cache indisponível: {e}"))
        }
        outro => outro.into(),
    }
}

/// Lê o refresh token sem gastá-lo. O `application::auth::refresh` confirma o
/// usuário entre esta chamada e o `ValidateAndRotate`: uma falha do banco nesse
/// meio-tempo deixa o token intacto, e o cliente pode tentar de novo.
async fn handler_inspect_refresh_token(
    store: &dyn ports::RefreshTokenPort,
    env: Envelope,
) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let token_hash = payload_json
        .get("token_hash")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    match store.inspect(token_hash).await {
        Ok(reg) => ok_reply(
            &env,
            "InspectRefreshTokenReply",
            serde_json::to_value(&reg).unwrap_or_default(),
        ),
        Err(e) => erro(&env, "InspectRefreshTokenReply", erro_do_refresh(e)),
    }
}

async fn handler_validate_and_rotate(
    store: &dyn ports::RefreshTokenPort,
    env: Envelope,
) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let token_hash = payload_json
        .get("token_hash")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    match store.validate_and_rotate(token_hash).await {
        Ok(reg) => ok_reply(
            &env,
            "ValidateAndRotateReply",
            serde_json::to_value(&reg).unwrap_or_default(),
        ),
        Err(e) => erro(&env, "ValidateAndRotateReply", erro_do_refresh(e)),
    }
}

async fn handler_revoke_family(store: &dyn ports::RefreshTokenPort, env: Envelope) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let family_id = payload_json
        .get("family_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    match store.revoke_family(family_id).await {
        Ok(()) => ok_reply(
            &env,
            "RevokeFamilyReply",
            serde_json::json!({ "status": "success" }),
        ),
        Err(e) => erro(
            &env,
            "RevokeFamilyReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

/// N11 E8 — encerra todas as sessões de um usuário depois de uma troca de senha.
async fn handler_revoke_user_sessions(
    store: &dyn ports::RefreshTokenPort,
    env: Envelope,
) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let user_id = payload_json
        .get("user_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    if user_id <= 0 {
        return erro(
            &env,
            "RevokeUserSessionsReply",
            error_core::AppError::Validation("user_id ausente".to_string()),
        );
    }

    match store.revoke_user(user_id).await {
        Ok(familias) => ok_reply(
            &env,
            "RevokeUserSessionsReply",
            serde_json::json!({ "status": "success", "familias_revogadas": familias }),
        ),
        Err(e) => erro(
            &env,
            "RevokeUserSessionsReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

async fn handler_block_token(blocklist: &dyn ports::TokenBlocklist, env: Envelope) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let jti = payload_json
        .get("jti")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ttl = payload_json
        .get("ttl")
        .and_then(|v| v.as_u64())
        .unwrap_or(3600);

    match blocklist.block(jti, ttl).await {
        Ok(()) => ok_reply(
            &env,
            "BlockTokenReply",
            serde_json::json!({ "status": "success" }),
        ),
        Err(e) => erro(
            &env,
            "BlockTokenReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

async fn handler_is_token_blocked(
    blocklist: &dyn ports::TokenBlocklist,
    env: Envelope,
) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let jti = payload_json
        .get("jti")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    match blocklist.is_blocked(jti).await {
        Ok(blocked) => ok_reply(
            &env,
            "IsTokenBlockedReply",
            serde_json::json!({ "blocked": blocked }),
        ),
        Err(e) => erro(
            &env,
            "IsTokenBlockedReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

/// Registra uma tentativa de login (rate limiting, doc 09 §6.5) e devolve o total
/// acumulado na janela. Payload: `{ key_hash, window_s }` — `key_hash` é o hash do
/// identificador (nunca o e-mail em claro). Reply: `{ attempts }`.
async fn handler_register_login_attempt(
    rate_limiter: &dyn ports::LoginRateLimiter,
    env: Envelope,
) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let key_hash = payload_json
        .get("key_hash")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let window_s = payload_json
        .get("window_s")
        .and_then(|v| v.as_u64())
        .unwrap_or(60);

    if key_hash.is_empty() {
        return erro(
            &env,
            "RegisterLoginAttemptReply",
            error_core::AppError::Validation("key_hash é obrigatório".to_string()),
        );
    }

    match rate_limiter
        .register_login_attempt(key_hash, window_s)
        .await
    {
        Ok(attempts) => ok_reply(
            &env,
            "RegisterLoginAttemptReply",
            serde_json::json!({ "attempts": attempts }),
        ),
        Err(e) => erro(
            &env,
            "RegisterLoginAttemptReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

/// N4.4 — rate limiting amplo (recurso genérico, ex.: webhook por instância/tenant,
/// rotas quentes do `runtime_api`). Payload: `{ recurso, id, window_s }` — `id` deve
/// ser um identificador opaco. Reply: `{ attempts }`.
async fn handler_register_rate_limit_attempt(
    rate_limiter: &dyn ports::RateLimiter,
    env: Envelope,
) -> Envelope {
    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let recurso = payload_json
        .get("recurso")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let id = payload_json
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let window_s = payload_json
        .get("window_s")
        .and_then(|v| v.as_u64())
        .unwrap_or(60);

    if recurso.is_empty() || id.is_empty() {
        return erro(
            &env,
            "RegisterRateLimitAttemptReply",
            error_core::AppError::Validation("recurso e id são obrigatórios".to_string()),
        );
    }

    match rate_limiter.register_attempt(recurso, id, window_s).await {
        Ok(attempts) => ok_reply(
            &env,
            "RegisterRateLimitAttemptReply",
            serde_json::json!({ "attempts": attempts }),
        ),
        Err(e) => erro(
            &env,
            "RegisterRateLimitAttemptReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

/// C1 (plano 44) — o CNPJ do payload, se tiver o formato (14 caracteres
/// `0-9`/`A-Z`, já normalizado por quem chama). Recusar o resto impede que a
/// rota vire um cache genérico de chaves arbitrárias.
fn cnpj_do_payload(payload: &serde_json::Value) -> Option<&str> {
    payload.get("cnpj").and_then(|v| v.as_str()).filter(|c| {
        c.len() == 14
            && c.bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
    })
}

/// C1 — lê o resultado da consulta de CNPJ em cache. Reply: `{ valor }`, com
/// `null` em cache miss (miss não é erro: a borda consulta a fonte).
async fn handler_obter_cartao_cnpj(store: &dyn ports::CartaoCnpjStore, env: Envelope) -> Envelope {
    let payload: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let Some(cnpj) = cnpj_do_payload(&payload) else {
        return erro(
            &env,
            "ObterCartaoCnpjReply",
            error_core::AppError::Validation("cnpj inválido".to_string()),
        );
    };
    match store.obter(cnpj).await {
        Ok(valor) => ok_reply(
            &env,
            "ObterCartaoCnpjReply",
            serde_json::json!({ "valor": valor }),
        ),
        Err(e) => erro(
            &env,
            "ObterCartaoCnpjReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

/// C1 — grava o resultado da consulta de CNPJ. Payload: `{ cnpj, valor, ttl_s }`;
/// `valor` é texto (JSON opaco) de até 64 KB e o TTL vai de 1 s a 31 dias.
async fn handler_gravar_cartao_cnpj(store: &dyn ports::CartaoCnpjStore, env: Envelope) -> Envelope {
    const TTL_MAXIMO_S: u64 = 31 * 24 * 3600;
    let payload: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let cnpj = cnpj_do_payload(&payload);
    let valor = payload.get("valor").and_then(|v| v.as_str());
    let ttl = payload.get("ttl_s").and_then(|v| v.as_u64()).unwrap_or(0);
    let (Some(cnpj), Some(valor)) = (cnpj, valor) else {
        return erro(
            &env,
            "GravarCartaoCnpjReply",
            error_core::AppError::Validation("cnpj e valor são obrigatórios".to_string()),
        );
    };
    if valor.len() > infrastructure_redis::TAMANHO_MAXIMO_CARTAO_CNPJ
        || !(1..=TTL_MAXIMO_S).contains(&ttl)
    {
        return erro(
            &env,
            "GravarCartaoCnpjReply",
            error_core::AppError::Validation("valor ou ttl fora do limite".to_string()),
        );
    }
    match store.gravar(cnpj, valor, ttl).await {
        Ok(()) => ok_reply(
            &env,
            "GravarCartaoCnpjReply",
            serde_json::json!({ "status": "success" }),
        ),
        Err(e) => erro(
            &env,
            "GravarCartaoCnpjReply",
            error_core::AppError::Cache(e.to_string()),
        ),
    }
}

/// Testes unitários dos handlers via ports `mockall` (SEM Redis). Rodam no caminho
/// rápido `--bins` sem túnel. A cobertura de Redis real vive nos testes de integração
/// de `crates/infrastructure_redis/`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{
        MockCacheStore, MockCartaoCnpjStore, MockLoginRateLimiter, MockRateLimiter,
        MockRefreshTokenPort, MockTokenBlocklist,
    };
    use infrastructure_redis::{RedisError, RegistroRefresh};

    /// Helper: monta um Envelope mínimo com método e payload arbitrários.
    fn envelope_com_payload(method: &str, payload: serde_json::Value) -> Envelope {
        Envelope {
            kind: MessageKind::Request as i32,
            method: method.to_string(),
            tenant_id: uuid::Uuid::nil().to_string(),
            traceparent: "00-trace-span-01".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        }
    }

    /// HAPPY PATH: cache hit devolve as permissões.
    #[tokio::test]
    async fn get_cache_returns_permissions_on_hit() {
        // Arrange
        let mut cache = MockCacheStore::new();
        cache
            .expect_get_flow_permissions()
            .times(1)
            .returning(|_, _| Ok(Some(vec![1, 2, 3])));
        let env = envelope_com_payload("GetCache", serde_json::json!({ "user_id": 1 }));

        // Act
        let resp = handler_get_cache(&cache, env).await;

        // Assert
        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["permissions"].as_array().unwrap().len(), 3);
    }

    /// FAIL-CLOSED: cache miss vira erro (chave não encontrada).
    #[tokio::test]
    async fn get_cache_miss_returns_error() {
        // Arrange
        let mut cache = MockCacheStore::new();
        cache
            .expect_get_flow_permissions()
            .times(1)
            .returning(|_, _| Ok(None));
        let env = envelope_com_payload("GetCache", serde_json::json!({ "user_id": 1 }));

        // Act
        let resp = handler_get_cache(&cache, env).await;

        // Assert
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some(), "deveria ter envelope de erro");
    }

    /// FAIL-CLOSED: reuso de token detectado vira erro de AUTENTICAÇÃO com marcador
    /// estável `token_reuse_detected`, não um erro de cache.
    #[tokio::test]
    async fn validate_and_rotate_maps_token_reuse_to_auth_error() {
        // Arrange: a port reporta reuso de token (família comprometida).
        let mut store = MockRefreshTokenPort::new();
        store
            .expect_validate_and_rotate()
            .times(1)
            .returning(|_| Err(RedisError::TokenReuse));
        let env = envelope_com_payload(
            "ValidateAndRotate",
            serde_json::json!({ "token_hash": "h" }),
        );

        // Act
        let resp = handler_validate_and_rotate(&store, env).await;

        // Assert: erro de AUTENTICAÇÃO com marcador estável, não erro de cache.
        assert_eq!(resp.kind, MessageKind::Error as i32);
        let err = resp.error.expect("deveria ter erro");
        assert!(
            err.message.contains("token_reuse_detected"),
            "esperava marcador de reuso, veio: {err:?}"
        );
    }

    /// Refresh vencido é falha de autenticação, não erro de cache.
    #[tokio::test]
    async fn validate_and_rotate_token_inexistente_vira_sessao_expirada() {
        let mut store = MockRefreshTokenPort::new();
        store
            .expect_validate_and_rotate()
            .times(1)
            .returning(|_| Err(RedisError::NotFound));
        let env = envelope_com_payload(
            "ValidateAndRotate",
            serde_json::json!({ "token_hash": "h" }),
        );

        let resp = handler_validate_and_rotate(&store, env).await;

        let err = resp.error.expect("deveria ter erro");
        assert_eq!(err.code, "AUTH_EXPIRED_TOKEN");
    }

    /// Redis com problema não pode parecer sessão vencida: o primeiro pede ação
    /// na infraestrutura, a segunda é rotina.
    #[tokio::test]
    async fn validate_and_rotate_falha_do_redis_vira_cache_indisponivel() {
        let mut store = MockRefreshTokenPort::new();
        store.expect_validate_and_rotate().times(1).returning(|_| {
            Err(RedisError::Redis(redis::RedisError::from((
                redis::ErrorKind::BusyLoadingError,
                "Redis is loading the dataset in memory",
            ))))
        });
        let env = envelope_com_payload(
            "ValidateAndRotate",
            serde_json::json!({ "token_hash": "h" }),
        );

        let resp = handler_validate_and_rotate(&store, env).await;

        let err = resp.error.expect("deveria ter erro");
        assert_eq!(err.code, "CACHE_UNAVAILABLE");
    }

    /// Inspecionar devolve o registro e NÃO chama a rotação.
    #[tokio::test]
    async fn inspect_devolve_o_registro_sem_rotacionar() {
        let mut store = MockRefreshTokenPort::new();
        store.expect_validate_and_rotate().never();
        store.expect_inspect().times(1).returning(|_| {
            Ok(RegistroRefresh {
                user_id: 42,
                tenant_id: None,
                family_id: "fam".to_string(),
                rotacionado: false,
            })
        });
        let env = envelope_com_payload(
            "InspectRefreshToken",
            serde_json::json!({ "token_hash": "h" }),
        );

        let resp = handler_inspect_refresh_token(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["user_id"].as_i64().unwrap(), 42);
    }

    /// O marcador de reuso sai igual na inspeção: é ele que gera a auditoria.
    #[tokio::test]
    async fn inspect_de_token_gastado_sai_com_o_marcador_de_reuso() {
        let mut store = MockRefreshTokenPort::new();
        store
            .expect_inspect()
            .times(1)
            .returning(|_| Err(RedisError::TokenReuse));
        let env = envelope_com_payload(
            "InspectRefreshToken",
            serde_json::json!({ "token_hash": "h" }),
        );

        let resp = handler_inspect_refresh_token(&store, env).await;

        let err = resp.error.expect("deveria ter erro");
        assert!(err.message.contains("token_reuse_detected"), "{err:?}");
    }

    /// HAPPY PATH: validate_and_rotate devolve o registro do token rotacionado.
    #[tokio::test]
    async fn validate_and_rotate_returns_registro_on_success() {
        // Arrange
        let mut store = MockRefreshTokenPort::new();
        store.expect_validate_and_rotate().times(1).returning(|_| {
            Ok(RegistroRefresh {
                user_id: 42,
                tenant_id: None,
                family_id: "fam".to_string(),
                rotacionado: false,
            })
        });
        let env = envelope_com_payload(
            "ValidateAndRotate",
            serde_json::json!({ "token_hash": "h" }),
        );

        // Act
        let resp = handler_validate_and_rotate(&store, env).await;

        // Assert
        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["user_id"].as_i64().unwrap(), 42);
    }

    /// HAPPY PATH: is_token_blocked devolve o booleano de bloqueio.
    #[tokio::test]
    async fn is_token_blocked_returns_flag() {
        // Arrange
        let mut blocklist = MockTokenBlocklist::new();
        blocklist
            .expect_is_blocked()
            .times(1)
            .returning(|_| Ok(true));
        let env = envelope_com_payload("IsTokenBlocked", serde_json::json!({ "jti": "j" }));

        // Act
        let resp = handler_is_token_blocked(&blocklist, env).await;

        // Assert
        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert!(body["blocked"].as_bool().unwrap());
    }

    /// FAIL-CLOSED: register_login_attempt sem key_hash é rejeitado sem tocar a port.
    #[tokio::test]
    async fn register_login_attempt_rejects_empty_key() {
        // Arrange
        let mut rate_limiter = MockLoginRateLimiter::new();
        rate_limiter.expect_register_login_attempt().never();
        let env = envelope_com_payload(
            "RegisterLoginAttempt",
            serde_json::json!({ "window_s": 60 }),
        );

        // Act
        let resp = handler_register_login_attempt(&rate_limiter, env).await;

        // Assert
        assert_eq!(resp.kind, MessageKind::Error as i32);
        let err = resp.error.expect("deveria ter envelope de erro");
        assert_eq!(err.code, "VALIDATION_FAILED", "veio: {err:?}");
    }

    /// HAPPY PATH: register_login_attempt devolve o total acumulado.
    #[tokio::test]
    async fn register_login_attempt_returns_count() {
        // Arrange
        let mut rate_limiter = MockLoginRateLimiter::new();
        rate_limiter
            .expect_register_login_attempt()
            .times(1)
            .returning(|_, _| Ok(3));
        let env = envelope_com_payload(
            "RegisterLoginAttempt",
            serde_json::json!({ "key_hash": "h", "window_s": 60 }),
        );

        // Act
        let resp = handler_register_login_attempt(&rate_limiter, env).await;

        // Assert
        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["attempts"].as_u64().unwrap(), 3);
    }

    // -- ok_reply / erro (helpers puros) ------------------------------------

    #[test]
    fn ok_reply_preenche_kind_reply_e_preserva_contexto_do_envelope() {
        let env = envelope_com_payload("GetCache", serde_json::json!({}));
        let resp = ok_reply(&env, "GetCacheReply", serde_json::json!({ "ok": true }));

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        assert_eq!(resp.method, "GetCacheReply");
        assert_eq!(resp.tenant_id, env.tenant_id);
        assert_eq!(resp.traceparent, env.traceparent);
        assert!(resp.error.is_none());
    }

    #[test]
    fn erro_preenche_kind_error_com_envelope_de_erro() {
        let env = envelope_com_payload("GetCache", serde_json::json!({}));
        let resp = erro(
            &env,
            "GetCacheReply",
            error_core::AppError::Cache("indisponível".to_string()),
        );

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "GetCacheReply");
        assert!(resp.error.is_some());
    }

    // -- handler_get_cache: erro de infraestrutura (não miss) ---------------

    #[tokio::test]
    async fn get_cache_infra_error_returns_error_envelope() {
        let mut cache = MockCacheStore::new();
        cache
            .expect_get_flow_permissions()
            .times(1)
            .returning(|_, _| Err(RedisError::ConfigError("sem conexão".to_string())));
        let env = envelope_com_payload("GetCache", serde_json::json!({ "user_id": 1 }));

        let resp = handler_get_cache(&cache, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some());
    }

    // -- handler_set_cache ----------------------------------------------------

    #[tokio::test]
    async fn set_cache_success_returns_status_ok() {
        let mut cache = MockCacheStore::new();
        cache
            .expect_set_flow_permissions()
            .times(1)
            .returning(|_, _, _, _| Ok(()));
        let env = envelope_com_payload(
            "SetCache",
            serde_json::json!({ "user_id": 1, "permissions": [1, 2], "ttl": 30 }),
        );

        let resp = handler_set_cache(&cache, env).await;

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["status"], "success");
    }

    #[tokio::test]
    async fn set_cache_infra_error_returns_error_envelope() {
        let mut cache = MockCacheStore::new();
        cache
            .expect_set_flow_permissions()
            .times(1)
            .returning(|_, _, _, _| Err(RedisError::NotFound));
        let env = envelope_com_payload("SetCache", serde_json::json!({ "user_id": 1 }));

        let resp = handler_set_cache(&cache, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some());
    }

    // -- handler_store_refresh_token ------------------------------------------

    #[tokio::test]
    async fn store_refresh_token_success_returns_status_ok() {
        let mut store = MockRefreshTokenPort::new();
        store
            .expect_store()
            .times(1)
            .returning(|_, _, _, _, _| Ok(()));
        let env = envelope_com_payload(
            "StoreRefreshToken",
            serde_json::json!({ "token_hash": "h", "user_id": 1, "family_id": "f", "ttl": 100 }),
        );

        let resp = handler_store_refresh_token(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["status"], "success");
    }

    #[tokio::test]
    async fn store_refresh_token_infra_error_returns_error_envelope() {
        let mut store = MockRefreshTokenPort::new();
        store
            .expect_store()
            .times(1)
            .returning(|_, _, _, _, _| Err(RedisError::ConfigError("falha".to_string())));
        let env = envelope_com_payload("StoreRefreshToken", serde_json::json!({}));

        let resp = handler_store_refresh_token(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some());
    }

    // -- handler_revoke_family -------------------------------------------------

    #[tokio::test]
    async fn revoke_family_success_returns_status_ok() {
        let mut store = MockRefreshTokenPort::new();
        store.expect_revoke_family().times(1).returning(|_| Ok(()));
        let env = envelope_com_payload("RevokeFamily", serde_json::json!({ "family_id": "f" }));

        let resp = handler_revoke_family(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["status"], "success");
    }

    #[tokio::test]
    async fn revoke_family_infra_error_returns_error_envelope() {
        let mut store = MockRefreshTokenPort::new();
        store
            .expect_revoke_family()
            .times(1)
            .returning(|_| Err(RedisError::NotFound));
        let env = envelope_com_payload("RevokeFamily", serde_json::json!({ "family_id": "f" }));

        let resp = handler_revoke_family(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some());
    }

    // -- handler_revoke_user_sessions -----------------------------------------

    #[tokio::test]
    async fn revoke_user_sessions_devolve_quantas_familias_cairam() {
        let mut store = MockRefreshTokenPort::new();
        store
            .expect_revoke_user()
            .withf(|uid| *uid == 42)
            .times(1)
            .returning(|_| Ok(3));
        let env = envelope_com_payload("RevokeUserSessions", serde_json::json!({ "user_id": 42 }));

        let resp = handler_revoke_user_sessions(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["familias_revogadas"], 3);
    }

    #[tokio::test]
    async fn revoke_user_sessions_sem_user_id_nem_chega_ao_redis() {
        // `user_id` 0 revogaria o conjunto de um usuário que não existe — e
        // mascararia um chamador quebrado como sucesso.
        let mut store = MockRefreshTokenPort::new();
        store.expect_revoke_user().never();
        let env = envelope_com_payload("RevokeUserSessions", serde_json::json!({}));

        let resp = handler_revoke_user_sessions(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
    }

    #[tokio::test]
    async fn revoke_user_sessions_falha_do_redis_vira_erro() {
        let mut store = MockRefreshTokenPort::new();
        store
            .expect_revoke_user()
            .times(1)
            .returning(|_| Err(RedisError::NotFound));
        let env = envelope_com_payload("RevokeUserSessions", serde_json::json!({ "user_id": 7 }));

        let resp = handler_revoke_user_sessions(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
    }

    // -- handler_block_token / handler_is_token_blocked ------------------------

    #[tokio::test]
    async fn block_token_success_returns_status_ok() {
        let mut blocklist = MockTokenBlocklist::new();
        blocklist.expect_block().times(1).returning(|_, _| Ok(()));
        let env = envelope_com_payload("BlockToken", serde_json::json!({ "jti": "j", "ttl": 60 }));

        let resp = handler_block_token(&blocklist, env).await;

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["status"], "success");
    }

    #[tokio::test]
    async fn block_token_infra_error_returns_error_envelope() {
        let mut blocklist = MockTokenBlocklist::new();
        blocklist
            .expect_block()
            .times(1)
            .returning(|_, _| Err(RedisError::ConfigError("falha".to_string())));
        let env = envelope_com_payload("BlockToken", serde_json::json!({ "jti": "j" }));

        let resp = handler_block_token(&blocklist, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some());
    }

    #[tokio::test]
    async fn is_token_blocked_infra_error_returns_error_envelope() {
        let mut blocklist = MockTokenBlocklist::new();
        blocklist
            .expect_is_blocked()
            .times(1)
            .returning(|_| Err(RedisError::NotFound));
        let env = envelope_com_payload("IsTokenBlocked", serde_json::json!({ "jti": "j" }));

        let resp = handler_is_token_blocked(&blocklist, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some());
    }

    // -- handler_register_rate_limit_attempt (N4.4) -----------------------------

    #[tokio::test]
    async fn register_rate_limit_attempt_rejects_recurso_vazio_sem_tocar_a_port() {
        let mut rate_limiter = MockRateLimiter::new();
        rate_limiter.expect_register_attempt().never();
        let env = envelope_com_payload(
            "RegisterRateLimitAttempt",
            serde_json::json!({ "id": "algum-id", "window_s": 60 }),
        );

        let resp = handler_register_rate_limit_attempt(&rate_limiter, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        let err = resp.error.expect("deveria ter envelope de erro");
        assert_eq!(err.code, "VALIDATION_FAILED", "veio: {err:?}");
    }

    #[tokio::test]
    async fn register_rate_limit_attempt_rejects_id_vazio_sem_tocar_a_port() {
        let mut rate_limiter = MockRateLimiter::new();
        rate_limiter.expect_register_attempt().never();
        let env = envelope_com_payload(
            "RegisterRateLimitAttempt",
            serde_json::json!({ "recurso": "webhook", "window_s": 60 }),
        );

        let resp = handler_register_rate_limit_attempt(&rate_limiter, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some());
    }

    #[tokio::test]
    async fn register_rate_limit_attempt_returns_count_on_success() {
        let mut rate_limiter = MockRateLimiter::new();
        rate_limiter
            .expect_register_attempt()
            .times(1)
            .returning(|_, _, _| Ok(5));
        let env = envelope_com_payload(
            "RegisterRateLimitAttempt",
            serde_json::json!({ "recurso": "webhook", "id": "inst-1", "window_s": 60 }),
        );

        let resp = handler_register_rate_limit_attempt(&rate_limiter, env).await;

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["attempts"].as_u64().unwrap(), 5);
    }

    #[tokio::test]
    async fn register_rate_limit_attempt_infra_error_returns_error_envelope() {
        let mut rate_limiter = MockRateLimiter::new();
        rate_limiter
            .expect_register_attempt()
            .times(1)
            .returning(|_, _, _| Err(RedisError::ConfigError("falha".to_string())));
        let env = envelope_com_payload(
            "RegisterRateLimitAttempt",
            serde_json::json!({ "recurso": "webhook", "id": "inst-1", "window_s": 60 }),
        );

        let resp = handler_register_rate_limit_attempt(&rate_limiter, env).await;

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert!(resp.error.is_some());
    }

    /// C1 — cache miss do cartão CNPJ é resposta com `valor: null`, não erro.
    #[tokio::test]
    async fn obter_cartao_cnpj_miss_responde_nulo() {
        let mut store = MockCartaoCnpjStore::new();
        store
            .expect_obter()
            .withf(|c| c == "00000000000191")
            .times(1)
            .returning(|_| Ok(None));
        let env = envelope_com_payload(
            "ObterCartaoCnpj",
            serde_json::json!({ "cnpj": "00000000000191" }),
        );

        let resp = handler_obter_cartao_cnpj(&store, env).await;

        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert!(body["valor"].is_null());
    }

    /// C1 — cache hit devolve o JSON gravado, como texto.
    #[tokio::test]
    async fn obter_cartao_cnpj_hit_devolve_o_texto() {
        let mut store = MockCartaoCnpjStore::new();
        store
            .expect_obter()
            .returning(|_| Ok(Some(r#"{"encontrado":true}"#.to_string())));
        let env = envelope_com_payload(
            "ObterCartaoCnpj",
            serde_json::json!({ "cnpj": "00000000E08G12" }),
        );

        let resp = handler_obter_cartao_cnpj(&store, env).await;

        let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(body["valor"], r#"{"encontrado":true}"#);
    }

    /// C1 — chave fora do formato de CNPJ é recusada antes do Redis: a rota
    /// não vira cache genérico.
    #[tokio::test]
    async fn cartao_cnpj_recusa_chave_fora_do_formato() {
        let mut store = MockCartaoCnpjStore::new();
        store.expect_obter().times(0);
        store.expect_gravar().times(0);
        for cnpj in [
            "",
            "123",
            "00.000.000/0001-91",
            "tenant:x:flow_permissions:1",
            "00000000e08g12",
        ] {
            let env = envelope_com_payload("ObterCartaoCnpj", serde_json::json!({ "cnpj": cnpj }));
            assert_eq!(
                handler_obter_cartao_cnpj(&store, env).await.kind,
                MessageKind::Error as i32,
                "{cnpj}"
            );
        }
        let env = envelope_com_payload(
            "GravarCartaoCnpj",
            serde_json::json!({ "cnpj": "123", "valor": "{}", "ttl_s": 60 }),
        );
        assert_eq!(
            handler_gravar_cartao_cnpj(&store, env).await.kind,
            MessageKind::Error as i32
        );
    }

    /// C1 — grava com o TTL pedido; TTL zero, acima de 31 dias ou valor grande
    /// demais são recusados.
    #[tokio::test]
    async fn gravar_cartao_cnpj_valida_ttl_e_tamanho() {
        let mut store = MockCartaoCnpjStore::new();
        store
            .expect_gravar()
            .withf(|c, v, t| c == "00000000000191" && v == "{}" && *t == 2_592_000)
            .times(1)
            .returning(|_, _, _| Ok(()));
        let ok = envelope_com_payload(
            "GravarCartaoCnpj",
            serde_json::json!({ "cnpj": "00000000000191", "valor": "{}", "ttl_s": 2_592_000 }),
        );
        assert_eq!(
            handler_gravar_cartao_cnpj(&store, ok).await.kind,
            MessageKind::Reply as i32
        );

        let grande = "x".repeat(infrastructure_redis::TAMANHO_MAXIMO_CARTAO_CNPJ + 1);
        for payload in [
            serde_json::json!({ "cnpj": "00000000000191", "valor": "{}", "ttl_s": 0 }),
            serde_json::json!({ "cnpj": "00000000000191", "valor": "{}", "ttl_s": 40 * 24 * 3600 }),
            serde_json::json!({ "cnpj": "00000000000191", "valor": grande, "ttl_s": 60 }),
            serde_json::json!({ "cnpj": "00000000000191", "ttl_s": 60 }),
        ] {
            let env = envelope_com_payload("GravarCartaoCnpj", payload);
            assert_eq!(
                handler_gravar_cartao_cnpj(&store, env).await.kind,
                MessageKind::Error as i32
            );
        }
    }
}
