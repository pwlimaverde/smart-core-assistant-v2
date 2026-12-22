//! O formato comum das duas fontes (arquivo e agenda do WhatsApp).

/// Um número de um contato a importar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumeroDeAgenda {
    /// Canônico: só dígitos, com DDI.
    pub telefone: String,
    /// Um dos [`crate::numero::ROTULOS`].
    pub rotulo: &'static str,
    /// A fonte o marca como o preferido (`PREF`, ou o `*` do Google).
    pub preferido: bool,
}

/// Um contato a importar (um cartão, ou uma linha da planilha): os números e o
/// nome como veio da fonte, com os espaços arrumados. Nome vazio é permitido no
/// arquivo (só o número); a agenda sempre traz nome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDeAgenda {
    pub nome: String,
    pub numeros: Vec<NumeroDeAgenda>,
}

impl ItemDeAgenda {
    /// Contato de um número só: é tudo o que a agenda do WhatsApp informa.
    pub fn de_um_numero(telefone: String, nome: String) -> Self {
        Self {
            nome,
            numeros: vec![NumeroDeAgenda {
                rotulo: crate::numero::rotulo_pela_forma(&telefone),
                telefone,
                preferido: false,
            }],
        }
    }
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
