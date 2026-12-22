//! Importação de contatos (plano 44, frentes D e B).
//!
//! Crate puro: nada de banco, disco ou rede. O `runtime_api` lê o arquivo com
//! [`vcard::ler_vcard`] ou [`planilha::ler_csv`], e o `data_postgres` decide o
//! que fazer com cada item com [`classificar::classificar`], a regra única da
//! tabela B-D3 (vale para o arquivo e para a agenda do WhatsApp).
//!
//! Nenhuma função daqui loga: nome e telefone são dados de terceiros. Os erros
//! de linha levam só o número da linha e um motivo fixo.

pub mod agenda;
pub mod classificar;
pub mod cursor;
pub mod email;
pub mod item;
pub mod leitura;
pub mod numero;
pub mod planilha;
pub mod telefone_br;
pub mod texto;
pub mod uniao;
pub mod vcard;

pub use item::{ItemDeAgenda, NumeroDeAgenda};
pub use leitura::{ErroDeLinha, Leitura};

/// Teto de números (registros) por arquivo e de alterações por lote (D-D7,
/// B-D7).
pub const TETO_REGISTROS: usize = 5_000;

/// Teto do arquivo, depois de tirar as fotos (D-D7): abaixo dos 4 MB do tonic.
pub const TETO_BYTES: usize = 3 * 1024 * 1024;
