pub mod atendimento;
pub mod audit;
pub mod auth;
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

pub use atendimento::{
    AtendimentoStore, CampoColetadoDto, CampoExtraidoDto, CampoPendenteDto, CamposAtendimentoDto,
    OrigemMensagem, ResumoCamposExtraidos, ResumoImportacaoHistorico, TicketKanbanOutcome,
    TransferenciaFluxoOutcome,
};
pub use audit::AuditPort;
pub use auth::AuthStore;
pub use cliente::{ClienteStore, DesfechoEdicaoContato};
pub use exclusao::ExclusaoStore;
pub use mcp::McpGrantStore;
pub use operacional::OperacionalStore;
pub use plans::PlansStore;
pub use quota::QuotaStore;
pub use signup::{SignupIniciado, SignupStore, SlugIndisponivel, StatusSignup};
pub use sugestao_escrita::SugestaoEscritaStore;
pub use tenant::{ProgressoOnboarding, TenantStore};
pub use transferencia::TransferenciaStore;
pub use treinamento::{
    DocumentoTrecho, QueryComposeResultado, TreinamentoResumo, TreinamentoStore,
};
pub use uniao::UniaoStore;
pub use vouchers::{DesfechoResgate, VoucherStore};
pub use whatsapp::WhatsappStore;

#[cfg(test)]
#[allow(unused_imports)]
pub use atendimento::MockAtendimentoStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use audit::MockAuditPort;
#[cfg(test)]
#[allow(unused_imports)]
pub use auth::MockAuthStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use cliente::MockClienteStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use exclusao::MockExclusaoStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use mcp::MockMcpGrantStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use operacional::MockOperacionalStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use plans::MockPlansStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use quota::MockQuotaStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use signup::MockSignupStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use sugestao_escrita::MockSugestaoEscritaStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use tenant::MockTenantStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use transferencia::MockTransferenciaStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use treinamento::MockTreinamentoStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use uniao::MockUniaoStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use vouchers::MockVoucherStore;
#[cfg(test)]
#[allow(unused_imports)]
pub use whatsapp::MockWhatsappStore;
