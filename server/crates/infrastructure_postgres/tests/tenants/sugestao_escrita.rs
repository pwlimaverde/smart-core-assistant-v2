//! Sugestão de escrita (plano 46): cascata do modo, isolamento e limpeza das
//! preferências contra o banco.

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::{
    atendimentos::atendimentos::{AtendimentoRepository, PostgresAtendimentoRepository},
    clientes::contatos::{ContatoRepository, PostgresContatoRepository},
    config_cache::TenantConfigCache,
    crypto::CipherManager,
    tenants::{
        config_avancada::{atualizar, ConfigAvancada},
        sugestao_escrita::ModoSugestao,
    },
};
use sqlx::{PgPool, Postgres, Transaction};
use std::sync::Arc;
use uuid::Uuid;

async fn gravar_modo(pool: &PgPool, tenant_id: Uuid, modo: &str) {
    let mut tx = pool.begin().await.unwrap();
    configurar_tenant_transacao(&mut tx, tenant_id).await;
    let pedido = ConfigAvancada {
        sugestao_escrita_modo: Some(modo.into()),
        ..Default::default()
    };
    atualizar(&mut tx, tenant_id, &pedido).await.unwrap();
    tx.commit().await.unwrap();
}

async fn contar(tx: &mut Transaction<'_, Postgres>) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM oraculo_sugestao_escrita_pref")
        .fetch_one(&mut **tx)
        .await
        .unwrap()
}

#[tokio::test]
async fn modo_nasce_bloqueado_e_a_empresa_vence_o_global() {
    let pool = obter_pool_teste().await;
    let cipher = Arc::new(CipherManager::new_from_env().unwrap());
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Sugestão").await;
    tx.commit().await.unwrap();
    let cache = TenantConfigCache::new(pool.clone(), cipher);

    let cfg = cache.get_config(tenant.id).await.unwrap();
    assert_eq!(cfg.sugestao_escrita.modo, ModoSugestao::Bloqueada);
    assert_eq!(cfg.sugestao_escrita.model, cfg.model, "modelo da empresa");
    assert_eq!(cfg.sugestao_escrita.llm_class, cfg.llm_class);

    gravar_modo(&pool, tenant.id, "ligada").await;
    cache.invalidate(&tenant.id);
    let cfg = cache.get_config(tenant.id).await.unwrap();
    assert_eq!(cfg.sugestao_escrita.modo, ModoSugestao::Ligada);

    // Salvar outro campo não mexe no modo.
    let mut tx = pool.begin().await.unwrap();
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let outro = ConfigAvancada {
        brand_name: Some("Marca".into()),
        ..Default::default()
    };
    atualizar(&mut tx, tenant.id, &outro).await.unwrap();
    tx.commit().await.unwrap();
    cache.invalidate(&tenant.id);
    let cfg = cache.get_config(tenant.id).await.unwrap();
    assert_eq!(cfg.sugestao_escrita.modo, ModoSugestao::Ligada);

    // Vazio volta a herdar o global, que nasce bloqueado.
    gravar_modo(&pool, tenant.id, "").await;
    cache.invalidate(&tenant.id);
    let cfg = cache.get_config(tenant.id).await.unwrap();
    assert_eq!(cfg.sugestao_escrita.modo, ModoSugestao::Bloqueada);

    let mut tx = pool.begin().await.unwrap();
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    sqlx::query("DELETE FROM tenants_tenant WHERE id = $1")
        .bind(tenant.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn banco_recusa_modo_desconhecido() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Sugestão Inválida").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let r = sqlx::query(
        "INSERT INTO tenants_tenantconfig (tenant_id, sugestao_escrita_modo) VALUES ($1, 'sim') \
         ON CONFLICT (tenant_id) DO UPDATE SET sugestao_escrita_modo = 'sim'",
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await;
    assert!(r.is_err());
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn preferencia_e_isolada_por_empresa_e_some_com_a_conversa() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let outro = criar_tenant_para_teste(&mut tx, "Tenant Sugestão B").await;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Sugestão A").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511999990046", Some("Contato"))
        .await
        .unwrap();
    let atendimento = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap()
        .id;
    for alvo in [None, Some(atendimento)] {
        sqlx::query(
            "INSERT INTO oraculo_sugestao_escrita_pref (tenant_id, user_id, atendimento_id, ligada) \
             VALUES ($1, 1, $2, TRUE)",
        )
        .bind(tenant.id)
        .bind(alvo)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    assert_eq!(contar(&mut tx).await, 2);

    configurar_tenant_transacao(&mut tx, outro.id).await;
    assert_eq!(contar(&mut tx).await, 0, "outra empresa não lê");

    configurar_tenant_transacao(&mut tx, tenant.id).await;
    sqlx::query("DELETE FROM oraculo_atendimento WHERE id = $1")
        .bind(atendimento)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(contar(&mut tx).await, 1, "só a geral fica");
    tx.rollback().await.unwrap();
}
