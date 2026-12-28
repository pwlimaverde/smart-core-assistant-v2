//! Tira telefone, documento e e-mail do texto que vira vetor de busca.
//!
//! O provedor de embeddings não precisa deles para achar o assunto. Aqui não há
//! volta: o texto só serve para a busca, e o original segue inteiro para o robô, que
//! precisa confirmar os dados com o cliente.

const EMAIL: &str = "[e-mail]";
const NUMERO: &str = "[número]";

/// Telefone com DDD, CPF e CNPJ têm 10 dígitos ou mais; sem DDD, 8 ou 9 com hífen.
/// Quantidade, medida, data e preço ficam: são o assunto.
fn identifica_alguem(trecho: &str) -> bool {
    let digitos = trecho.chars().filter(char::is_ascii_digit).count();
    digitos >= 10 || (digitos >= 8 && trecho.contains('-') && !trecho.contains('/'))
}

fn e_email(palavra: &str) -> bool {
    palavra
        .split_once('@')
        .is_some_and(|(nome, dominio)| !nome.is_empty() && dominio.contains('.'))
}

pub fn mascarar_para_busca(texto: &str) -> String {
    let sem_email: String = texto
        .split_inclusive(char::is_whitespace)
        .map(|palavra| {
            if e_email(palavra) {
                let espaco = &palavra[palavra.trim_end().len()..];
                format!("{EMAIL}{espaco}")
            } else {
                palavra.to_string()
            }
        })
        .collect();

    let mut saida = String::with_capacity(sem_email.len());
    let mut resto = sem_email.as_str();
    while let Some(inicio) = resto.find(|c: char| c.is_ascii_digit()) {
        let (antes, numero) = resto.split_at(inicio);
        let fim = fim_do_numero(numero);
        saida.push_str(antes);
        saida.push_str(if identifica_alguem(&numero[..fim]) {
            NUMERO
        } else {
            &numero[..fim]
        });
        resto = &numero[fim..];
    }
    saida.push_str(resto);
    saida
}

/// Onde termina o número que começa em `texto`: dígitos com até dois sinais entre
/// eles, como em "(85) 99999-8888" e "529.982.247-25".
fn fim_do_numero(texto: &str) -> usize {
    let mut fim = 0;
    let mut sinais = 0;
    for (i, c) in texto.char_indices() {
        if c.is_ascii_digit() {
            fim = i + 1;
            sinais = 0;
        } else if matches!(c, ' ' | '.' | '-' | '/' | '(' | ')') && sinais < 2 {
            sinais += 1;
        } else {
            break;
        }
    }
    fim
}

#[cfg(test)]
mod testes {
    use super::mascarar_para_busca;

    #[test]
    fn dado_pessoal_nao_vai_para_a_busca() {
        for (texto, esperado) in [
            ("meu zap é (85) 90000-0000, ok?", "meu zap é ([número], ok?"),
            ("ligue +55 85 90000-0000", "ligue +[número]"),
            ("fone 90000-0000", "fone [número]"),
            ("CPF 529.982.247-25", "CPF [número]"),
            ("CNPJ 11.222.333/0001-81.", "CNPJ [número]."),
            (
                "mande em ana@exemplo.com.br por favor",
                "mande em [e-mail] por favor",
            ),
        ] {
            assert_eq!(mascarar_para_busca(texto), esperado);
        }
    }

    #[test]
    fn assunto_fica_inteiro() {
        for texto in [
            "",
            "5000 panfletos 10x15 para 12/12/2026",
            "custa R$ 1.234,56 ou 10000 por 800?",
            "ação às 14:30 na loja 2",
        ] {
            assert_eq!(mascarar_para_busca(texto), texto);
        }
    }
}
