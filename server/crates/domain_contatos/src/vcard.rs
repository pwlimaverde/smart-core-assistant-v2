//! Leitura de vCard (`.vcf`), versões 2.1, 3.0 e 4.0 (D-D1).
//!
//! O que se aproveita de cada cartão: o nome (`FN`, ou o `N` estruturado
//! quando falta `FN`) e os telefones (`TEL`, inclusive `item1.TEL`,
//! `TEL;CELL:` da 2.1 e `tel:` URI da 4.0; fax fica de fora). Todo o resto
//! (e-mail, endereço, aniversário, foto) é descartado: minimização (LGPD).
//!
//! Detalhes de formato tratados:
//! - linhas dobradas (continuação começa com espaço ou tab);
//! - `ENCODING=QUOTED-PRINTABLE` com quebra suave (`=` no fim) e `CHARSET`;
//! - escapes `\,`, `\;`, `\n` e `\\` da 3.0/4.0;
//! - propriedade desconhecida vira aviso contado; `PHOTO`, `LOGO` e `SOUND`
//!   são ignoradas sem aviso.

use crate::leitura::{Coletor, Leitura, NumeroBruto};
use crate::texto;

/// Lê o conteúdo de um arquivo vCard.
pub fn ler_vcard(bytes: &[u8]) -> Leitura {
    let conteudo = texto::decodificar(bytes);
    let mut coletor = Coletor::default();
    let mut atual: Option<Cartao> = None;
    for (numero, linha) in desdobrar(&conteudo) {
        if linha.trim().is_empty() {
            continue;
        }
        let Some(prop) = Propriedade::ler(&linha) else {
            if atual.is_some() {
                coletor.erro(numero, "linha fora do formato vCard");
            }
            continue;
        };
        match prop.nome.as_str() {
            "BEGIN" if prop.valor_bruto.trim().eq_ignore_ascii_case("VCARD") => {
                if let Some(aberto) = atual.take() {
                    coletor.erro(aberto.linha, "cartão sem END:VCARD");
                    aberto.fechar(&mut coletor);
                }
                atual = Some(Cartao::novo(numero));
            }
            "END" if prop.valor_bruto.trim().eq_ignore_ascii_case("VCARD") => {
                if let Some(fechado) = atual.take() {
                    fechado.fechar(&mut coletor);
                }
            }
            _ => match atual.as_mut() {
                Some(cartao) => cartao.aplicar(&prop, &mut coletor),
                None => coletor.erro(numero, "linha fora de um cartão"),
            },
        }
    }
    if let Some(aberto) = atual.take() {
        coletor.erro(aberto.linha, "cartão sem END:VCARD");
        aberto.fechar(&mut coletor);
    }
    coletor.concluir()
}

/// Propriedades conhecidas que não interessam: ignoradas sem aviso.
const CONHECIDAS: &[&str] = &[
    "VERSION",
    "PRODID",
    "UID",
    "REV",
    "EMAIL",
    "ADR",
    "LABEL",
    "ORG",
    "TITLE",
    "ROLE",
    "NOTE",
    "BDAY",
    "ANNIVERSARY",
    "URL",
    "PHOTO",
    "LOGO",
    "SOUND",
    "NICKNAME",
    "CATEGORIES",
    "GENDER",
    "KIND",
    "IMPP",
    "LANG",
    "TZ",
    "GEO",
    "MEMBER",
    "RELATED",
    "SOURCE",
    "KEY",
    "FBURL",
    "CALADRURI",
    "CALURI",
    "CLIENTPIDMAP",
    "XML",
    "MAILER",
    "SORT-STRING",
    "CLASS",
    "NAME",
    "PROFILE",
    "AGENT",
];

/// Junta as linhas dobradas. Devolve `(número da primeira linha física,
/// linha lógica)`.
fn desdobrar(conteudo: &str) -> Vec<(u32, String)> {
    let mut saida: Vec<(u32, String)> = Vec::new();
    // A linha lógica anterior terminou numa quebra suave de quoted-printable.
    let mut continua_qp = false;
    for (indice, fisica) in conteudo.split('\n').enumerate() {
        let fisica = fisica.strip_suffix('\r').unwrap_or(fisica);
        let numero = u32::try_from(indice + 1).unwrap_or(u32::MAX);
        let dobrada = fisica.starts_with(' ') || fisica.starts_with('\t');
        match saida.last_mut() {
            Some((_, anterior)) if continua_qp => {
                anterior.push_str(fisica.trim_start());
            }
            Some((_, anterior)) if dobrada => {
                anterior.push_str(&fisica[1..]);
            }
            _ => saida.push((numero, fisica.to_string())),
        }
        continua_qp = match saida.last_mut() {
            Some((_, linha)) if e_quoted_printable(linha) && linha.ends_with('=') => {
                linha.pop();
                true
            }
            _ => false,
        };
    }
    saida
}

/// A linha declara `QUOTED-PRINTABLE` nos parâmetros (antes do `:`)?
fn e_quoted_printable(linha: &str) -> bool {
    linha
        .split_once(':')
        .is_some_and(|(cabeca, _)| cabeca.to_ascii_uppercase().contains("QUOTED-PRINTABLE"))
}

/// Uma propriedade: nome (sem o grupo, em maiúsculas), parâmetros e o valor.
struct Propriedade {
    nome: String,
    parametros: Vec<String>,
    valor_bruto: String,
}

impl Propriedade {
    fn ler(linha: &str) -> Option<Self> {
        // O `:` que separa o valor é o primeiro fora de aspas.
        let mut entre_aspas = false;
        let mut corte = None;
        for (i, c) in linha.char_indices() {
            match c {
                '"' => entre_aspas = !entre_aspas,
                ':' if !entre_aspas => {
                    corte = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let corte = corte?;
        let (cabeca, valor) = (&linha[..corte], &linha[corte + 1..]);
        let mut partes = cabeca.split(';');
        let nome_com_grupo = partes.next()?.trim();
        let nome = nome_com_grupo
            .rsplit('.')
            .next()
            .unwrap_or(nome_com_grupo)
            .to_ascii_uppercase();
        if nome.is_empty() {
            return None;
        }
        Some(Self {
            nome,
            parametros: partes.map(|p| p.trim().to_ascii_uppercase()).collect(),
            valor_bruto: valor.to_string(),
        })
    }

    fn quoted_printable(&self) -> bool {
        self.parametros
            .iter()
            .any(|p| p == "QUOTED-PRINTABLE" || p == "ENCODING=QUOTED-PRINTABLE")
    }

    fn charset(&self) -> Option<&str> {
        self.parametros
            .iter()
            .find_map(|p| p.strip_prefix("CHARSET="))
            .map(|c| c.trim_matches('"'))
    }

    fn fax(&self) -> bool {
        self.parametros.iter().any(|p| p.contains("FAX"))
    }

    /// Os tipos declarados: `CELL` solto (2.1), `TYPE=CELL,VOICE` (3.0) ou
    /// `TYPE="cell,voice"` (4.0).
    fn tipos(&self) -> impl Iterator<Item = &str> {
        self.parametros
            .iter()
            .flat_map(|p| p.strip_prefix("TYPE=").unwrap_or(p).split(','))
            .map(|t| t.trim_matches(|c: char| c == '"' || c.is_whitespace()))
    }

    /// O rótulo do telefone. `CELL` vale mais: "celular do trabalho" é celular.
    fn rotulo(&self) -> Option<&'static str> {
        [("CELL", "celular"), ("WORK", "trabalho"), ("HOME", "casa")]
            .into_iter()
            .find(|(tipo, _)| self.tipos().any(|t| t == *tipo))
            .map(|(_, rotulo)| rotulo)
    }

    /// `PREF` (2.1 e 3.0) ou `PREF=1` (4.0).
    fn preferido(&self) -> bool {
        self.tipos().any(|t| t == "PREF" || t == "PREF=1")
    }

    /// O valor já decodificado (quoted-printable e charset), sem os escapes.
    fn valor(&self) -> String {
        if self.quoted_printable() {
            texto::decodificar_com_charset(&decodificar_qp(&self.valor_bruto), self.charset())
        } else {
            self.valor_bruto.clone()
        }
    }
}

/// Decodifica quoted-printable (`=C3=A3` → bytes). Sequência inválida fica
/// como veio.
fn decodificar_qp(valor: &str) -> Vec<u8> {
    let bytes = valor.as_bytes();
    let mut saida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                saida.push(b);
                i += 3;
                continue;
            }
        }
        saida.push(bytes[i]);
        i += 1;
    }
    saida
}

/// Separa por `;` não escapado e tira os escapes de cada parte.
fn partes_escapadas(valor: &str) -> Vec<String> {
    let mut partes = Vec::new();
    let mut atual = String::new();
    let mut chars = valor.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') | Some('N') => atual.push(' '),
                Some(outro) => atual.push(outro),
                None => {}
            },
            ';' => partes.push(std::mem::take(&mut atual)),
            _ => atual.push(c),
        }
    }
    partes.push(atual);
    partes
}

/// O cartão em leitura.
struct Cartao {
    linha: u32,
    nome_formatado: Option<String>,
    nome_estruturado: Option<String>,
    telefones: Vec<NumeroBruto>,
}

impl Cartao {
    fn novo(linha: u32) -> Self {
        Self {
            linha,
            nome_formatado: None,
            nome_estruturado: None,
            telefones: Vec::new(),
        }
    }

    fn aplicar(&mut self, prop: &Propriedade, coletor: &mut Coletor) {
        match prop.nome.as_str() {
            "FN" => {
                let valor = partes_escapadas(&prop.valor()).join(";");
                if !valor.trim().is_empty() {
                    self.nome_formatado = Some(valor);
                }
            }
            "N" => {
                // Sobrenome;Nome;Nome do meio;Prefixo;Sufixo
                let partes = partes_escapadas(&prop.valor());
                let pega = |i: usize| partes.get(i).map(|p| p.trim()).unwrap_or("");
                let nome = [pega(1), pega(2), pega(0)]
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !nome.is_empty() {
                    self.nome_estruturado = Some(nome);
                }
            }
            "TEL" => {
                if prop.fax() {
                    return;
                }
                let valor = prop.valor();
                let valor = valor.trim();
                // 4.0: `tel:+55-11-...;ext=2` — o ramal não faz parte do número.
                let sem_uri = valor
                    .strip_prefix("tel:")
                    .or_else(|| valor.strip_prefix("TEL:"))
                    .unwrap_or(valor);
                let numero = sem_uri.split(';').next().unwrap_or(sem_uri).trim();
                if !numero.is_empty() {
                    self.telefones.push(NumeroBruto {
                        texto: numero.to_string(),
                        rotulo: prop.rotulo(),
                        preferido: prop.preferido(),
                    });
                }
            }
            nome if nome.starts_with("X-") || CONHECIDAS.contains(&nome) => {}
            _ => coletor.campo_desconhecido(),
        }
    }

    fn fechar(self, coletor: &mut Coletor) {
        let nome = self
            .nome_formatado
            .or(self.nome_estruturado)
            .unwrap_or_default();
        coletor.registro(self.linha, &nome, &self.telefones);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn vcard_21_quoted_printable_e_tel_cell() {
        let vcf = "BEGIN:VCARD\r\n\
VERSION:2.1\r\n\
N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Concei=C3=A7=C3=A3o;Maria;;;\r\n\
FN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Maria Concei=C3=A7=\r\n\
=C3=A3o\r\n\
TEL;CELL:+55 11 98765-0001\r\n\
TEL;HOME;FAX:1133330000\r\n\
END:VCARD\r\n";
        let l = ler_vcard(vcf.as_bytes());
        assert_eq!(l.registros, 1);
        assert_eq!(
            pares(&l),
            vec![("Maria Conceição".into(), "5511987650001".into())]
        );
        assert_eq!(l.campos_desconhecidos, 0);
    }

    #[test]
    fn vcard_30_type_cell_grupo_e_linha_dobrada() {
        let vcf = "BEGIN:VCARD\n\
VERSION:3.0\n\
FN:Jo\n \u{e3}o da Silva\n\
item1.TEL;TYPE=CELL:(11) 98765-0002\n\
item1.X-ABLabel:celular\n\
TEL;TYPE=WORK,VOICE:11 3333-0003\n\
EMAIL;TYPE=INTERNET:fulano@exemplo.com\n\
END:VCARD\n";
        let l = ler_vcard(vcf.as_bytes());
        assert_eq!(
            pares(&l),
            vec![
                ("João da Silva".into(), "5511987650002".into()),
                ("João da Silva".into(), "551133330003".into()),
            ]
        );
    }

    #[test]
    fn vcard_40_tel_uri_e_nome_estruturado() {
        let vcf = "BEGIN:VCARD\n\
VERSION:4.0\n\
N:Souza;Ana;Paula;;\n\
TEL;VALUE=uri;TYPE=cell:tel:+55-11-98765-0004;ext=12\n\
END:VCARD\n";
        let l = ler_vcard(vcf.as_bytes());
        assert_eq!(
            pares(&l),
            vec![("Ana Paula Souza".into(), "5511987650004".into())]
        );
    }

    #[test]
    fn tres_numeros_com_rotulo_e_preferido() {
        let vcf = "BEGIN:VCARD\nVERSION:3.0\nFN:Ana Exemplo\n\
TEL;TYPE=HOME:11 3333-0001\n\
TEL;TYPE=WORK;TYPE=CELL:11 98765-0002\n\
TEL;TYPE=\"work,voice\";PREF=1:11 3333-0003\n\
END:VCARD\n\
BEGIN:VCARD\nVERSION:2.1\nFN:Bia\nTEL;CELL;PREF:11 98765-0004\nEND:VCARD\n";
        let l = ler_vcard(vcf.as_bytes());
        assert_eq!(l.itens.len(), 2);
        let n = &l.itens[0].numeros;
        assert_eq!(
            n.iter()
                .map(|n| (n.rotulo, n.preferido))
                .collect::<Vec<_>>(),
            vec![("casa", false), ("celular", false), ("trabalho", true)]
        );
        assert!(l.itens[1].numeros[0].preferido);
    }

    #[test]
    fn foto_ignorada_e_campo_desconhecido_contado() {
        let vcf = "BEGIN:VCARD\n\
VERSION:3.0\n\
FN:Bia\n\
PHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQSkZJRgABAQAAAQABAAD\n \
 AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n\
CAMPO-ESTRANHO:x\n\
TEL:11987650005\n\
END:VCARD\n";
        let l = ler_vcard(vcf.as_bytes());
        assert_eq!(pares(&l), vec![("Bia".into(), "5511987650005".into())]);
        assert_eq!(l.campos_desconhecidos, 1);
    }

    #[test]
    fn varios_cartoes_escape_e_cartao_sem_telefone() {
        let vcf = "BEGIN:VCARD\nVERSION:3.0\nFN:Loja\\, Centro\nTEL:11987650006\nEND:VCARD\n\
BEGIN:VCARD\nVERSION:3.0\nFN:Sem Número\nEND:VCARD\n\
BEGIN:VCARD\nVERSION:3.0\nFN:Duplicada\nTEL:+55 11 8765-0006\nEND:VCARD\n";
        let l = ler_vcard(vcf.as_bytes());
        assert_eq!(l.registros, 3);
        assert_eq!(
            pares(&l),
            vec![("Loja, Centro".into(), "5511987650006".into())]
        );
        assert_eq!(l.sem_telefone, 1);
        assert_eq!(l.duplicados, 1);
        assert_eq!(l.erros[0].linha, 6);
    }

    #[test]
    fn cartao_sem_end_e_reportado() {
        let vcf = "BEGIN:VCARD\nFN:Ana\nTEL:11987650007\n";
        let l = ler_vcard(vcf.as_bytes());
        assert_eq!(l.itens.len(), 1);
        assert_eq!(l.total_erros, 1);
        assert_eq!(l.erros[0].motivo, "cartão sem END:VCARD");
    }

    #[test]
    fn windows_1252_no_arquivo_inteiro() {
        let mut vcf = b"BEGIN:VCARD\nFN:Jo".to_vec();
        vcf.push(0xE3);
        vcf.extend_from_slice(b"o\nTEL:11987650008\nEND:VCARD\n");
        let l = ler_vcard(&vcf);
        assert_eq!(l.itens[0].nome, "João");
    }

    #[test]
    fn qp_invalido_fica_como_veio() {
        assert_eq!(decodificar_qp("a=ZZb=4"), b"a=ZZb=4".to_vec());
        assert_eq!(decodificar_qp("=41=42"), b"AB".to_vec());
    }
}
