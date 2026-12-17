//! O JSON de cada fonte → [`CartaoCnpj`].
//!
//! Funções puras, testadas com a resposta pública de um CNPJ de empresa grande
//! (sem o QSA na fixture). Nenhuma lê o campo dos sócios (`qsa`,
//! `company.members`): o dado pessoal nunca entra no cartão (C-D6).

use application::consulta_cnpj::CartaoCnpj;
use domain_clientes::observacoes::cnae_secundario;
use serde_json::Value;

/// Texto de um campo (string ou número); vazio quando ausente ou nulo.
fn texto(v: &Value, campo: &str) -> String {
    match v.get(campo) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Texto de um caminho (`a.b.c`).
fn texto_em(v: &Value, caminho: &[&str]) -> String {
    let mut atual = v;
    for (i, parte) in caminho.iter().enumerate() {
        if i + 1 == caminho.len() {
            return texto(atual, parte);
        }
        match atual.get(parte) {
            Some(prox) => atual = prox,
            None => return String::new(),
        }
    }
    String::new()
}

/// Capital social da fonte (número ou texto) como decimal com duas casas.
fn capital(v: Option<&Value>) -> String {
    match v {
        Some(Value::Number(n)) => match n.as_f64() {
            Some(f) if f.is_finite() && f >= 0.0 => format!("{f:.2}"),
            _ => String::new(),
        },
        Some(Value::String(s)) => {
            let s = s.trim().replace(',', ".");
            match s.parse::<f64>() {
                Ok(f) if f.is_finite() && f >= 0.0 => format!("{f:.2}"),
                _ => String::new(),
            }
        }
        _ => String::new(),
    }
}

/// O primeiro item de uma lista (`phones`, `emails`).
fn primeiro<'a>(v: &'a Value, campo: &str) -> Option<&'a Value> {
    v.get(campo)
        .and_then(Value::as_array)
        .and_then(|l| l.first())
}

/// Só os dígitos (telefone, CEP).
fn digitos(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// Formato da Receita usado pela BrasilAPI e pela Minha Receita (o mesmo: a
/// BrasilAPI serve a base da Minha Receita). `None` quando o JSON não tem a
/// cara de uma resposta de CNPJ (sem `cnpj` nem `razao_social`).
pub fn cartao_do_formato_receita(v: &Value) -> Option<CartaoCnpj> {
    let razao_social = texto(v, "razao_social");
    if razao_social.is_empty() && texto(v, "cnpj").is_empty() {
        return None;
    }
    // A fonte separa o tipo ("RUA") do nome; junta, sem repetir quando o nome
    // já começa pelo tipo.
    let tipo = texto(v, "descricao_tipo_de_logradouro");
    let nome = texto(v, "logradouro");
    let logradouro = if tipo.is_empty() || nome.to_uppercase().starts_with(&tipo.to_uppercase()) {
        nome
    } else {
        format!("{tipo} {nome}")
    };
    let cnaes_secundarios = v
        .get("cnaes_secundarios")
        .and_then(Value::as_array)
        .map(|lista| {
            lista
                .iter()
                .filter_map(|c| {
                    let codigo = texto(c, "codigo");
                    // A fonte manda `{"codigo": 0, "descricao": ""}` quando não há.
                    (!codigo.is_empty() && codigo != "0")
                        .then(|| cnae_secundario(&codigo, &texto(c, "descricao")))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(CartaoCnpj {
        razao_social,
        nome_fantasia: texto(v, "nome_fantasia"),
        situacao_cadastral: texto(v, "descricao_situacao_cadastral").to_uppercase(),
        data_situacao: texto(v, "data_situacao_cadastral"),
        cnae_principal: texto(v, "cnae_fiscal"),
        cnae_principal_descricao: texto(v, "cnae_fiscal_descricao"),
        cnaes_secundarios,
        porte: texto(v, "porte"),
        natureza_juridica: texto(v, "natureza_juridica"),
        data_abertura: texto(v, "data_inicio_atividade"),
        capital_social: capital(v.get("capital_social")),
        cep: digitos(&texto(v, "cep")),
        logradouro,
        numero: texto(v, "numero"),
        complemento: texto(v, "complemento"),
        bairro: texto(v, "bairro"),
        cidade: texto(v, "municipio"),
        uf: texto(v, "uf").to_uppercase(),
        telefone: digitos(&texto(v, "ddd_telefone_1")),
        email: texto(v, "email").to_lowercase(),
    })
}

/// Formato da CNPJá pública (`open.cnpja.com/office/{cnpj}`). `None` quando o
/// JSON não tem a cara de uma resposta de CNPJ.
pub fn cartao_da_cnpja(v: &Value) -> Option<CartaoCnpj> {
    let razao_social = texto_em(v, &["company", "name"]);
    if razao_social.is_empty() && texto(v, "taxId").is_empty() {
        return None;
    }
    let telefone = primeiro(v, "phones")
        .map(|p| digitos(&format!("{}{}", texto(p, "area"), texto(p, "number"))))
        .unwrap_or_default();
    let email = primeiro(v, "emails")
        .map(|e| texto(e, "address").to_lowercase())
        .unwrap_or_default();
    let cnaes_secundarios = v
        .get("sideActivities")
        .and_then(Value::as_array)
        .map(|lista| {
            lista
                .iter()
                .map(|c| cnae_secundario(&texto(c, "id"), &texto(c, "text")))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Some(CartaoCnpj {
        razao_social,
        nome_fantasia: texto(v, "alias"),
        situacao_cadastral: texto_em(v, &["status", "text"]).to_uppercase(),
        data_situacao: texto(v, "statusDate"),
        cnae_principal: texto_em(v, &["mainActivity", "id"]),
        cnae_principal_descricao: texto_em(v, &["mainActivity", "text"]),
        cnaes_secundarios,
        porte: texto_em(v, &["company", "size", "acronym"]),
        natureza_juridica: texto_em(v, &["company", "nature", "text"]),
        data_abertura: texto(v, "founded"),
        capital_social: capital(v.get("company").and_then(|c| c.get("equity"))),
        cep: digitos(&texto_em(v, &["address", "zip"])),
        logradouro: texto_em(v, &["address", "street"]),
        numero: texto_em(v, &["address", "number"]),
        complemento: texto_em(v, &["address", "details"]),
        bairro: texto_em(v, &["address", "district"]),
        cidade: texto_em(v, &["address", "city"]),
        uf: texto_em(v, &["address", "state"]).to_uppercase(),
        telefone,
        email,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(nome: &str) -> Value {
        let texto = match nome {
            "brasilapi" => include_str!("../tests/fixtures/brasilapi_00000000000191.json"),
            "minhareceita" => include_str!("../tests/fixtures/minhareceita_00000000000191.json"),
            _ => include_str!("../tests/fixtures/cnpja_00000000000191.json"),
        };
        serde_json::from_str(texto).unwrap()
    }

    #[test]
    fn brasilapi_vira_cartao_completo() {
        let c = cartao_do_formato_receita(&fixture("brasilapi")).unwrap();
        assert_eq!(c.razao_social, "BANCO DO BRASIL SA");
        assert_eq!(c.nome_fantasia, "DIRECAO GERAL");
        assert_eq!(c.situacao_cadastral, "ATIVA");
        assert_eq!(c.data_situacao, "2005-11-03");
        assert_eq!(c.cnae_principal, "6422100");
        assert_eq!(
            c.cnae_principal_descricao,
            "Bancos múltiplos, com carteira comercial"
        );
        assert_eq!(c.cnaes_secundarios.len(), 1);
        assert!(c.cnaes_secundarios[0].starts_with("6499-9/99 — Outras atividades"));
        assert_eq!(c.porte, "DEMAIS");
        assert_eq!(c.natureza_juridica, "Sociedade de Economia Mista");
        assert_eq!(c.data_abertura, "1966-08-01");
        assert_eq!(c.capital_social, "120000000000.00");
        assert_eq!(c.cep, "70040912");
        assert!(c.logradouro.starts_with("QUADRA SAUN QUADRA 5"));
        assert_eq!(c.numero, "SN");
        assert_eq!(c.bairro, "ASA NORTE");
        assert_eq!(c.cidade, "BRASILIA");
        assert_eq!(c.uf, "DF");
        assert_eq!(c.telefone, "6134939002");
        assert_eq!(c.email, "", "a fonte não informou e-mail");
    }

    #[test]
    fn minha_receita_tem_o_mesmo_formato() {
        let a = cartao_do_formato_receita(&fixture("brasilapi")).unwrap();
        let b = cartao_do_formato_receita(&fixture("minhareceita")).unwrap();
        assert_eq!(a.razao_social, b.razao_social);
        assert_eq!(a.cnae_principal, b.cnae_principal);
    }

    #[test]
    fn cnpja_vira_cartao_completo() {
        let c = cartao_da_cnpja(&fixture("cnpja")).unwrap();
        assert_eq!(c.razao_social, "BANCO DO BRASIL SA");
        assert_eq!(c.nome_fantasia, "Direcao Geral");
        assert_eq!(c.situacao_cadastral, "ATIVA");
        assert_eq!(c.data_situacao, "2005-11-03");
        assert_eq!(c.cnae_principal, "6422100");
        assert_eq!(c.cnaes_secundarios.len(), 1);
        assert_eq!(c.porte, "DEMAIS");
        assert_eq!(c.natureza_juridica, "Sociedade de Economia Mista");
        assert_eq!(c.data_abertura, "1966-08-01");
        assert_eq!(c.capital_social, "120000000000.00");
        assert_eq!(c.cep, "70040912");
        assert_eq!(c.cidade, "Brasília");
        assert_eq!(c.uf, "DF");
        assert_eq!(c.telefone, "6134939002");
        assert_eq!(c.email, "secex@bb.com.br");
    }

    #[test]
    fn qsa_nunca_entra_no_cartao() {
        // Mesmo que a fonte mande sócios, o cartão não tem onde guardá-los, e
        // o JSON dele não traz nada de `qsa`/`members`.
        let mut v = fixture("brasilapi");
        v["qsa"] = serde_json::json!([{ "nome_socio": "FULANO DE TAL", "cnpj_cpf_do_socio": "***123456**" }]);
        let c = cartao_do_formato_receita(&v).unwrap();
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("FULANO"));
        assert!(!json.contains("qsa"));

        let mut v = fixture("cnpja");
        v["company"]["members"] = serde_json::json!([{ "person": { "name": "FULANA" } }]);
        let json = serde_json::to_string(&cartao_da_cnpja(&v).unwrap()).unwrap();
        assert!(!json.contains("FULANA"));
    }

    #[test]
    fn json_que_nao_e_cnpj_e_recusado() {
        assert_eq!(
            cartao_do_formato_receita(&serde_json::json!({ "message": "x" })),
            None
        );
        assert_eq!(cartao_da_cnpja(&serde_json::json!({ "code": 404 })), None);
    }

    #[test]
    fn capital_em_texto_ou_numero() {
        assert_eq!(capital(Some(&serde_json::json!(1000))), "1000.00");
        assert_eq!(capital(Some(&serde_json::json!("2500,5"))), "2500.50");
        assert_eq!(capital(Some(&serde_json::json!(null))), "");
        assert_eq!(capital(Some(&serde_json::json!("abc"))), "");
        assert_eq!(capital(None), "");
    }

    #[test]
    fn logradouro_nao_repete_o_tipo() {
        let v = serde_json::json!({
            "razao_social": "X", "descricao_tipo_de_logradouro": "RUA",
            "logradouro": "RUA DAS FLORES"
        });
        assert_eq!(
            cartao_do_formato_receita(&v).unwrap().logradouro,
            "RUA DAS FLORES"
        );
        let v = serde_json::json!({
            "razao_social": "X", "descricao_tipo_de_logradouro": "AVENIDA",
            "logradouro": "PAULISTA"
        });
        assert_eq!(
            cartao_do_formato_receita(&v).unwrap().logradouro,
            "AVENIDA PAULISTA"
        );
    }
}
