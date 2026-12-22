//! Fontes públicas e gratuitas de CNPJ (plano 44, C1, decisão C-D1).
//!
//! Ordem da cascata: BrasilAPI → Minha Receita → CNPJá pública. As três são
//! gratuitas, sem chave, e aceitam CNPJ alfanumérico. A BrasilAPI usa a base da
//! Minha Receita (mesmo formato); a CNPJá consulta a Receita em tempo real e
//! acha empresa recém-aberta.
//!
//! Cada adaptador:
//! - faz um `GET` com timeout de 6 s e `User-Agent` genérico do produto (sem
//!   dado do dono nem do tenant);
//! - devolve `Ok(None)` no 404 (a fonte não tem o CNPJ);
//! - devolve [`ErroFonte::Indisponivel`] em 429, 5xx, timeout e demais
//!   respostas que não são sucesso, para a cascata passar à próxima;
//! - mapeia o JSON para [`CartaoCnpj`] **sem o QSA** (C-D6): o mapeamento nem
//!   lê o campo dos sócios.
//!
//! Nada aqui loga o CNPJ (o de MEI identifica a pessoa) nem o corpo da resposta.

mod formato;

use std::time::Duration;

use application::consulta_cnpj::{CartaoCnpj, ErroFonte, FonteCnpj};
use async_trait::async_trait;

pub use formato::{cartao_da_cnpja, cartao_do_formato_receita};

/// Prazo de cada consulta a uma fonte.
pub const TIMEOUT: Duration = Duration::from_secs(6);

/// `User-Agent` genérico: identifica o produto, nunca o tenant ou o dono.
pub const USER_AGENT: &str = "SmartCoreAssistant/1.0 (consulta de CNPJ para cadastro)";

/// As três fontes gratuitas na ordem da cascata (C-D1).
pub fn fontes_padrao() -> Vec<std::sync::Arc<dyn FonteCnpj>> {
    vec![
        std::sync::Arc::new(BrasilApi::nova()),
        std::sync::Arc::new(MinhaReceita::nova()),
        std::sync::Arc::new(CnpjaPublica::nova()),
    ]
}

fn cliente_http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(USER_AGENT)
        .build()
        // O builder só falha sem backend TLS, o que é erro de compilação aqui;
        // ainda assim, cai no cliente padrão em vez de derrubar o processo.
        .unwrap_or_default()
}

/// `GET {base}{cnpj}` e o JSON da resposta; 404 = `None`.
async fn buscar_json(
    cliente: &reqwest::Client,
    base: &str,
    cnpj: &str,
) -> Result<Option<serde_json::Value>, ErroFonte> {
    let url = format!("{base}{cnpj}");
    let resp = cliente.get(&url).send().await.map_err(|e| {
        // O erro do reqwest traz a URL (com o CNPJ): só o tipo da falha sai.
        let tipo = if e.is_timeout() {
            "timeout"
        } else if e.is_connect() {
            "conexao"
        } else {
            "requisicao"
        };
        ErroFonte::Indisponivel(tipo.to_string())
    })?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(ErroFonte::Indisponivel(format!("http {}", status.as_u16())));
    }
    resp.json::<serde_json::Value>()
        .await
        .map(Some)
        .map_err(|_| ErroFonte::RespostaInvalida("corpo não é JSON".into()))
}

macro_rules! fonte {
    ($tipo:ident, $nome:literal, $rotulo:literal, $base:literal, $mapear:path) => {
        #[doc = concat!("Fonte `", $nome, "` (", $rotulo, ").")]
        pub struct $tipo {
            cliente: reqwest::Client,
            base: String,
        }

        impl $tipo {
            /// Endereço público da fonte.
            pub const BASE: &'static str = $base;

            pub fn nova() -> Self {
                Self::com_base(Self::BASE)
            }

            /// Outra base (testes com servidor local). Termina em `/`.
            pub fn com_base(base: &str) -> Self {
                Self {
                    cliente: cliente_http(),
                    base: base.to_string(),
                }
            }
        }

        impl Default for $tipo {
            fn default() -> Self {
                Self::nova()
            }
        }

        #[async_trait]
        impl FonteCnpj for $tipo {
            fn nome(&self) -> &'static str {
                $nome
            }

            fn rotulo(&self) -> &'static str {
                $rotulo
            }

            async fn consultar(&self, cnpj: &str) -> Result<Option<CartaoCnpj>, ErroFonte> {
                match buscar_json(&self.cliente, &self.base, cnpj).await? {
                    None => Ok(None),
                    Some(json) => $mapear(&json)
                        .map(Some)
                        .ok_or_else(|| ErroFonte::RespostaInvalida("formato inesperado".into())),
                }
            }
        }
    };
}

fonte!(
    BrasilApi,
    "brasilapi",
    "BrasilAPI",
    "https://brasilapi.com.br/api/cnpj/v1/",
    cartao_do_formato_receita
);
fonte!(
    MinhaReceita,
    "minhareceita",
    "Minha Receita",
    "https://minhareceita.org/",
    cartao_do_formato_receita
);
fonte!(
    CnpjaPublica,
    "cnpja",
    "CNPJá",
    "https://open.cnpja.com/office/",
    cartao_da_cnpja
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cascata_padrao_na_ordem_da_decisao() {
        let nomes: Vec<&str> = fontes_padrao().iter().map(|f| f.nome()).collect();
        assert_eq!(nomes, vec!["brasilapi", "minhareceita", "cnpja"]);
        assert!(USER_AGENT.starts_with("SmartCoreAssistant/"));
    }
}
