//! Telefone digitado numa agenda ou planilha → telefone canônico (D-D4).
//!
//! A regra final é a de `domain_whatsapp::telefone::normalizar` (10–11
//! dígitos ganham o `55`; 12–15 ficam como estão). Antes dela, este módulo
//! tira o que as agendas costumam trazer e o `normalizar` não conhece:
//!
//! - `+`, espaços, parênteses, pontos e traços;
//! - o `00` de discagem internacional (`00 1 415…`);
//! - o prefixo de operadora de agendas antigas (`0 15 11 9…`, `0 21 11 9…`);
//! - o `0` de longa distância sem operadora (`0 11 9…`).
//!
//! Número com `+` ou `00` é internacional: já traz o DDI e não ganha `55`.

/// O telefone canônico, ou `None` quando o texto não pode ser um telefone.
pub fn do_texto(bruto: &str) -> Option<String> {
    let texto = bruto.trim();
    if texto.is_empty() {
        return None;
    }
    // Letra no meio (ramal "ext", texto livre) que não seja separador: o que
    // sobra de dígitos pode ser outro número. Só aceitamos separadores.
    if texto
        .chars()
        .any(|c| !(c.is_ascii_digit() || matches!(c, '+' | ' ' | '(' | ')' | '.' | '-' | '/')))
    {
        return None;
    }
    let digitos: String = texto.chars().filter(char::is_ascii_digit).collect();
    let mais = texto.starts_with('+');
    if mais {
        return internacional(&digitos);
    }
    if let Some(resto) = digitos.strip_prefix("00") {
        return internacional(resto);
    }
    if let Some(resto) = digitos.strip_prefix('0') {
        return match resto.len() {
            // 0 + DDD + número (longa distância sem operadora).
            10 | 11 => domain_whatsapp::telefone::normalizar(resto),
            // 0 + operadora (2 dígitos) + DDD + número.
            12 | 13 => domain_whatsapp::telefone::normalizar(&resto[2..]),
            _ => None,
        };
    }
    domain_whatsapp::telefone::normalizar(&digitos)
}

/// Número que já veio com DDI: aceito entre 8 e 15 dígitos (E.164), sem
/// prefixar o `55`.
fn internacional(digitos: &str) -> Option<String> {
    (8..=15)
        .contains(&digitos.len())
        .then(|| digitos.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mascara_e_ddi_brasileiro() {
        assert_eq!(
            do_texto("+55 (11) 98765-4321").as_deref(),
            Some("5511987654321")
        );
        assert_eq!(
            do_texto("(11) 98765-4321").as_deref(),
            Some("5511987654321")
        );
        assert_eq!(do_texto("11 3333.4444").as_deref(), Some("551133334444"));
        assert_eq!(do_texto("5511987654321").as_deref(), Some("5511987654321"));
    }

    #[test]
    fn prefixo_de_discagem_internacional() {
        assert_eq!(
            do_texto("00 55 11 98765 4321").as_deref(),
            Some("5511987654321")
        );
        assert_eq!(do_texto("+1 415 555 0123").as_deref(), Some("14155550123"));
        assert_eq!(do_texto("001 415 555 0123").as_deref(), Some("14155550123"));
    }

    #[test]
    fn prefixo_de_operadora_e_longa_distancia() {
        assert_eq!(
            do_texto("0 15 11 98765-4321").as_deref(),
            Some("5511987654321")
        );
        assert_eq!(
            do_texto("0 21 11 3333-4444").as_deref(),
            Some("551133334444")
        );
        assert_eq!(do_texto("011 98765-4321").as_deref(), Some("5511987654321"));
    }

    #[test]
    fn invalidos() {
        assert_eq!(do_texto(""), None);
        assert_eq!(do_texto("98765-4321"), None);
        assert_eq!(do_texto("ramal 123"), None);
        assert_eq!(do_texto("11 98765-4321 ext 2"), None);
        assert_eq!(do_texto("+12"), None);
        assert_eq!(do_texto("1234567890123456"), None);
    }
}
