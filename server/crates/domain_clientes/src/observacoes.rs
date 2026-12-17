//! O bloco de observações sugerido a partir do cartão CNPJ (plano 44, C-D7).
//!
//! É sugestão: o atendente vê, pode editar e desmarcar, e só o salvar grava.
//! Por isso o texto já nasce com a origem e a data da consulta — quem lê a
//! observação meses depois sabe de onde ela veio e que pode estar velha.

use chrono::NaiveDate;

use crate::cartao::{formatar_cnae, formatar_data, formatar_reais, CartaoCnpj};

/// Compõe o bloco de observações do cartão.
///
/// `fonte` é o rótulo legível da fonte (`BrasilAPI`, `Minha Receita`,
/// `CNPJá`); `data` é o dia da consulta original (a do cache, quando a
/// resposta veio dele). Linhas sem dado na fonte não aparecem.
pub fn compor_observacoes(cartao: &CartaoCnpj, fonte: &str, data: NaiveDate) -> String {
    let mut linhas = vec![format!(
        "Dados públicos da Receita Federal (via {fonte}), consultados em {}; podem estar desatualizados.",
        data.format("%d/%m/%Y")
    )];
    let ramo = cartao.ramo();
    if !ramo.is_empty() {
        linhas.push(format!("Ramo (CNAE principal): {ramo}"));
    }
    let secundarios: Vec<&str> = cartao
        .cnaes_secundarios
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if !secundarios.is_empty() {
        linhas.push(format!(
            "Atividades secundárias: {}",
            secundarios.join("; ")
        ));
    }
    let mut perfil: Vec<String> = Vec::new();
    if !cartao.porte.trim().is_empty() {
        perfil.push(format!("Porte: {}", cartao.porte.trim()));
    }
    if !cartao.natureza_juridica.trim().is_empty() {
        perfil.push(format!(
            "Natureza jurídica: {}",
            cartao.natureza_juridica.trim()
        ));
    }
    if !perfil.is_empty() {
        linhas.push(perfil.join(" · "));
    }
    let mut historia: Vec<String> = Vec::new();
    if !cartao.data_abertura.trim().is_empty() {
        historia.push(format!(
            "Abertura: {}",
            formatar_data(&cartao.data_abertura)
        ));
    }
    if !cartao.capital_social.trim().is_empty() {
        historia.push(format!(
            "Capital social: {}",
            formatar_reais(&cartao.capital_social)
        ));
    }
    if !historia.is_empty() {
        linhas.push(historia.join(" · "));
    }
    if !cartao.situacao_cadastral.trim().is_empty() {
        let desde = if cartao.data_situacao.trim().is_empty() {
            String::new()
        } else {
            format!(" desde {}", formatar_data(&cartao.data_situacao))
        };
        linhas.push(format!(
            "Situação cadastral: {}{desde}",
            cartao.situacao_cadastral.trim().to_uppercase()
        ));
    }
    linhas.join("\n")
}

/// Formata um CNAE secundário no padrão do cartão (`"6499-9/99 — descrição"`).
pub fn cnae_secundario(codigo: &str, descricao: &str) -> String {
    let c = formatar_cnae(codigo);
    match (c.is_empty(), descricao.trim()) {
        (true, d) => d.to_string(),
        (false, "") => c,
        (false, d) => format!("{c} — {d}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cartao() -> CartaoCnpj {
        CartaoCnpj {
            razao_social: "BANCO DO BRASIL SA".into(),
            situacao_cadastral: "ATIVA".into(),
            data_situacao: "2005-11-03".into(),
            cnae_principal: "6422100".into(),
            cnae_principal_descricao: "Bancos múltiplos, com carteira comercial".into(),
            cnaes_secundarios: vec![cnae_secundario(
                "6499999",
                "Outras atividades de serviços financeiros não especificadas anteriormente",
            )],
            porte: "DEMAIS".into(),
            natureza_juridica: "Sociedade de Economia Mista".into(),
            data_abertura: "1966-08-01".into(),
            capital_social: "120000000000.00".into(),
            ..Default::default()
        }
    }

    #[test]
    fn bloco_traz_origem_data_e_dados_publicos() {
        let data = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let texto = compor_observacoes(&cartao(), "BrasilAPI", data);
        let linhas: Vec<&str> = texto.lines().collect();
        assert_eq!(
            linhas[0],
            "Dados públicos da Receita Federal (via BrasilAPI), consultados em 16/12/2026; podem estar desatualizados."
        );
        assert!(texto.contains("Ramo (CNAE principal): 6422-1/00 — Bancos múltiplos"));
        assert!(texto.contains("Atividades secundárias: 6499-9/99 — Outras atividades"));
        assert!(texto.contains("Porte: DEMAIS · Natureza jurídica: Sociedade de Economia Mista"));
        assert!(texto.contains("Abertura: 01/08/1966 · Capital social: R$ 120.000.000.000,00"));
        assert!(texto.contains("Situação cadastral: ATIVA desde 03/11/2005"));
    }

    #[test]
    fn linhas_sem_dado_nao_aparecem() {
        let data = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
        let texto = compor_observacoes(&CartaoCnpj::default(), "CNPJá", data);
        assert_eq!(texto.lines().count(), 1, "só a linha da origem");
        assert!(texto.contains("via CNPJá"));
        assert!(texto.contains("02/01/2026"));
    }

    #[test]
    fn cnae_secundario_sem_descricao_fica_so_com_o_codigo() {
        assert_eq!(cnae_secundario("6499999", ""), "6499-9/99");
        assert_eq!(cnae_secundario("", "Algo"), "Algo");
    }
}
