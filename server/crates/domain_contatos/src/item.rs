//! O formato comum das duas fontes (arquivo e agenda do WhatsApp).

/// Um contato a importar: telefone canônico (só dígitos, com DDI) e o nome
/// como veio da fonte, com os espaços arrumados. Nome vazio é permitido no
/// arquivo (só o número); a agenda sempre traz nome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDeAgenda {
    pub telefone: String,
    pub nome: String,
}

/// Limite de `oraculo_contato.nome_contato` (`VARCHAR(100)`).
pub const TAMANHO_MAXIMO_DO_NOME: usize = 100;

/// Tira os espaços das pontas, junta os espaços internos repetidos e corta no
/// limite da coluna. É a forma usada para gravar e para comparar nomes (B-D3,
/// linha 4).
pub fn arrumar_nome(nome: &str) -> String {
    nome.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(TAMANHO_MAXIMO_DO_NOME)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arruma_espacos_e_corta() {
        assert_eq!(arrumar_nome("  Ana   Maria \t Souza "), "Ana Maria Souza");
        assert_eq!(arrumar_nome(""), "");
        assert_eq!(arrumar_nome(&"x".repeat(150)).chars().count(), 100);
    }
}
