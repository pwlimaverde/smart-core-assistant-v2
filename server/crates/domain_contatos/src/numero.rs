//! Os números do contato (plano 47, F4): rótulos e teto, sem I/O.

/// Teto de números por contato.
pub const TETO_NUMEROS: i64 = 10;

/// Rótulos aceitos; o primeiro é o padrão.
pub const ROTULOS: [&str; 4] = ["celular", "trabalho", "casa", "outro"];

/// O rótulo pedido, ou o padrão quando vazio. `None` = rótulo desconhecido.
pub fn rotulo(bruto: &str) -> Option<&'static str> {
    let r = bruto.trim();
    if r.is_empty() {
        return Some(ROTULOS[0]);
    }
    ROTULOS.into_iter().find(|x| *x == r)
}

/// O rótulo de um número que veio sem tipo: fixo brasileiro não é celular.
pub fn rotulo_pela_forma(telefone: &str) -> &'static str {
    let fixo_br = telefone.len() == 12
        && telefone.starts_with("55")
        && matches!(telefone.as_bytes()[4], b'2'..=b'5');
    if fixo_br {
        "outro"
    } else {
        "celular"
    }
}

/// O rótulo pelo que a fonte escreveu ("Mobile", "Work", "Telefone comercial").
/// `None` = nada reconhecido. `texto` já sem acento e em minúsculas.
pub fn rotulo_do_texto(texto: &str) -> Option<&'static str> {
    let tem = |palavras: &[&str]| palavras.iter().any(|p| texto.contains(p));
    if tem(&["mobile", "celular", "cell", "movel", "whatsapp", "iphone"]) {
        Some("celular")
    } else if tem(&["work", "trabalho", "business", "comercial", "empresa"]) {
        Some("trabalho")
    } else if tem(&["home", "casa", "residencia"]) {
        Some("casa")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotulo_vazio_e_celular_e_desconhecido_e_recusado() {
        assert_eq!(rotulo(" "), Some("celular"));
        assert_eq!(rotulo("casa"), Some("casa"));
        assert_eq!(rotulo("fax"), None);
    }

    #[test]
    fn rotulo_da_fonte_e_pela_forma() {
        assert_eq!(rotulo_do_texto("* mobile"), Some("celular"));
        assert_eq!(rotulo_do_texto("telefone comercial"), Some("trabalho"));
        assert_eq!(rotulo_do_texto("home"), Some("casa"));
        assert_eq!(rotulo_do_texto("telefone"), None);
        assert_eq!(rotulo_pela_forma("551133330000"), "outro");
        assert_eq!(rotulo_pela_forma("551187650000"), "celular");
        assert_eq!(rotulo_pela_forma("14155550123"), "celular");
    }
}
