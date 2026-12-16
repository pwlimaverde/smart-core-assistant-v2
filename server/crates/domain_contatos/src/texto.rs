//! Codificação do arquivo e sinais de acento quebrado (D-D9).

/// Lê os bytes do arquivo como texto.
///
/// - BOM UTF-8 é removido;
/// - UTF-8 válido é lido como UTF-8;
/// - o resto é lido como Windows-1252 (a exportação do Excel em pt-br).
pub fn decodificar(bytes: &[u8]) -> String {
    let sem_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(sem_bom) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (texto, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(sem_bom);
            texto.into_owned()
        }
    }
}

/// Decodifica bytes com o `CHARSET` declarado (vCard 2.1). Sem charset, ou
/// com um desconhecido, segue a regra de [`decodificar`].
pub fn decodificar_com_charset(bytes: &[u8], charset: Option<&str>) -> String {
    let rotulo = charset.map(str::trim).filter(|c| !c.is_empty());
    match rotulo.and_then(|c| encoding_rs::Encoding::for_label(c.as_bytes())) {
        Some(codificacao) if codificacao != encoding_rs::UTF_8 => {
            let (texto, _) = codificacao.decode_without_bom_handling(bytes);
            texto.into_owned()
        }
        _ => decodificar(bytes),
    }
}

/// `true` quando o nome parece ter passado por decodificação errada: tem o
/// caractere de substituição (`U+FFFD`) ou o desenho de UTF-8 lido como
/// Latin-1 (`Ã©`, `Ã£`, `Ã§`, `Â`…).
pub fn acento_suspeito(nome: &str) -> bool {
    if nome.contains('\u{FFFD}') {
        return true;
    }
    let mut anterior: Option<char> = None;
    for c in nome.chars() {
        if matches!(anterior, Some('Ã') | Some('Â')) && ('\u{80}'..='\u{BF}').contains(&c) {
            return true;
        }
        anterior = Some(c);
    }
    false
}

/// Minúsculas, sem acento e com os espaços arrumados: a forma de comparar
/// cabeçalhos de planilha ("Número", "NUMERO" e "numero" são o mesmo).
pub fn normalizar_rotulo(texto: &str) -> String {
    let sem_acento: String = texto
        .trim_start_matches('\u{FEFF}')
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            '_' => ' ',
            outro => outro,
        })
        .collect();
    sem_acento.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_com_e_sem_bom() {
        assert_eq!(decodificar("João".as_bytes()), "João");
        let mut com_bom = vec![0xEF, 0xBB, 0xBF];
        com_bom.extend_from_slice("Conceição".as_bytes());
        assert_eq!(decodificar(&com_bom), "Conceição");
    }

    #[test]
    fn windows_1252_quando_nao_e_utf8() {
        // "João" e "Conceição" em Windows-1252.
        assert_eq!(decodificar(&[0x4A, 0x6F, 0xE3, 0x6F]), "João");
        assert_eq!(
            decodificar(&[0x43, 0x6F, 0x6E, 0x63, 0x65, 0x69, 0xE7, 0xE3, 0x6F]),
            "Conceição"
        );
    }

    #[test]
    fn charset_declarado() {
        assert_eq!(
            decodificar_com_charset(&[0x4A, 0x6F, 0xE3, 0x6F], Some("ISO-8859-1")),
            "João"
        );
        assert_eq!(
            decodificar_com_charset("João".as_bytes(), Some("UTF-8")),
            "João"
        );
        assert_eq!(decodificar_com_charset("João".as_bytes(), None), "João");
    }

    #[test]
    fn detecta_acento_quebrado() {
        assert!(acento_suspeito("JoÃ£o"));
        assert!(acento_suspeito("JosÃ©"));
        assert!(acento_suspeito("Jo\u{FFFD}o"));
        assert!(!acento_suspeito("João"));
        assert!(!acento_suspeito("Ãngela"));
    }

    #[test]
    fn rotulo_sem_acento_e_minusculo() {
        assert_eq!(
            normalizar_rotulo(" Número  do Telefone "),
            "numero do telefone"
        );
        assert_eq!(normalizar_rotulo("First_Name"), "first name");
    }
}
