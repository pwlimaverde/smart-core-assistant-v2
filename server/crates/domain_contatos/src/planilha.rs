//! Leitura de CSV (`.csv`) de planilha, Google Contatos e Outlook (D-D10).
//!
//! - Separador detectado entre `,`, `;` e tab, pelo que dá o mesmo número
//!   de colunas nas primeiras linhas;
//! - aspas pela RFC 4180 (`""` é aspas literal; quebra de linha dentro de
//!   aspas é parte da célula);
//! - cabeçalho reconhecido por dicionário (pt-br e en, sem acento e sem
//!   maiúsculas). Sem coluna de nome ou de telefone reconhecida, a leitura
//!   devolve as colunas e até 3 linhas de amostra, e quem importa escolhe o
//!   mapeamento;
//! - célula com vários números separados por ` ::: ` (padrão do Google) é
//!   dividida;
//! - o tipo do número vem da coluna de tipo ao lado ("Phone 1 - Type") ou do
//!   próprio cabeçalho ("Business Phone"); fax fica de fora;
//! - e-mail e qualquer outra coluna são descartados (minimização);
//! - fórmula (`=HYPERLINK(...)`) é texto: nada é avaliado (D-D11).

use crate::leitura::{Coletor, Leitura, NumeroBruto};
use crate::{numero, texto};

/// Quantas linhas de amostra voltam quando é preciso escolher as colunas.
pub const LINHAS_DE_AMOSTRA: usize = 3;

/// Tamanho máximo de cada célula devolvida na amostra e nas colunas.
const TAMANHO_DA_CELULA_NA_AMOSTRA: usize = 80;

/// Colunas escolhidas por quem importa. Índices a partir de 0; `-1` =
/// ausente.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mapeamento {
    pub coluna_nome: i32,
    pub coluna_sobrenome: i32,
    pub colunas_telefone: Vec<i32>,
}

/// O resultado de ler um CSV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeituraCsv {
    Lida(Leitura),
    /// Cabeçalho sem nome ou telefone reconhecido: as colunas (a primeira
    /// linha) e a amostra das linhas seguintes, para a tela.
    PrecisaMapeamento {
        colunas: Vec<String>,
        amostra: Vec<Vec<String>>,
    },
}

/// O papel de uma coluna do cabeçalho.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Papel {
    Nome,
    Primeiro,
    Meio,
    Sobrenome,
    Telefone,
    Outro,
}

fn papel(cabecalho: &str) -> Papel {
    let c = texto::normalizar_rotulo(cabecalho);
    match c.as_str() {
        "nome" | "name" | "nome completo" | "full name" | "display name" | "nome de exibicao"
        | "nome do contato" | "contato" | "contact name" => return Papel::Nome,
        "first name" | "given name" | "primeiro nome" | "nome proprio" => return Papel::Primeiro,
        "middle name" | "additional name" | "nome do meio" | "segundo nome" => return Papel::Meio,
        "last name" | "family name" | "sobrenome" | "ultimo nome" | "surname" => {
            return Papel::Sobrenome
        }
        _ => {}
    }
    let palavras_de_telefone = ["telefone", "phone", "celular", "mobile", "fone", "whatsapp"];
    let nao_e_o_numero = ["type", "tipo", "label", "rotulo", "fax"];
    if (palavras_de_telefone.iter().any(|p| c.contains(p)) || c == "tel")
        && !nao_e_o_numero.iter().any(|p| c.contains(p))
    {
        return Papel::Telefone;
    }
    Papel::Outro
}

/// Lê o conteúdo de um CSV. `mapeamento` só é usado quando o cabeçalho não
/// foi reconhecido (a tela o manda depois de mostrar a amostra).
pub fn ler_csv(bytes: &[u8], mapeamento: Option<&Mapeamento>) -> LeituraCsv {
    let conteudo = texto::decodificar(bytes);
    let separador = detectar_separador(&conteudo);
    let registros = registros(&conteudo, separador);
    let Some((_, cabecalho)) = registros.first() else {
        return LeituraCsv::Lida(Leitura::default());
    };

    let papeis: Vec<Papel> = cabecalho.iter().map(|c| papel(c.as_str())).collect();
    let tem_telefone = papeis.contains(&Papel::Telefone);
    let tem_nome = papeis
        .iter()
        .any(|p| matches!(p, Papel::Nome | Papel::Primeiro | Papel::Sobrenome));

    if tem_telefone && tem_nome {
        return LeituraCsv::Lida(ler_pelo_cabecalho(&registros, &papeis));
    }
    match mapeamento {
        Some(m) if !m.colunas_telefone.is_empty() => {
            LeituraCsv::Lida(ler_pelo_mapeamento(&registros, m))
        }
        _ => LeituraCsv::PrecisaMapeamento {
            colunas: cabecalho.iter().map(|c| recortar(c.as_str())).collect(),
            amostra: registros
                .iter()
                .skip(1)
                .take(LINHAS_DE_AMOSTRA)
                .map(|(_, celulas)| celulas.iter().map(|c| recortar(c.as_str())).collect())
                .collect(),
        },
    }
}

fn recortar(celula: &str) -> String {
    celula
        .trim()
        .chars()
        .take(TAMANHO_DA_CELULA_NA_AMOSTRA)
        .collect()
}

/// Os números de uma célula (o Google junta vários com ` ::: `), com o tipo da
/// coluna ao lado; sem ele, o do cabeçalho.
fn numeros_da_celula(celula: &str, tipo: &str, cabecalho: &str) -> Vec<NumeroBruto> {
    let tipo = texto::normalizar_rotulo(tipo);
    if tipo.contains("fax") {
        return Vec::new();
    }
    let rotulo = numero::rotulo_do_texto(&tipo)
        .or_else(|| (!tipo.is_empty()).then_some("outro"))
        .or_else(|| numero::rotulo_do_texto(&texto::normalizar_rotulo(cabecalho)));
    celula
        .split(":::")
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .enumerate()
        .map(|(i, t)| NumeroBruto {
            texto: t.to_string(),
            rotulo,
            // O Google marca o principal com `* ` no tipo.
            preferido: i == 0 && tipo.starts_with('*'),
        })
        .collect()
}

/// O cabeçalho sem as palavras que separam o número do tipo dele: "Phone 1 -
/// Type" e "Phone 1 - Value" ficam iguais.
fn raiz_do_cabecalho(cabecalho: &str) -> String {
    texto::normalizar_rotulo(cabecalho)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| {
            !p.is_empty()
                && !["type", "tipo", "label", "rotulo", "value", "valor", "de"].contains(p)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A coluna que diz o tipo do número da coluna `telefone`, se houver.
fn coluna_do_tipo(cabecalho: &[String], telefone: usize) -> Option<usize> {
    let raiz = raiz_do_cabecalho(cabecalho.get(telefone)?);
    cabecalho.iter().enumerate().position(|(i, c)| {
        let nome = texto::normalizar_rotulo(c);
        i != telefone
            && ["type", "tipo", "label", "rotulo"]
                .iter()
                .any(|p| nome.contains(p))
            && raiz_do_cabecalho(c) == raiz
    })
}

fn celula(celulas: &[String], indice: usize) -> &str {
    celulas.get(indice).map(String::as_str).unwrap_or("").trim()
}

fn ler_pelo_cabecalho(registros: &[(u32, Vec<String>)], papeis: &[Papel]) -> Leitura {
    let indices = |alvo: Papel| -> Vec<usize> {
        papeis
            .iter()
            .enumerate()
            .filter(|(_, p)| **p == alvo)
            .map(|(i, _)| i)
            .collect()
    };
    let nome = indices(Papel::Nome);
    let primeiro = indices(Papel::Primeiro);
    let meio = indices(Papel::Meio);
    let sobrenome = indices(Papel::Sobrenome);
    let cabecalho: &[String] = registros.first().map(|(_, c)| c.as_slice()).unwrap_or(&[]);
    let telefones: Vec<(usize, Option<usize>)> = indices(Papel::Telefone)
        .into_iter()
        .map(|i| (i, coluna_do_tipo(cabecalho, i)))
        .collect();
    // "Nome" + "Sobrenome" sem "Primeiro nome": o "Nome" é o primeiro nome
    // (exportação traduzida do Google).
    let nome_e_primeiro = primeiro.is_empty() && !sobrenome.is_empty();

    let mut coletor = Coletor::default();
    for (linha, celulas) in registros.iter().skip(1) {
        if celulas.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let juntar = |grupos: &[&[usize]]| -> String {
            grupos
                .iter()
                .flat_map(|g| g.iter())
                .map(|&i| celula(celulas, i))
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let composto = if nome_e_primeiro {
            juntar(&[nome.as_slice(), meio.as_slice(), sobrenome.as_slice()])
        } else {
            juntar(&[primeiro.as_slice(), meio.as_slice(), sobrenome.as_slice()])
        };
        let nome_do_registro = if !nome_e_primeiro {
            let direto = juntar(&[&nome[..nome.len().min(1)]]);
            if direto.is_empty() {
                composto
            } else {
                direto
            }
        } else {
            composto
        };
        let numeros: Vec<NumeroBruto> = telefones
            .iter()
            .flat_map(|&(i, tipo)| {
                numeros_da_celula(
                    celula(celulas, i),
                    tipo.map(|t| celula(celulas, t)).unwrap_or(""),
                    celula(cabecalho, i),
                )
            })
            .collect();
        coletor.registro(*linha, &nome_do_registro, &numeros);
    }
    coletor.concluir()
}

fn ler_pelo_mapeamento(registros: &[(u32, Vec<String>)], m: &Mapeamento) -> Leitura {
    let indice = |i: i32| usize::try_from(i).ok();
    let telefones: Vec<usize> = m
        .colunas_telefone
        .iter()
        .filter_map(|&i| indice(i))
        .collect();
    let numeros_de = |celulas: &[String]| -> Vec<NumeroBruto> {
        telefones
            .iter()
            .flat_map(|&i| numeros_da_celula(celula(celulas, i), "", ""))
            .collect()
    };
    // A primeira linha é cabeçalho quando nenhuma das colunas de telefone
    // dela tem um número válido; senão o arquivo não tem cabeçalho.
    let pula_primeira = registros.first().is_some_and(|(_, celulas)| {
        !numeros_de(celulas)
            .iter()
            .any(|n| crate::telefone_br::do_texto(&n.texto).is_some())
    });

    let mut coletor = Coletor::default();
    for (linha, celulas) in registros.iter().skip(usize::from(pula_primeira)) {
        if celulas.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let nome = [indice(m.coluna_nome), indice(m.coluna_sobrenome)]
            .into_iter()
            .flatten()
            .map(|i| celula(celulas, i))
            .filter(|c| !c.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        coletor.registro(*linha, &nome, &numeros_de(celulas));
    }
    coletor.concluir()
}

/// O separador que dá o mesmo número de colunas (maior que 1) no maior
/// número das primeiras linhas. Empate fica com a vírgula.
fn detectar_separador(conteudo: &str) -> char {
    let amostra: String = conteudo.lines().take(20).collect::<Vec<_>>().join("\n");
    let mut melhor = (',', 0usize);
    for candidato in [',', ';', '\t'] {
        let linhas = registros(&amostra, candidato);
        let Some((_, primeira)) = linhas.first() else {
            continue;
        };
        let colunas = primeira.len();
        if colunas < 2 {
            continue;
        }
        let iguais = linhas.iter().filter(|(_, c)| c.len() == colunas).count();
        if iguais > melhor.1 {
            melhor = (candidato, iguais);
        }
    }
    melhor.0
}

/// Os registros do CSV pela RFC 4180: `(linha física onde começa, células)`.
fn registros(conteudo: &str, separador: char) -> Vec<(u32, Vec<String>)> {
    let mut saida = Vec::new();
    let mut celulas: Vec<String> = Vec::new();
    let mut atual = String::new();
    let mut entre_aspas = false;
    let mut linha: u32 = 1;
    let mut inicio: u32 = 1;
    let mut chars = conteudo.chars().peekable();
    while let Some(c) = chars.next() {
        if entre_aspas {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    atual.push('"');
                }
                '"' => entre_aspas = false,
                '\n' => {
                    linha += 1;
                    atual.push('\n');
                }
                _ => atual.push(c),
            }
            continue;
        }
        match c {
            '"' if atual.trim().is_empty() => {
                atual.clear();
                entre_aspas = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                celulas.push(std::mem::take(&mut atual));
                saida.push((inicio, std::mem::take(&mut celulas)));
                linha += 1;
                inicio = linha;
            }
            c if c == separador => celulas.push(std::mem::take(&mut atual)),
            _ => atual.push(c),
        }
    }
    if !atual.is_empty() || !celulas.is_empty() {
        celulas.push(atual);
        saida.push((inicio, celulas));
    }
    saida
        .into_iter()
        .filter(|(_, c)| !(c.len() == 1 && c[0].trim().is_empty()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lida(l: LeituraCsv) -> Leitura {
        match l {
            LeituraCsv::Lida(l) => l,
            outro => panic!("esperava leitura, veio {outro:?}"),
        }
    }

    fn pares(l: &Leitura) -> Vec<(String, String)> {
        l.itens
            .iter()
            .flat_map(|i| {
                i.numeros
                    .iter()
                    .map(|n| (i.nome.clone(), n.telefone.clone()))
            })
            .collect()
    }

    #[test]
    fn virgula_com_aspas_e_quebra_de_linha_na_celula() {
        let csv = "Nome,Telefone,Observação\r\n\
\"Silva, Ana\",(11) 98765-0001,\"linha 1\r\nlinha 2\"\r\n\
Bia,11 98765-0002,\"diz \"\"oi\"\"\"\r\n";
        let l = lida(ler_csv(csv.as_bytes(), None));
        assert_eq!(
            pares(&l),
            vec![
                ("Silva, Ana".into(), "5511987650001".into()),
                ("Bia".into(), "5511987650002".into()),
            ]
        );
        assert_eq!(l.registros, 2);
    }

    #[test]
    fn ponto_e_virgula_e_windows_1252() {
        // "Nome;Celular\nJoão;11987650003\nConceição;11987650004" em 1252.
        let mut csv = b"Nome;Celular\nJo".to_vec();
        csv.push(0xE3);
        csv.extend_from_slice(b"o;11987650003\nConcei");
        csv.extend_from_slice(&[0xE7, 0xE3]);
        csv.extend_from_slice(b"o;11987650004\n");
        let l = lida(ler_csv(&csv, None));
        assert_eq!(
            pares(&l),
            vec![
                ("João".into(), "5511987650003".into()),
                ("Conceição".into(), "5511987650004".into()),
            ]
        );
    }

    #[test]
    fn utf8_com_bom() {
        let mut csv = vec![0xEF, 0xBB, 0xBF];
        csv.extend_from_slice("Nome,Telefone\nJoão,11987650005\n".as_bytes());
        let l = lida(ler_csv(&csv, None));
        assert_eq!(pares(&l), vec![("João".into(), "5511987650005".into())]);
    }

    #[test]
    fn google_com_varios_numeros_na_celula() {
        let csv = "First Name,Middle Name,Last Name,E-mail 1 - Value,Phone 1 - Type,Phone 1 - Value,Phone 2 - Value\n\
Ana,Paula,Souza,ana@exemplo.com,Mobile,+55 11 98765-0006 ::: +55 11 3333-0007,\n";
        let l = lida(ler_csv(csv.as_bytes(), None));
        assert_eq!(
            pares(&l),
            vec![
                ("Ana Paula Souza".into(), "5511987650006".into()),
                ("Ana Paula Souza".into(), "551133330007".into()),
            ]
        );
    }

    #[test]
    fn tipo_pela_coluna_ao_lado_e_pelo_cabecalho() {
        let csv = "Name,Phone 1 - Label,Phone 1 - Value,Phone 2 - Label,Phone 2 - Value,Phone 3 - Label,Phone 3 - Value\n\
Ana,Work,11 3333-0001,* Mobile,11987650002,Work Fax,11 3333-0003\n";
        let l = lida(ler_csv(csv.as_bytes(), None));
        assert_eq!(l.itens.len(), 1);
        assert_eq!(
            l.itens[0]
                .numeros
                .iter()
                .map(|n| (n.rotulo, n.preferido))
                .collect::<Vec<_>>(),
            vec![("trabalho", false), ("celular", true)]
        );
        let csv = "Nome;Telefone comercial;Celular\nBia;11 3333-0004;11987650005\n";
        let l = lida(ler_csv(csv.as_bytes(), None));
        assert_eq!(l.itens[0].numeros[0].rotulo, "trabalho");
        assert_eq!(l.itens[0].numeros[1].rotulo, "celular");
    }

    #[test]
    fn outlook_mobile_phone() {
        let csv =
            "First Name,Last Name,Business Fax,Mobile Phone\nCaio,Lima,1133330000,11987650008\n";
        let l = lida(ler_csv(csv.as_bytes(), None));
        assert_eq!(
            pares(&l),
            vec![("Caio Lima".into(), "5511987650008".into())]
        );
    }

    #[test]
    fn nome_e_sobrenome_traduzidos() {
        let csv = "Nome;Sobrenome;Telefone\nDora;Alves;11987650009\n";
        let l = lida(ler_csv(csv.as_bytes(), None));
        assert_eq!(
            pares(&l),
            vec![("Dora Alves".into(), "5511987650009".into())]
        );
    }

    #[test]
    fn cabecalho_desconhecido_pede_mapeamento_com_amostra() {
        let csv =
            "col_a,col_b\nEdu,11987650010\nFabi,11987650011\nGil,11987650012\nHugo,11987650013\n";
        match ler_csv(csv.as_bytes(), None) {
            LeituraCsv::PrecisaMapeamento { colunas, amostra } => {
                assert_eq!(colunas, vec!["col_a", "col_b"]);
                assert_eq!(amostra.len(), 3);
                assert_eq!(amostra[0], vec!["Edu", "11987650010"]);
            }
            outro => panic!("esperava mapeamento, veio {outro:?}"),
        }
        let m = Mapeamento {
            coluna_nome: 0,
            coluna_sobrenome: -1,
            colunas_telefone: vec![1],
        };
        let l = lida(ler_csv(csv.as_bytes(), Some(&m)));
        assert_eq!(l.itens.len(), 4);
        assert_eq!(l.itens[0].nome, "Edu");
    }

    #[test]
    fn mapeamento_sem_cabecalho_usa_a_primeira_linha() {
        let csv = "Ivo;11987650014\nJu;11987650015\n";
        let m = Mapeamento {
            coluna_nome: 0,
            coluna_sobrenome: -1,
            colunas_telefone: vec![1],
        };
        let l = lida(ler_csv(csv.as_bytes(), Some(&m)));
        assert_eq!(l.itens.len(), 2);
    }

    #[test]
    fn formula_e_texto() {
        let csv = "Nome,Telefone\n\"=HYPERLINK(\"\"http://x\"\")\",11987650016\n";
        let l = lida(ler_csv(csv.as_bytes(), None));
        assert_eq!(l.itens[0].nome, "=HYPERLINK(\"http://x\")");
    }

    #[test]
    fn linha_sem_telefone_vira_erro_com_o_numero_da_linha() {
        let csv = "Nome,Telefone\nAna,123\n\nBia,\n";
        let l = lida(ler_csv(csv.as_bytes(), None));
        assert_eq!(l.itens.len(), 0);
        assert_eq!(l.sem_telefone, 2);
        assert_eq!(l.erros[0].linha, 2);
        assert_eq!(l.erros[1].linha, 4);
    }

    #[test]
    fn papeis_do_cabecalho() {
        assert_eq!(papel("Phone 1 - Type"), Papel::Outro);
        assert_eq!(papel("Phone 1 - Value"), Papel::Telefone);
        assert_eq!(papel("Business Fax"), Papel::Outro);
        assert_eq!(papel("Telefone Celular"), Papel::Telefone);
        assert_eq!(papel("E-mail"), Papel::Outro);
        assert_eq!(papel("NOME"), Papel::Nome);
    }
}
