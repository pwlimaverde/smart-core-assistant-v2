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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotulo_vazio_e_celular_e_desconhecido_e_recusado() {
        assert_eq!(rotulo(" "), Some("celular"));
        assert_eq!(rotulo("casa"), Some("casa"));
        assert_eq!(rotulo("fax"), None);
    }
}
