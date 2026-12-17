//! Port do cache do cartão CNPJ (C1, plano 44 — capacidade isolada, ISP).

use async_trait::async_trait;
use infrastructure_redis::RedisError;

/// Cache do resultado da consulta de CNPJ, por CNPJ (sem tenant: dado público).
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait CartaoCnpjStore: Send + Sync {
    /// O JSON gravado, ou `Ok(None)` em cache miss.
    async fn obter(&self, cnpj: &str) -> Result<Option<String>, RedisError>;

    /// Grava o JSON com TTL (segundos).
    async fn gravar(&self, cnpj: &str, valor: &str, ttl: u64) -> Result<(), RedisError>;
}
