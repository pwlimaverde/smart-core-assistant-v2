//! Port da preferência de sugestão de escrita (plano 46).

use async_trait::async_trait;
use infrastructure_postgres::atendimentos::sugestao_escrita::Preferencias;
use infrastructure_postgres::{DbError, RequestContext};

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait SugestaoEscritaStore: Send + Sync {
    /// Confere o acesso à conversa e lê as escolhas de quem pede.
    async fn preferencias(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<Preferencias, DbError>;

    /// `None` = todas as conversas de quem pede.
    async fn definir(
        &self,
        ctx: &RequestContext,
        atendimento_id: Option<i32>,
        ligada: bool,
    ) -> Result<(), DbError>;
}
