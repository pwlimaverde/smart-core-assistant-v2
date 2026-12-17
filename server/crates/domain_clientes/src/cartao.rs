//! O cartão CNPJ (plano 44, C1): os dados públicos da empresa como as fontes
//! gratuitas (BrasilAPI, Minha Receita e CNPJá) os devolvem, já num formato
//! único.
//!
//! **Sem QSA** (C-D6): nome de sócio é dado pessoal e a finalidade — cadastrar
//! a empresa cliente — não precisa dele. O tipo nem tem onde guardá-lo, então
//! nenhum adaptador consegue repassá-lo por descuido.

use serde::{Deserialize, Serialize};

/// Situação cadastral que não gera aviso.
pub const SITUACAO_ATIVA: &str = "ATIVA";

/// Os dados públicos de uma empresa, prontos para preencher o cadastro.
///
/// Todos os campos são texto e podem vir vazios: cada fonte informa o que tem.
/// `#[serde(default)]` deixa o cache antigo continuar legível quando um campo
/// novo entrar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CartaoCnpj {
    pub razao_social: String,
    pub nome_fantasia: String,
    /// Em maiúsculas: ATIVA, BAIXADA, INAPTA, SUSPENSA, NULA.
    pub situacao_cadastral: String,
    /// `AAAA-MM-DD`.
    pub data_situacao: String,
    /// Código CNAE só com dígitos (`6422100`).
    pub cnae_principal: String,
    pub cnae_principal_descricao: String,
    /// `"6499-9/99 — descrição"`, na ordem da fonte.
    pub cnaes_secundarios: Vec<String>,
    pub porte: String,
    pub natureza_juridica: String,
    /// `AAAA-MM-DD`.
    pub data_abertura: String,
    /// Valor decimal com ponto e duas casas (`120000000000.00`).
    pub capital_social: String,
    pub cep: String,
    pub logradouro: String,
    pub numero: String,
    pub complemento: String,
    pub bairro: String,
    pub cidade: String,
    pub uf: String,
    /// Só dígitos, com DDD.
    pub telefone: String,
    pub email: String,
}

impl CartaoCnpj {
    /// `true` quando a situação cadastral é conhecida e diferente de ATIVA.
    pub fn situacao_nao_ativa(&self) -> bool {
        let s = self.situacao_cadastral.trim();
        !s.is_empty() && !s.eq_ignore_ascii_case(SITUACAO_ATIVA)
    }

    /// Ramo sugerido para o cadastro: o CNAE principal formatado e a descrição.
    pub fn ramo(&self) -> String {
        let codigo = formatar_cnae(&self.cnae_principal);
        match (codigo.is_empty(), self.cnae_principal_descricao.trim()) {
            (true, d) => d.to_string(),
            (false, "") => codigo,
            (false, d) => format!("{codigo} — {d}"),
        }
    }
}

/// C-D12 — situação diferente de ATIVA gera aviso, nunca bloqueio.
pub fn aviso_de_situacao(cartao: &CartaoCnpj) -> Option<String> {
    cartao.situacao_nao_ativa().then(|| {
        format!(
            "Situação cadastral na Receita: {}. Confira antes de cadastrar.",
            cartao.situacao_cadastral.trim().to_uppercase()
        )
    })
}

/// `6422100` → `6422-1/00`. Código fora do formato (não são 7 dígitos) volta
/// como veio, sem os espaços das pontas.
pub fn formatar_cnae(codigo: &str) -> String {
    let c = codigo.trim();
    if c.len() == 7 && c.bytes().all(|b| b.is_ascii_digit()) {
        format!("{}-{}/{}", &c[0..4], &c[4..5], &c[5..7])
    } else {
        c.to_string()
    }
}

/// `1966-08-01` → `01/08/1966`. Fora do formato, volta como veio.
pub fn formatar_data(iso: &str) -> String {
    let d = iso.trim();
    let partes: Vec<&str> = d.split('-').collect();
    match partes.as_slice() {
        [a, m, dia] if a.len() == 4 && m.len() == 2 && dia.len() == 2 => {
            format!("{dia}/{m}/{a}")
        }
        _ => d.to_string(),
    }
}

/// `120000000000.00` → `R$ 120.000.000.000,00`. Valor que não é número volta
/// como veio.
pub fn formatar_reais(valor: &str) -> String {
    let v = valor.trim();
    let (inteiro, centavos) = match v.split_once('.') {
        Some((i, c)) => (i, c),
        None => (v, "00"),
    };
    if inteiro.is_empty()
        || !inteiro.bytes().all(|b| b.is_ascii_digit())
        || !centavos.bytes().all(|b| b.is_ascii_digit())
    {
        return v.to_string();
    }
    let centavos: String = centavos.chars().chain("00".chars()).take(2).collect();
    let digitos = inteiro.trim_start_matches('0');
    let digitos = if digitos.is_empty() { "0" } else { digitos };
    let mut grupos: Vec<&str> = Vec::new();
    let mut fim = digitos.len();
    while fim > 3 {
        grupos.push(&digitos[fim - 3..fim]);
        fim -= 3;
    }
    grupos.push(&digitos[..fim]);
    grupos.reverse();
    format!("R$ {},{centavos}", grupos.join("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cnae_formatado_com_mascara_oficial() {
        assert_eq!(formatar_cnae("6422100"), "6422-1/00");
        assert_eq!(formatar_cnae(" 4711302 "), "4711-3/02");
        assert_eq!(formatar_cnae("123"), "123");
        assert_eq!(formatar_cnae(""), "");
    }

    #[test]
    fn data_iso_vira_data_brasileira() {
        assert_eq!(formatar_data("1966-08-01"), "01/08/1966");
        assert_eq!(formatar_data(""), "");
        assert_eq!(formatar_data("01/08/1966"), "01/08/1966");
    }

    #[test]
    fn reais_com_separador_de_milhar() {
        assert_eq!(formatar_reais("120000000000.00"), "R$ 120.000.000.000,00");
        assert_eq!(formatar_reais("1000"), "R$ 1.000,00");
        assert_eq!(formatar_reais("999.5"), "R$ 999,50");
        assert_eq!(formatar_reais("0.00"), "R$ 0,00");
        assert_eq!(formatar_reais("abc"), "abc");
        assert_eq!(formatar_reais(""), "");
    }

    #[test]
    fn ramo_junta_codigo_e_descricao() {
        let c = CartaoCnpj {
            cnae_principal: "6422100".into(),
            cnae_principal_descricao: "Bancos múltiplos, com carteira comercial".into(),
            ..Default::default()
        };
        assert_eq!(
            c.ramo(),
            "6422-1/00 — Bancos múltiplos, com carteira comercial"
        );
        let so_descricao = CartaoCnpj {
            cnae_principal_descricao: "Comércio".into(),
            ..Default::default()
        };
        assert_eq!(so_descricao.ramo(), "Comércio");
        assert_eq!(CartaoCnpj::default().ramo(), "");
    }

    #[test]
    fn situacao_nao_ativa_gera_aviso_sem_bloquear() {
        let ativa = CartaoCnpj {
            situacao_cadastral: "ATIVA".into(),
            ..Default::default()
        };
        assert_eq!(aviso_de_situacao(&ativa), None);
        let baixada = CartaoCnpj {
            situacao_cadastral: "Baixada".into(),
            ..Default::default()
        };
        assert!(aviso_de_situacao(&baixada).unwrap().contains("BAIXADA"));
        // Situação desconhecida (a fonte não informou) não é motivo de aviso.
        assert_eq!(aviso_de_situacao(&CartaoCnpj::default()), None);
    }

    #[test]
    fn cache_antigo_sem_campo_novo_continua_legivel() {
        let c: CartaoCnpj = serde_json::from_str(r#"{"razao_social":"X"}"#).unwrap();
        assert_eq!(c.razao_social, "X");
        assert!(c.cnaes_secundarios.is_empty());
    }
}
