pub mod atendimento;
pub mod audit;
pub mod auth;
pub mod campos_extraidos;
pub mod cliente;
pub mod exclusao;
pub mod mcp;
pub mod operacional;
pub mod plans;
pub mod quota;
pub mod signup;
pub mod sugestao_escrita;
pub mod tenant;
pub mod transferencia;
pub mod treinamento;
pub mod uniao;
pub mod vouchers;
pub mod whatsapp;

#[cfg(test)]
mod testes_atendimento;
#[cfg(test)]
mod testes_rls;

pub use atendimento::PgAtendimentoStore;
pub use audit::RedisAuditPort;
pub use auth::PgAuthStore;
pub use cliente::PgClienteStore;
pub use exclusao::PgExclusaoStore;
pub use mcp::PgMcpGrantStore;
pub use operacional::PgOperacionalStore;
pub use plans::PgPlansStore;
pub use quota::PgQuotaStore;
pub use signup::PgSignupStore;
pub use sugestao_escrita::PgSugestaoEscritaStore;
pub use tenant::PgTenantStore;
pub use transferencia::PgTransferenciaStore;
pub use treinamento::PgTreinamentoStore;
pub use uniao::PgUniaoStore;
pub use vouchers::PgVoucherStore;
pub use whatsapp::PgWhatsappStore;
