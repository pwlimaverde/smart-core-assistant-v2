//! Operações que atravessam tenants, com a role de runtime de verdade.
//!
//! A dev e a prod rodaram com `DATABASE_URL` apontando para um superusuário, que
//! ignora a RLS: consultas globais feitas no pool de runtime funcionavam por
//! acaso. Estes testes usam a mesma separação do serviço (`DATABASE_URL` com a
//! role restrita, `DATABASE_ADMIN_URL` com BYPASSRLS) e quebram se uma delas
//! voltar para o pool errado.

use redis::aio::ConnectionManager;
use sqlx::PgPool;
use uuid::Uuid;

use super::{PgAuthStore, PgOperacionalStore, PgTenantStore};
use crate::outbox_relay::{OutboxStore, PgOutboxStore};
use crate::ports::{AuthStore, OperacionalStore, TenantStore};

struct Banco {
    runtime: PgPool,
    admin: PgPool,
}

async fn banco() -> Banco {
    test_support::ensure_tunnel();
    let url = |nome: &str| std::env::var(nome).unwrap_or_else(|_| panic!("{nome} ausente"));
    let admin = PgPool::connect(&url("DATABASE_ADMIN_URL"))
        .await
        .expect("pool administrativo");
    infrastructure_postgres::inicializar_banco_dados(&admin)
        .await
        .expect("migrations");
    let runtime = PgPool::connect(&url("DATABASE_URL"))
        .await
        .expect("pool de runtime");
    let ignora_rls: bool = sqlx::query_scalar(
        "SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_one(&runtime)
    .await
    .expect("atributos da role");
    assert!(!ignora_rls, "DATABASE_URL precisa ser a role restrita");
    sqlx::query(
        "INSERT INTO auth_user (id, username, email, is_active, is_staff, is_superuser) \
         VALUES (1, 'test_admin', 'test@test.com', true, false, false) \
         ON CONFLICT (id) DO NOTHING",
    )
    .execute(&admin)
    .await
    .expect("dono do tenant");
    Banco { runtime, admin }
}

async fn redis_de_teste() -> ConnectionManager {
    let url = std::env::var("REDIS_BUS_URL")
        .or_else(|_| std::env::var("REDIS_URL"))
        .expect("REDIS_BUS_URL ausente");
    ConnectionManager::new(redis::Client::open(url).expect("cliente redis"))
        .await
        .expect("redis de teste")
}

fn loja(b: &Banco) -> PgTenantStore {
    PgTenantStore::new(b.runtime.clone(), Some(b.admin.clone()))
}

async fn novo_tenant(b: &Banco) -> Uuid {
    let slug = format!("rls-{}", Uuid::new_v4());
    loja(b)
        .criar("Role restrita", &slug, None, None)
        .await
        .expect("criar tenant")
        .id
}

async fn apagar_tenant(b: &Banco, id: Uuid) {
    sqlx::query("DELETE FROM tenants_tenant WHERE id = $1")
        .bind(id)
        .execute(&b.admin)
        .await
        .expect("limpeza do tenant");
}

#[tokio::test]
async fn cadastro_do_tenant_funciona_com_a_role_restrita() {
    let b = banco().await;
    let id = novo_tenant(&b).await;
    let store = loja(&b);
    let slug = format!("rls-novo-{}", Uuid::new_v4());

    assert!(store
        .atualizar_cadastro(id, "Nome novo", &slug, 1, "a@exemplo.com", None)
        .await
        .expect("atualizar"));
    assert!(store.definir_ativo(id, false).await.expect("desativar"));
    assert!(store
        .gerar_access_code(id, "codigo-de-teste")
        .await
        .expect("código"));

    let lido = store
        .buscar_por_id(id)
        .await
        .expect("buscar")
        .expect("o tenant tem de aparecer");
    assert_eq!(lido.name, "Nome novo");
    assert!(!lido.active);
    assert_eq!(lido.access_code.as_deref(), Some("codigo-de-teste"));

    assert!(store
        .atualizar_progresso_onboarding(id, 4, true)
        .await
        .expect("progresso"));
    let progresso = store
        .obter_progresso_onboarding(id)
        .await
        .expect("ler progresso")
        .expect("tenant existente devolve progresso");
    assert!(progresso.concluido);

    let todos = store.listar_todos().await.expect("listar");
    assert!(todos.iter().any(|t| t.id == id));

    apagar_tenant(&b, id).await;
}

#[tokio::test]
async fn login_e_convite_acham_o_vinculo_antes_de_haver_tenant_na_sessao() {
    let b = banco().await;
    let id = novo_tenant(&b).await;
    let sufixo = Uuid::new_v4();
    // Id explícito e alto: as fixtures gravam o usuário 1 sem avançar a sequência,
    // e o id gerado colidiria com ele num banco recém-criado.
    let user_id = 1_000_000_000 + (sufixo.as_u128() % 1_000_000_000) as i32;
    sqlx::query(
        "INSERT INTO auth_user (id, username, email, password_hash, is_superuser) \
         VALUES ($1, $2, $3, '', false)",
    )
    .bind(user_id)
    .bind(format!("rls-{sufixo}"))
    .bind(format!("rls-{sufixo}@exemplo.com"))
    .execute(&b.admin)
    .await
    .expect("usuário");
    loja(&b)
        .criar_primeiro_admin(id, user_id, serde_json::json!(["tenant:admin"]))
        .await
        .expect("vínculo");

    let vinculo = PgAuthStore::new(b.runtime.clone(), Some(b.admin.clone()))
        .buscar_tenant_user(user_id)
        .await
        .expect("buscar vínculo")
        .expect("sem o vínculo ninguém entra");
    assert_eq!(vinculo.tenant_id, id);

    let token = format!("token-{sufixo}");
    sqlx::query(
        "INSERT INTO tenants_tenantinvite \
             (tenant_id, email, name, role, token, expires_at) \
         VALUES ($1, 'convite@exemplo.com', 'Convite', 'agent', $2, NOW() + INTERVAL '1 day')",
    )
    .bind(id)
    .bind(&token)
    .execute(&b.admin)
    .await
    .expect("convite");
    let convite = loja(&b)
        .buscar_convite_por_token(&token)
        .await
        .expect("buscar convite")
        .expect("o convite tem de aparecer");
    assert_eq!(convite.tenant_id, id);

    apagar_tenant(&b, id).await;
    sqlx::query("DELETE FROM auth_user WHERE id = $1")
        .bind(user_id)
        .execute(&b.admin)
        .await
        .expect("limpeza do usuário");
}

#[tokio::test]
async fn a_fila_da_outbox_so_aparece_no_pool_global() {
    let b = banco().await;
    let id = novo_tenant(&b).await;
    let evento: Uuid = sqlx::query_scalar(
        "INSERT INTO outbox (tenant_id, event_type, payload) \
         VALUES ($1, 'rls.teste', '{}'::bytea) RETURNING id",
    )
    .bind(id)
    .fetch_one(&b.admin)
    .await
    .expect("evento");
    let redis = redis_de_teste().await;

    let restrito = PgOutboxStore::new(b.runtime.clone(), redis.clone());
    assert!(restrito
        .fetch_pending(100_000)
        .await
        .expect("fila")
        .is_empty());

    let global = PgOutboxStore::new(b.admin.clone(), redis);
    let achou = |fila: Vec<crate::outbox_relay::OutboxEvent>| fila.iter().any(|e| e.id == evento);
    assert!(achou(global.fetch_pending(100_000).await.expect("fila")));
    global.mark_published(&[evento]).await.expect("marcar");
    assert!(!achou(global.fetch_pending(100_000).await.expect("fila")));

    apagar_tenant(&b, id).await;
}

#[tokio::test]
async fn telas_do_superusuario_enxergam_todos_os_tenants() {
    let b = banco().await;
    let id = novo_tenant(&b).await;
    let conn = redis_de_teste().await;
    let cipher = std::sync::Arc::new(
        infrastructure_postgres::crypto::CipherManager::new_from_env().expect("chave"),
    );
    let cache = std::sync::Arc::new(infrastructure_postgres::TenantConfigCache::new(
        b.runtime.clone(),
        cipher.clone(),
    ));
    let store = PgOperacionalStore::new(
        b.runtime.clone(),
        cipher,
        cache,
        conn.clone(),
        conn,
        Some(b.admin.clone()),
    );
    let chave = format!("rls_{}", Uuid::new_v4().simple());
    sqlx::query("INSERT INTO feature_flags (key, description) VALUES ($1, '')")
        .bind(&chave)
        .execute(&b.admin)
        .await
        .expect("flag");
    sqlx::query(
        "INSERT INTO audit_log (tenant_id, level, service, event, message, context) \
         VALUES (NULL, 'INFO', 'teste', $1, '', '{}'::jsonb)",
    )
    .bind(&chave)
    .execute(&b.admin)
    .await
    .expect("auditoria global");

    store
        .set_feature_flag_override(&chave, id, true, false)
        .await
        .expect("gravar exceção");
    let excecoes = |flags: Vec<serde_json::Value>| {
        flags
            .into_iter()
            .find(|f| f["key"] == chave.as_str())
            .and_then(|f| f["overrides"].as_array().map(Vec::len))
    };
    assert_eq!(
        excecoes(store.listar_feature_flags().await.expect("flags")),
        Some(1)
    );
    store
        .set_feature_flag_override(&chave, id, true, true)
        .await
        .expect("remover exceção");
    assert_eq!(
        excecoes(store.listar_feature_flags().await.expect("flags")),
        Some(0)
    );

    let (_, total) = store
        .query_audit_log(
            infrastructure_postgres::auditoria::audit_log::FiltroAuditoria {
                evento: chave.clone(),
                limit: 10,
                ..Default::default()
            },
        )
        .await
        .expect("auditoria");
    assert_eq!(total, 1);

    let painel = store.dashboard_summary().await.expect("painel");
    assert!(painel["total_tenants"].as_i64().unwrap_or(0) >= 1);

    sqlx::query("DELETE FROM audit_log WHERE event = $1")
        .bind(&chave)
        .execute(&b.admin)
        .await
        .expect("limpeza da auditoria");
    sqlx::query("DELETE FROM feature_flags WHERE key = $1")
        .bind(&chave)
        .execute(&b.admin)
        .await
        .expect("limpeza da flag");
    apagar_tenant(&b, id).await;
}
