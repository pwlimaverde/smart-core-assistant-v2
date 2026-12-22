//! Adapter Postgres da preferência de sugestão de escrita (plano 46).

use async_trait::async_trait;
use infrastructure_postgres::atendimentos::sugestao_escrita::{self, Preferencias};
use infrastructure_postgres::{run_in_tenant_transaction, DbError, RequestContext};
use sqlx::PgPool;

use crate::ports::SugestaoEscritaStore;

pub struct PgSugestaoEscritaStore {
    pool: PgPool,
}

impl PgSugestaoEscritaStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SugestaoEscritaStore for PgSugestaoEscritaStore {
    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn preferencias(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<Preferencias, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let r = sugestao_escrita::preferencias(&mut tx, &ctx, atendimento_id).await?;
            Ok((r, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn definir(
        &self,
        ctx: &RequestContext,
        atendimento_id: Option<i32>,
        ligada: bool,
    ) -> Result<(), DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            sugestao_escrita::definir(&mut tx, &ctx, atendimento_id, ligada).await?;
            Ok(((), tx))
        })
        .await
    }
}
