//! Adapter Redis do cache do cartão CNPJ: reusa infrastructure_redis::CacheCartaoCnpj.

use async_trait::async_trait;
use redis::aio::ConnectionManager;

use infrastructure_redis::RedisError;

use crate::ports::CartaoCnpjStore;

#[derive(Clone)]
pub struct RedisCartaoCnpjStore {
    conn: ConnectionManager,
}

impl RedisCartaoCnpjStore {
    pub fn new(conn: ConnectionManager) -> Self {
        Self { conn }
    }
}

#[async_trait]
impl CartaoCnpjStore for RedisCartaoCnpjStore {
    // O CNPJ fica fora do span: o de MEI identifica a pessoa.
    #[tracing::instrument(skip_all)]
    async fn obter(&self, cnpj: &str) -> Result<Option<String>, RedisError> {
        infrastructure_redis::CacheCartaoCnpj::new(self.conn.clone())
            .obter(cnpj)
            .await
    }

    #[tracing::instrument(skip_all, fields(ttl = ttl))]
    async fn gravar(&self, cnpj: &str, valor: &str, ttl: u64) -> Result<(), RedisError> {
        infrastructure_redis::CacheCartaoCnpj::new(self.conn.clone())
            .gravar(cnpj, valor, ttl)
            .await
    }
}
