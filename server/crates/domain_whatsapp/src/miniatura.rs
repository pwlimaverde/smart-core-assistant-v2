//! F5 do plano `bot-por-contato-e-miniatura` — a miniatura que o WhatsApp
//! manda junto com a imagem (`JPEGThumbnail`).
//!
//! A evolution-go repassa o `imageMessage` do whatsmeow como JSON: o campo
//! `bytes JPEGThumbnail = 16` do proto sai em base64 com o nome `JPEGThumbnail`
//! (o webhook só renomeia `URL`/`fileSHA256`/`fileEncSHA256`, ver
//! `webhook_ingress::translate_go_payload`). Payloads no formato da
//! Evolution API v2 (Baileys) usam `jpegThumbnail`; os dois são aceitos.
//!
//! São poucos KB de JPEG de baixa resolução: o chat mostra a miniatura enquanto
//! a imagem completa não baixa. Acima de [`LIMITE_BYTES`], ou se os bytes não
//! forem JPEG, a miniatura é descartada — nunca bloqueia a mensagem.

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine as _;

/// Maior miniatura aceita, em bytes decodificados. A do WhatsApp tem poucos KB;
/// acima disso não é miniatura, é imagem inteira mal etiquetada.
pub const LIMITE_BYTES: usize = 16 * 1024;

/// Assinatura de um JPEG (SOI + início do primeiro marcador).
const MAGICO_JPEG: [u8; 3] = [0xFF, 0xD8, 0xFF];

/// O que se tirou do sub-objeto da imagem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miniatura {
    /// O provedor não mandou miniatura.
    Ausente,
    /// JPEG válido, dentro do limite.
    Jpeg(Vec<u8>),
    /// Veio, mas não serve. O motivo é estável e vai para log (`debug`).
    Descartada(&'static str),
}

/// A miniatura do `imageMessage` (`sub` é o sub-objeto, não a mensagem toda).
pub fn da_imagem(sub: &serde_json::Value) -> Miniatura {
    let Some(texto) = sub
        .get("JPEGThumbnail")
        .or_else(|| sub.get("jpegThumbnail"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|t| !t.is_empty())
    else {
        return Miniatura::Ausente;
    };
    // Base64 de 16 KB tem ~21,8 mil caracteres: corta antes de decodificar um
    // campo enorme por engano.
    if texto.len() > LIMITE_BYTES.div_ceil(3) * 4 + 4 {
        return Miniatura::Descartada("grande_demais");
    }
    let Ok(bytes) = STANDARD
        .decode(texto)
        .or_else(|_| STANDARD_NO_PAD.decode(texto))
    else {
        return Miniatura::Descartada("base64_invalido");
    };
    if bytes.len() > LIMITE_BYTES {
        return Miniatura::Descartada("grande_demais");
    }
    if !bytes.starts_with(&MAGICO_JPEG) {
        return Miniatura::Descartada("nao_e_jpeg");
    }
    Miniatura::Jpeg(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn jpeg(tamanho: usize) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0];
        b.resize(tamanho, 0x11);
        b
    }

    #[test]
    fn campo_do_whatsmeow_e_da_evolution_api_sao_aceitos() {
        let b64 = STANDARD.encode(jpeg(1200));
        assert_eq!(
            da_imagem(&json!({ "JPEGThumbnail": b64 })),
            Miniatura::Jpeg(jpeg(1200))
        );
        assert_eq!(
            da_imagem(&json!({ "jpegThumbnail": b64 })),
            Miniatura::Jpeg(jpeg(1200))
        );
        // Sem padding também serve.
        let sem_padding = STANDARD_NO_PAD.encode(jpeg(1201));
        assert_eq!(
            da_imagem(&json!({ "JPEGThumbnail": sem_padding })),
            Miniatura::Jpeg(jpeg(1201))
        );
    }

    #[test]
    fn sem_campo_e_ausente() {
        assert_eq!(da_imagem(&json!({ "url": "http://x" })), Miniatura::Ausente);
        assert_eq!(
            da_imagem(&json!({ "JPEGThumbnail": "" })),
            Miniatura::Ausente
        );
        assert_eq!(
            da_imagem(&json!({ "JPEGThumbnail": 3 })),
            Miniatura::Ausente
        );
    }

    #[test]
    fn limite_de_16_kb_e_descarte_acima() {
        assert!(matches!(
            da_imagem(&json!({ "JPEGThumbnail": STANDARD.encode(jpeg(LIMITE_BYTES)) })),
            Miniatura::Jpeg(_)
        ));
        assert_eq!(
            da_imagem(&json!({ "JPEGThumbnail": STANDARD.encode(jpeg(LIMITE_BYTES + 1)) })),
            Miniatura::Descartada("grande_demais")
        );
        let enorme = "A".repeat(100_000);
        assert_eq!(
            da_imagem(&json!({ "JPEGThumbnail": enorme })),
            Miniatura::Descartada("grande_demais")
        );
    }

    #[test]
    fn bytes_que_nao_sao_jpeg_ou_base64_ruim_sao_descartados() {
        let png = STANDARD.encode([0x89, b'P', b'N', b'G', 0, 0]);
        assert_eq!(
            da_imagem(&json!({ "JPEGThumbnail": png })),
            Miniatura::Descartada("nao_e_jpeg")
        );
        assert_eq!(
            da_imagem(&json!({ "JPEGThumbnail": "@@@ não é base64" })),
            Miniatura::Descartada("base64_invalido")
        );
    }
}
