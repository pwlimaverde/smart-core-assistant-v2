//! Adapter Postgres da junção de contatos (plano 47, F5).

use async_trait::async_trait;
use domain_contatos::uniao::Escolhas;
use infrastructure_postgres::clientes::uniao::{
    self, DesfechoReversao, DesfechoUniao, Previa, Sugestao, UniaoResumo, LIMITE_SUGESTOES,
};
use infrastructure_postgres::{run_in_tenant_transaction, DbError, RequestContext};
use sqlx::PgPool;

use crate::ports::UniaoStore;

pub struct PgUniaoStore {
    pool: PgPool,
    admin_pool: Option<PgPool>,
}

impl PgUniaoStore {
    pub fn new(pool: PgPool, admin_pool: Option<PgPool>) -> Self {
        Self { pool, admin_pool }
    }
}

#[async_trait]
impl UniaoStore for PgUniaoStore {
    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn prever(
        &self,
        ctx: &RequestContext,
        principal: i32,
        unido: i32,
    ) -> Result<Option<Previa>, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let r = uniao::prever(&mut tx, &ctx, principal, unido).await?;
            Ok((r, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn juntar(
        &self,
        ctx: &RequestContext,
        principal: i32,
        unido: i32,
        escolhas: Escolhas,
        resumo: String,
    ) -> Result<DesfechoUniao, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let r = uniao::juntar(&mut tx, &ctx, principal, unido, &escolhas, &resumo).await?;
            Ok((r, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn listar(&self, ctx: &RequestContext, limite: i64) -> Result<Vec<UniaoResumo>, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let r = uniao::listar(&mut tx, &ctx, limite).await?;
            Ok((r, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn desfazer(
        &self,
        ctx: &RequestContext,
        uniao_id: i32,
    ) -> Result<DesfechoReversao, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let r = uniao::desfazer(&mut tx, &ctx, uniao_id).await?;
            Ok((r, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn sugerir(&self, ctx: &RequestContext) -> Result<Vec<Sugestao>, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let r = uniao::sugerir(&mut tx, &ctx, LIMITE_SUGESTOES).await?;
            Ok((r, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn marcar_distintos(
        &self,
        ctx: &RequestContext,
        a: i32,
        b: i32,
    ) -> Result<bool, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let r = uniao::marcar_distintos(&mut tx, &ctx, a, b).await?;
            Ok((r, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all)]
    async fn apagar_fotos_vencidas(&self) -> Result<u64, DbError> {
        let Some(pool) = self.admin_pool.as_ref() else {
            // Erro, e não aviso: o prazo de 30 dias do dado pessoal depende disto.
            return Err(DbError::ConfigError(
                "limpeza das junções de contatos sem DATABASE_ADMIN_URL".into(),
            ));
        };
        uniao::apagar_fotos_vencidas(pool).await
    }
}
