//! E-mail do contato (plano 47, F1): validação e rótulos, sem I/O.

/// Teto de e-mails por contato.
pub const TETO_EMAILS: i64 = 10;

/// Rótulos aceitos; o primeiro é o padrão.
pub const ROTULOS: [&str; 3] = ["trabalho", "pessoal", "outro"];

/// Limite da coluna (`VARCHAR(254)`).
const TAMANHO_MAXIMO: usize = 254;

/// O e-mail pronto para gravar, ou a mensagem para a tela.
///
/// A conferência é a mínima (um `@` com os dois lados, sem espaço): quem
/// digita um endereço incomum sabe o que está fazendo, e o erro mais comum é
/// colar outra coisa no campo.
pub fn validar(bruto: &str) -> Result<String, &'static str> {
    let e = bruto.trim();
    if e.is_empty() {
        return Err("informe o e-mail");
    }
    let mut partes = e.split('@');
    let forma = matches!(
        (partes.next(), partes.next(), partes.next()),
        (Some(local), Some(dominio), None) if !local.is_empty() && !dominio.is_empty()
    );
    if !forma || e.contains(char::is_whitespace) {
        return Err("o e-mail informado não parece um endereço");
    }
    if e.chars().count() > TAMANHO_MAXIMO {
        return Err("o e-mail é longo demais");
    }
    Ok(e.to_string())
}

/// O rótulo pedido, ou o padrão quando vazio. `None` = rótulo desconhecido.
pub fn rotulo(bruto: &str) -> Option<&'static str> {
    let r = bruto.trim();
    if r.is_empty() {
        return Some(ROTULOS[0]);
    }
    ROTULOS.into_iter().find(|x| *x == r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aceita_endereco_e_tira_espacos_das_pontas() {
        assert_eq!(validar("  Ana@Exemplo.com "), Ok("Ana@Exemplo.com".into()));
    }

    #[test]
    fn recusa_o_que_nao_e_endereco() {
        for t in ["", "ana", "@x.com", "ana@", "a@b@c", "ana maria@x.com"] {
            assert!(validar(t).is_err(), "{t}");
        }
        assert!(validar(&format!("{}@x.com", "a".repeat(260))).is_err());
    }

    #[test]
    fn rotulo_vazio_e_trabalho_e_desconhecido_e_recusado() {
        assert_eq!(rotulo(""), Some("trabalho"));
        assert_eq!(rotulo("pessoal"), Some("pessoal"));
        assert_eq!(rotulo("casa"), None);
    }
}
