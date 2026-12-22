//! Port da junção de contatos (plano 47, F5). À parte do `ClienteStore`: a
//! limpeza das fotos é de todos os tenants e usa o pool administrativo.

use async_trait::async_trait;
use domain_contatos::uniao::Escolhas;
use infrastructure_postgres::clientes::uniao::{
    DesfechoReversao, DesfechoUniao, Previa, Sugestao, UniaoResumo,
};
use infrastructure_postgres::{DbError, RequestContext};

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait UniaoStore: Send + Sync {
    /// O que a junção faria. `None` = um dos dois não existe neste tenant.
    async fn prever(
        &self,
        ctx: &RequestContext,
        principal: i32,
        unido: i32,
    ) -> Result<Option<Previa>, DbError>;

    /// Junta os dois numa transação. `resumo` é o da prévia confirmada.
    async fn juntar(
        &self,
        ctx: &RequestContext,
        principal: i32,
        unido: i32,
        escolhas: Escolhas,
        resumo: String,
    ) -> Result<DesfechoUniao, DbError>;

    async fn listar(&self, ctx: &RequestContext, limite: i64) -> Result<Vec<UniaoResumo>, DbError>;

    async fn desfazer(
        &self,
        ctx: &RequestContext,
        uniao_id: i32,
    ) -> Result<DesfechoReversao, DbError>;

    /// Duplas que podem ser a mesma pessoa.
    async fn sugerir(&self, ctx: &RequestContext) -> Result<Vec<Sugestao>, DbError>;

    /// `false` = um dos dois não existe neste tenant.
    async fn marcar_distintos(&self, ctx: &RequestContext, a: i32, b: i32)
        -> Result<bool, DbError>;

    /// Apaga as fotos das junções fora do prazo, de todos os tenants.
    async fn apagar_fotos_vencidas(&self) -> Result<u64, DbError>;
}
