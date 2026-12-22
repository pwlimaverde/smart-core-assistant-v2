//! O cursor da lista de contatos (plano 47, F1).
//!
//! A lista sai pela última interação, da mais nova para a mais antiga, e uma
//! mensagem que chega no meio da rolagem leva o contato para o topo. Por isso
//! o cursor guarda, além da posição, o instante em que a rolagem começou: a
//! última página devolve também quem se mexeu desde então. Sem isso, um contato
//! ainda não mostrado que recebesse mensagem sumiria da rolagem.
//!
//! O texto é opaco para o app: só posição e instantes, nenhum dado pessoal.

/// Onde a página anterior parou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorDaLista {
    /// Última interação do último contato devolvido (microssegundos UTC).
    pub interacao_micros: i64,
    /// Id do último contato devolvido (desempate).
    pub contato_id: i32,
    /// Quando a primeira página foi lida (microssegundos UTC).
    pub inicio_micros: i64,
}

const VERSAO: &str = "1";

impl CursorDaLista {
    /// O texto que viaja até o app.
    pub fn codificar(&self) -> String {
        format!(
            "{VERSAO}.{}.{}.{}",
            self.interacao_micros, self.contato_id, self.inicio_micros
        )
    }

    /// Lê o texto devolvido pelo app. `None` = não é um cursor nosso.
    pub fn decodificar(texto: &str) -> Option<Self> {
        let mut partes = texto.trim().split('.');
        if partes.next()? != VERSAO {
            return None;
        }
        let cursor = Self {
            interacao_micros: partes.next()?.parse().ok()?,
            contato_id: partes.next()?.parse().ok()?,
            inicio_micros: partes.next()?.parse().ok()?,
        };
        partes.next().is_none().then_some(cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vai_e_volta() {
        let c = CursorDaLista {
            interacao_micros: 1_766_000_000_123_456,
            contato_id: 42,
            inicio_micros: 1_766_000_100_000_000,
        };
        assert_eq!(CursorDaLista::decodificar(&c.codificar()), Some(c));
    }

    #[test]
    fn texto_estranho_nao_e_cursor() {
        for t in ["", "1", "1.2.3", "2.1.1.1", "1.a.1.1", "1.1.1.1.1"] {
            assert_eq!(CursorDaLista::decodificar(t), None, "{t}");
        }
    }
}
