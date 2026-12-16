//! CNPJ numérico e alfanumérico (plano 44, C0).
//!
//! Desde julho de 2026 a Receita Federal emite CNPJ com letras: as 12
//! primeiras posições (raiz e ordem) aceitam `0-9` e `A-Z`; os 2 dígitos
//! verificadores continuam numéricos. O cálculo do DV é o mesmo módulo 11 de
//! sempre, com o valor de cada caractere = código ASCII − 48 (`'0'` vale 0,
//! `'A'` vale 17) e pesos de 2 a 9 da direita para a esquerda. Para CNPJ só com
//! dígitos o resultado é idêntico ao algoritmo antigo.
//!
//! Conferido com o primeiro CNPJ alfanumérico divulgado, `00.000.000/E08G-12`.
//!
//! CNPJ é dado protegido quando identifica empresário individual (MEI): nada
//! aqui loga ou formata mensagens com o valor.

/// Quantidade de caracteres de um CNPJ sem máscara.
pub const TAMANHO: usize = 14;

/// Tira a máscara (`.`, `/`, `-` e espaços) e passa as letras para
/// maiúsculas. Devolve `Some` só quando o resultado tem o formato de CNPJ:
/// 12 caracteres `0-9`/`A-Z` seguidos de 2 dígitos. Não confere o DV — para
/// isso use [`valido`].
///
/// Qualquer outro caractere (acento, pontuação estranha) recusa a entrada:
/// adivinhar o que a pessoa quis digitar gravaria um documento que ninguém
/// informou.
pub fn normalizar(entrada: &str) -> Option<String> {
    let mut saida = String::with_capacity(TAMANHO);
    for c in entrada.chars() {
        if matches!(c, '.' | '/' | '-') || c.is_whitespace() {
            continue;
        }
        if !c.is_ascii_alphanumeric() {
            return None;
        }
        saida.push(c.to_ascii_uppercase());
    }
    formato_valido(&saida).then_some(saida)
}

/// `true` quando a entrada (com ou sem máscara, maiúsculas ou minúsculas) é
/// um CNPJ com dígitos verificadores corretos.
pub fn valido(entrada: &str) -> bool {
    let Some(cnpj) = normalizar(entrada) else {
        return false;
    };
    let valores: Vec<u32> = cnpj.bytes().map(|b| u32::from(b - b'0')).collect();
    // Sequência repetida (00000000000000, 11111111111111…) passa no módulo 11
    // mas não é CNPJ emitido.
    if valores.iter().all(|&v| v == valores[0]) {
        return false;
    }
    digito_verificador(&valores[..12]) == valores[12]
        && digito_verificador(&valores[..13]) == valores[13]
}

/// `true` quando o CNPJ (já normalizado ou não) tem alguma letra — útil para
/// decidir se a comparação pode ser feita só por dígitos.
pub fn tem_letra(entrada: &str) -> bool {
    entrada.chars().any(|c| c.is_ascii_alphabetic())
}

/// `00000000E08G12` → `00.000.000/E08G-12`. Fora do formato, devolve a
/// entrada como veio.
pub fn formatar(entrada: &str) -> String {
    match normalizar(entrada) {
        Some(c) => format!(
            "{}.{}.{}/{}-{}",
            &c[0..2],
            &c[2..5],
            &c[5..8],
            &c[8..12],
            &c[12..14]
        ),
        None => entrada.to_string(),
    }
}

fn formato_valido(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == TAMANHO
        && b[..12]
            .iter()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        && b[12..].iter().all(u8::is_ascii_digit)
}

/// Módulo 11 com pesos 2..9 repetidos da direita para a esquerda;
/// resto menor que 2 vira 0.
fn digito_verificador(base: &[u32]) -> u32 {
    let soma: u32 = base
        .iter()
        .rev()
        .zip((2..=9).cycle())
        .map(|(valor, peso)| valor * peso)
        .sum();
    let resto = soma % 11;
    if resto < 2 {
        0
    } else {
        11 - resto
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numerico_valido_com_e_sem_mascara() {
        assert!(valido("11222333000181"));
        assert!(valido("11.222.333/0001-81"));
        assert!(valido(" 11.222.333/0001-81 "));
    }

    #[test]
    fn numerico_com_dv_errado_e_recusado() {
        assert!(!valido("11222333000182"));
        assert!(!valido("11222333000191"));
    }

    #[test]
    fn alfanumerico_oficial_e_aceito() {
        // Primeiro CNPJ alfanumérico divulgado pela Receita.
        assert!(valido("00000000E08G12"));
        assert!(valido("00.000.000/E08G-12"));
        assert!(valido("12ABC34501DE35"));
    }

    #[test]
    fn alfanumerico_em_minusculas_normaliza_para_maiusculas() {
        assert_eq!(
            normalizar("00.000.000/e08g-12").as_deref(),
            Some("00000000E08G12")
        );
        assert!(valido("00.000.000/e08g-12"));
    }

    #[test]
    fn alfanumerico_com_dv_errado_e_recusado() {
        assert!(!valido("00000000E08G13"));
        assert!(!valido("00000000E08H12"));
    }

    #[test]
    fn letra_no_digito_verificador_e_recusada() {
        assert_eq!(normalizar("00000000E08G1A"), None);
        assert!(!valido("00000000E08G1A"));
    }

    #[test]
    fn sequencia_repetida_e_recusada() {
        assert!(!valido("00000000000000"));
        assert!(!valido("11111111111111"));
    }

    #[test]
    fn tamanho_errado_e_recusado() {
        assert_eq!(normalizar("1122233300018"), None);
        assert_eq!(normalizar("112223330001811"), None);
        assert_eq!(normalizar(""), None);
        assert!(!valido("1122233300018"));
    }

    #[test]
    fn caractere_estranho_recusa_a_entrada() {
        assert_eq!(normalizar("11.222.333/0001-8!"), None);
        assert_eq!(normalizar("11222333000É81"), None);
    }

    #[test]
    fn formata_numerico_e_alfanumerico() {
        assert_eq!(formatar("11222333000181"), "11.222.333/0001-81");
        assert_eq!(formatar("00000000e08g12"), "00.000.000/E08G-12");
        assert_eq!(formatar("abc"), "abc");
    }

    #[test]
    fn detecta_letra() {
        assert!(tem_letra("00000000E08G12"));
        assert!(!tem_letra("11.222.333/0001-81"));
    }
}
