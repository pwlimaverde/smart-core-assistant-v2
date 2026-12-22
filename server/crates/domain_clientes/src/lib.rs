//! Regras de domínio do cadastro de clientes (plano 44).
//!
//! Crate puro: nada de I/O, banco ou rede. Quem grava e quem consulta fontes
//! externas usa estas funções para decidir o que é válido.

pub mod cartao;
pub mod cnpj;
pub mod observacoes;
