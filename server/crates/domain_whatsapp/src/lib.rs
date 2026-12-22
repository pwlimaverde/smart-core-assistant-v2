use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod historico;
pub mod miniatura;
pub mod telefone;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum MediaType {
    Text,
    Image,
    Audio,
    Video,
    Document,
    Location,
    Sticker,
    Contact,
    /// P8 — enquete, lista e botões: as três mensagens interativas do WhatsApp.
    ///
    /// Caíam em [`MediaType::Other`] e chegavam ao chat VAZIAS: o ramo genérico
    /// procura `url`/`caption`, e nenhuma das três tem os dois. A pergunta da
    /// enquete e o texto do botão estão em campos próprios.
    Poll,
    List,
    Buttons,
    /// P8 — reação (emoji) a uma mensagem existente.
    ///
    /// Não é uma mensagem do thread: é um atributo da mensagem reagida, como no
    /// WhatsApp Web. Quem consome decide o que fazer — o worker aplica na
    /// mensagem alvo em vez de criar bolha nova.
    Reaction,
    Other(String),
}

/// P8 — uma reação: o emoji e a mensagem a que ele se refere.
///
/// `emoji` vazio é remoção: o WhatsApp manda `text: ""` quando a pessoa desfaz
/// a reação, e tratar isso como emoji vazio deixaria um rastro invisível na
/// bolha para sempre.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reacao {
    pub emoji: String,
    /// stanzaId da mensagem reagida.
    pub alvo_message_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedMessage {
    pub message_id: String,
    pub tenant_id: Uuid,
    pub instance_id: i32,
    /// Os dígitos de quem fala na conversa: o telefone ou, quando o provedor só
    /// mandou o LID, o próprio [`Self::lid`] (ver [`Self::sender_e_lid`]).
    pub sender: String,
    /// O identificador interno do WhatsApp (`…@lid`) da conversa, quando veio.
    /// Não é telefone. Com o telefone junto, é o par que liga os dois.
    #[serde(default)]
    pub lid: Option<String>,
    pub push_name: String,
    pub timestamp: DateTime<Utc>,
    pub media_type: MediaType,
    pub content: String,
    pub reply_to: Option<String>,
    pub is_from_me: bool,
    pub is_group: bool,
    /// Sub-objeto bruto da mídia (`imageMessage`/`audioMessage`/`videoMessage`/
    /// `documentMessage`) do webhook, quando a mensagem é de mídia. Presença deste
    /// campo é o sinal para o pipeline de mídia do worker (download/análise); em
    /// mensagens de texto é `None`. Mantém-se puro (sem I/O): é só o recorte do payload.
    pub media_payload: Option<serde_json::Value>,
    pub media_mime: Option<String>,
    pub media_file_size: Option<i64>,
    /// Texto que a pessoa realmente escreveu: corpo da mensagem de texto ou legenda
    /// de imagem/vídeo. `None` quando não há texto nenhum — caso em que `content`
    /// carrega um substituto técnico (a URL da CDN do WhatsApp, o nome do arquivo,
    /// coordenadas formatadas).
    ///
    /// Existe porque `content` não distingue os dois: um áudio sem legenda tem
    /// `content` = URL da CDN, e mandar essa URL à IA como se fosse a pergunta do
    /// cliente produz resposta sem sentido (e gasta token). Quem fala com a IA usa
    /// [`Self::texto_para_ia`]; quem grava o histórico segue usando `content`.
    pub legenda: Option<String>,
    /// P8 — o que não cabe em `content`: opções da enquete, itens da lista,
    /// rótulos dos botões, vCard do contato.
    ///
    /// Vai para `oraculo_mensagem.metadados` (a coluna existe desde a 0006 e a
    /// ingestão nunca escreveu nela). Sem isso a bolha de enquete mostra a
    /// pergunta e some com as alternativas.
    pub metadados: serde_json::Value,
    /// P8 — presente só quando a mensagem É uma reação.
    pub reacao: Option<Reacao>,
}

/// Grafias aceitas para o id da mensagem citada em `contextInfo`.
///
/// A evolution-go serializa o protobuf do WhatsApp com a tag `stanzaID` (conferido
/// nas tags JSON do binário em produção); `stanzaId` é a grafia de outros
/// provedores. Aceitar só uma fazia toda citação chegar sem vínculo.
const CHAVES_STANZA_ID: [&str; 2] = ["stanzaID", "stanzaId"];

/// Grafias do id dentro da `key` de uma reação (`MessageKey` do protobuf usa
/// `ID`; o formato antigo usava `id`).
const CHAVES_ID_DA_CHAVE: [&str; 2] = ["ID", "id"];

/// Primeiro texto não vazio entre as grafias dadas de um campo.
fn texto_com_grafias<'a>(obj: &'a serde_json::Value, chaves: &[&str]) -> Option<&'a str> {
    chaves.iter().find_map(|c| {
        obj.get(*c)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
    })
}

/// Extrai `mimetype` e `fileLength` do sub-objeto de mídia. O `fileLength` do
/// WhatsApp costuma vir como string (mas às vezes número), então tratamos os dois.
fn extrair_meta_midia(sub: &serde_json::Value) -> (Option<String>, Option<i64>) {
    let mime = sub
        .get("mimetype")
        .and_then(|m| m.as_str())
        .map(|s| s.to_string());
    let size = sub.get("fileLength").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
    });
    (mime, size)
}

/// Tamanho declarado (`fileLength`) do sub-objeto de mídia, em bytes.
///
/// O WhatsApp manda como string (`"123"`) ou número; ausente, vazio, negativo ou
/// não numérico vira `None` — quem decide trata como desconhecido e baixa, com a
/// checagem depois do download valendo como antes.
pub fn file_length_declarado(sub: &serde_json::Value) -> Option<u64> {
    let v = sub.get("fileLength")?;
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

/// O JID da conversa, com o telefone no lugar do LID quando o provedor o manda.
///
/// Conversas endereçadas por LID (`…@lid`) trazem no `remoteJid` um identificador
/// interno do WhatsApp, não o telefone — e cada LID virava um contato novo com
/// "telefone" de 14 ou 15 dígitos. O telefone vem no `remoteJidAlt`
/// (`…@s.whatsapp.net`); sem ele, fica o `remoteJid` como antes.
fn jid_do_chat(key: &serde_json::Value) -> &str {
    let remote_jid = key.get("remoteJid").and_then(|j| j.as_str()).unwrap_or("");
    let alternativo = key
        .get("remoteJidAlt")
        .and_then(|j| j.as_str())
        .unwrap_or("");
    if remote_jid.ends_with("@lid") && alternativo.ends_with("@s.whatsapp.net") {
        alternativo
    } else {
        remote_jid
    }
}

/// Os dígitos do LID da conversa, no `remoteJid` ou no alternativo.
fn lid_do_chat(key: &serde_json::Value) -> Option<String> {
    ["remoteJid", "remoteJidAlt"]
        .into_iter()
        .filter_map(|campo| key.get(campo).and_then(|j| j.as_str()))
        .find(|j| j.ends_with("@lid"))
        .map(telefone::do_jid)
        .filter(|l| !l.is_empty())
}

impl NormalizedMessage {
    /// O provedor não disse o telefone: `sender` é só o LID.
    pub fn sender_e_lid(&self) -> bool {
        self.lid.as_deref() == Some(self.sender.as_str())
    }

    pub fn parse(
        raw: &serde_json::Value,
        tenant_id: Uuid,
        instance_id: i32,
    ) -> Result<Self, String> {
        let data = raw
            .get("data")
            .ok_or_else(|| "Campo 'data' ausente no payload".to_string())?;
        let key = data
            .get("key")
            .ok_or_else(|| "Campo 'key' ausente em data".to_string())?;

        let message_id = key
            .get("id")
            .and_then(|id| id.as_str())
            .ok_or_else(|| "Campo 'id' ausente em key".to_string())?
            .to_string();

        let is_group = data
            .get("isGroup")
            .and_then(|g| g.as_bool())
            .unwrap_or(false);
        let remote_jid = jid_do_chat(key);

        let sender_jid = if is_group {
            data.get("participant")
                .and_then(|p| p.as_str())
                .or_else(|| key.get("participant").and_then(|p| p.as_str()))
                .unwrap_or(remote_jid)
        } else {
            remote_jid
        };

        // Pega apenas a parte numérica do remetente (regra única de F0).
        let sender = telefone::do_jid(sender_jid);

        if sender.is_empty() {
            return Err(
                "Identificador do remetente (sender/remoteJid) inválido ou vazio".to_string(),
            );
        }

        let lid = if is_group { None } else { lid_do_chat(key) };

        let push_name = data
            .get("pushName")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();

        // Segundos desde a época. Número na evolution-go; algumas versões da
        // Evolution mandam como texto. Ausente = horário da ingestão.
        let ts_sec = data
            .get("messageTimestamp")
            .and_then(|t| t.as_i64().or_else(|| t.as_str()?.trim().parse().ok()))
            .unwrap_or_else(|| Utc::now().timestamp());

        let timestamp = DateTime::<Utc>::from_timestamp(ts_sec, 0).unwrap_or_else(Utc::now);

        let is_from_me = key.get("fromMe").and_then(|f| f.as_bool()).unwrap_or(false);

        // Extrai o reply_to se houver
        let mut reply_to = None;
        if let Some(msg_obj) = data.get("message").and_then(|m| m.as_object()) {
            for val in msg_obj.values() {
                if let Some(ctx_info) = val.get("contextInfo") {
                    if let Some(stanza_id) = texto_com_grafias(ctx_info, &CHAVES_STANZA_ID) {
                        reply_to = Some(stanza_id.to_string());
                        break;
                    }
                }
            }
        }

        // Determina o tipo de mídia e conteúdo
        let mut media_type = MediaType::Text;
        let mut content = String::new();
        let mut media_payload: Option<serde_json::Value> = None;
        let mut media_mime: Option<String> = None;
        let mut media_file_size: Option<i64> = None;
        // Preenchido só nos ramos em que `content` vem de um campo textual escrito
        // pela pessoa (corpo do texto ou legenda) — nunca de URL/nome de arquivo.
        let mut legenda: Option<String> = None;
        // P8 — o que não cabe em `content`. Fica `{}` no caso comum.
        let mut metadados = serde_json::Map::new();
        let mut reacao: Option<Reacao> = None;

        if let Some(msg_obj) = data.get("message").and_then(|m| m.as_object()) {
            if let Some(text) = msg_obj.get("conversation").and_then(|t| t.as_str()) {
                media_type = MediaType::Text;
                content = text.to_string();
                legenda = Some(content.clone());
            } else if let Some(ext_text) = msg_obj.get("extendedTextMessage") {
                media_type = MediaType::Text;
                content = ext_text
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                legenda = Some(content.clone());
            } else if let Some(img) = msg_obj.get("imageMessage") {
                media_type = MediaType::Image;
                content = img
                    .get("caption")
                    .and_then(|c| c.as_str())
                    .unwrap_or("")
                    .to_string();
                if !content.is_empty() {
                    legenda = Some(content.clone());
                }
                let (mime, size) = extrair_meta_midia(img);
                media_payload = Some(img.clone());
                media_mime = mime;
                media_file_size = size;
            } else if let Some(audio) = msg_obj.get("audioMessage") {
                media_type = MediaType::Audio;
                let (mime, size) = extrair_meta_midia(audio);
                media_payload = Some(audio.clone());
                media_mime = mime;
                media_file_size = size;
            } else if let Some(video) = msg_obj.get("videoMessage") {
                media_type = MediaType::Video;
                content = video
                    .get("caption")
                    .and_then(|c| c.as_str())
                    .unwrap_or("")
                    .to_string();
                if !content.is_empty() {
                    legenda = Some(content.clone());
                }
                let (mime, size) = extrair_meta_midia(video);
                media_payload = Some(video.clone());
                media_mime = mime;
                media_file_size = size;
            } else if let Some(doc) = msg_obj.get("documentMessage") {
                media_type = MediaType::Document;
                content = doc
                    .get("title")
                    .or_else(|| doc.get("fileName"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                if content.is_empty() {
                    content = doc
                        .get("url")
                        .and_then(|u| u.as_str())
                        .unwrap_or("")
                        .to_string();
                }
                let (mime, size) = extrair_meta_midia(doc);
                media_payload = Some(doc.clone());
                media_mime = mime;
                media_file_size = size;
            } else if let Some(loc) = msg_obj.get("locationMessage") {
                media_type = MediaType::Location;
                let lat = loc
                    .get("degreesLatitude")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0);
                let lng = loc
                    .get("degreesLongitude")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0);
                content = format!("Latitude: {}, Longitude: {}", lat, lng);
            } else if let Some(sticker) = msg_obj.get("stickerMessage") {
                media_type = MediaType::Sticker;
                let (mime, size) = extrair_meta_midia(sticker);
                media_payload = Some(sticker.clone());
                media_mime = mime;
                media_file_size = size;
            } else if let Some(contact) = msg_obj.get("contactMessage") {
                media_type = MediaType::Contact;
                content = contact
                    .get("displayName")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string();
                // P8 — o vCard é o conteúdo útil: sem ele a bolha mostra um nome
                // e nenhum telefone, e o atendente não tem como ligar para quem
                // o cliente acabou de indicar.
                if let Some(vcard) = contact.get("vcard").and_then(|v| v.as_str()) {
                    metadados.insert("vcard".into(), serde_json::json!(vcard));
                }
            } else if let Some(contatos) = msg_obj
                .get("contactsArrayMessage")
                .and_then(|c| c.get("contacts"))
                .and_then(|c| c.as_array())
            {
                // Vários contatos de uma vez: o WhatsApp manda outro tipo, e ele
                // caía no ramo genérico com conteúdo vazio.
                media_type = MediaType::Contact;
                let nomes: Vec<&str> = contatos
                    .iter()
                    .filter_map(|c| c.get("displayName").and_then(|n| n.as_str()))
                    .collect();
                content = nomes.join(", ");
                metadados.insert("contatos".into(), serde_json::json!(contatos));
            } else if let Some(enquete) = msg_obj
                .get("pollCreationMessage")
                .or_else(|| msg_obj.get("pollCreationMessageV2"))
                .or_else(|| msg_obj.get("pollCreationMessageV3"))
            {
                // P8 — a pergunta da enquete está em `name`; as alternativas, em
                // `options[].optionName`. O ramo genérico procurava `url`/
                // `caption` e a bolha chegava vazia.
                media_type = MediaType::Poll;
                content = enquete
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string();
                let opcoes: Vec<&str> = enquete
                    .get("options")
                    .and_then(|o| o.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|o| o.get("optionName").and_then(|n| n.as_str()))
                            .collect()
                    })
                    .unwrap_or_default();
                metadados.insert("opcoes".into(), serde_json::json!(opcoes));
                if let Some(qtd) = enquete.get("selectableOptionsCount") {
                    metadados.insert("escolhas_permitidas".into(), qtd.clone());
                }
                // A pergunta É texto escrito pela pessoa: vale para a IA.
                if !content.is_empty() {
                    legenda = Some(content.clone());
                }
            } else if let Some(lista) = msg_obj.get("listMessage") {
                media_type = MediaType::List;
                content = lista
                    .get("title")
                    .or_else(|| lista.get("description"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                if let Some(botao) = lista.get("buttonText").and_then(|b| b.as_str()) {
                    metadados.insert("botao".into(), serde_json::json!(botao));
                }
                if let Some(desc) = lista.get("description").and_then(|d| d.as_str()) {
                    metadados.insert("descricao".into(), serde_json::json!(desc));
                }
                // Os itens ficam aninhados em `sections[].rows[]`; achatar aqui
                // poupa a tela (e a IA) de conhecer o formato do provedor.
                let itens: Vec<serde_json::Value> = lista
                    .get("sections")
                    .and_then(|s| s.as_array())
                    .map(|secoes| {
                        secoes
                            .iter()
                            .filter_map(|s| s.get("rows").and_then(|r| r.as_array()))
                            .flatten()
                            .map(|linha| {
                                serde_json::json!({
                                    "titulo": linha.get("title").and_then(|t| t.as_str()).unwrap_or(""),
                                    "descricao": linha.get("description").and_then(|d| d.as_str()).unwrap_or(""),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                metadados.insert("itens".into(), serde_json::json!(itens));
                if !content.is_empty() {
                    legenda = Some(content.clone());
                }
            } else if let Some(botoes) = msg_obj.get("buttonsMessage") {
                media_type = MediaType::Buttons;
                content = botoes
                    .get("contentText")
                    .or_else(|| botoes.get("text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                let rotulos: Vec<&str> = botoes
                    .get("buttons")
                    .and_then(|b| b.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|b| {
                                b.get("buttonText")
                                    .and_then(|t| t.get("displayText"))
                                    .and_then(|t| t.as_str())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                metadados.insert("botoes".into(), serde_json::json!(rotulos));
                if let Some(rodape) = botoes.get("footerText").and_then(|f| f.as_str()) {
                    metadados.insert("rodape".into(), serde_json::json!(rodape));
                }
                if !content.is_empty() {
                    legenda = Some(content.clone());
                }
            } else if let Some(r) = msg_obj
                .get("reactionMessage")
                .or_else(|| msg_obj.get("reactMessage"))
            {
                // P8 — reação não é bolha nova: é atributo da mensagem reagida.
                // O alvo vem em `key.ID` (a evolution-go serializa o protobuf do
                // WhatsApp) ou `key.id` (outros provedores); sem ele não há o que marcar, e a
                // reação é descartada em vez de virar uma linha solta no chat.
                media_type = MediaType::Reaction;
                let emoji = r
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                content = emoji.clone();
                if let Some(alvo) = r
                    .get("key")
                    .and_then(|k| texto_com_grafias(k, &CHAVES_ID_DA_CHAVE))
                {
                    reacao = Some(Reacao {
                        emoji,
                        alvo_message_id: alvo.to_string(),
                    });
                }
            } else {
                // Outro formato desconhecido
                for (key, val) in msg_obj {
                    if key.ends_with("Message") {
                        let name = key.strip_suffix("Message").unwrap_or(key).to_lowercase();
                        media_type = MediaType::Other(name);
                        content = val
                            .get("url")
                            .or_else(|| val.get("caption"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        break;
                    }
                }
            }
        }

        Ok(Self {
            message_id,
            tenant_id,
            instance_id,
            sender,
            lid,
            push_name,
            timestamp,
            media_type,
            content,
            reply_to,
            is_from_me,
            is_group,
            media_payload,
            media_mime,
            media_file_size,
            legenda,
            metadados: serde_json::Value::Object(metadados),
            reacao,
        })
    }

    /// Texto a enviar para a IA (resposta do bot, análise de sentimento), ou `None`
    /// quando a mensagem não tem texto algum — mídia sem legenda, sticker,
    /// localização. Nesses casos não há pergunta a responder: chamar a IA com o
    /// substituto técnico de `content` (URL da CDN) só gastaria token e produziria
    /// resposta fora de contexto.
    pub fn texto_para_ia(&self) -> Option<&str> {
        self.legenda
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fl(v: serde_json::Value) -> Option<u64> {
        file_length_declarado(&v)
    }

    #[test]
    fn file_length_declarado_aceita_numero_e_string() {
        assert_eq!(fl(json!({ "fileLength": 1234 })), Some(1234));
        assert_eq!(fl(json!({ "fileLength": "1234" })), Some(1234));
        assert_eq!(fl(json!({ "fileLength": " 77 " })), Some(77));
    }

    #[test]
    fn file_length_declarado_ausente_ou_invalido_e_none() {
        assert_eq!(fl(json!({ "mimetype": "video/mp4" })), None);
        assert_eq!(fl(json!({ "fileLength": null })), None);
        assert_eq!(fl(json!({ "fileLength": "" })), None);
        assert_eq!(fl(json!({ "fileLength": "abc" })), None);
        assert_eq!(fl(json!({ "fileLength": -5 })), None);
        assert_eq!(fl(serde_json::Value::Null), None);
    }

    #[test]
    fn test_parse_text_message() {
        let payload = json!({
            "data": {
                "key": {
                    "remoteJid": "5511999998888@s.whatsapp.net",
                    "fromMe": false,
                    "id": "MSG1234"
                },
                "pushName": "João Silva",
                "messageTimestamp": 1719260000,
                "message": {
                    "conversation": "Olá, tudo bem?"
                }
            }
        });

        let tenant_id = Uuid::new_v4();
        let msg = NormalizedMessage::parse(&payload, tenant_id, 42).unwrap();

        assert_eq!(msg.message_id, "MSG1234");
        assert_eq!(msg.sender, "5511999998888");
        assert_eq!(msg.push_name, "João Silva");
        assert_eq!(msg.media_type, MediaType::Text);
        assert_eq!(msg.content, "Olá, tudo bem?");
        assert!(!msg.is_from_me);
        assert!(!msg.is_group);
        assert_eq!(msg.reply_to, None);
    }

    /// Conversa endereçada por LID: o telefone vem no `remoteJidAlt`.
    ///
    /// Sem isto, os dígitos do LID viravam o "telefone" e cada conversa de teste
    /// criou um contato novo (relatório de migração da Ecoprint, 27/09).
    #[test]
    fn conversa_por_lid_usa_o_telefone_do_jid_alternativo() {
        let payload = json!({
            "data": {
                "key": {
                    "remoteJid": "82506422431828@lid",
                    "remoteJidAlt": "558899990000@s.whatsapp.net",
                    "fromMe": false,
                    "id": "MSG-LID"
                },
                "message": { "conversation": "teste" }
            }
        });

        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();

        assert_eq!(msg.sender, "558899990000");
        assert_eq!(msg.lid.as_deref(), Some("82506422431828"));
        assert!(!msg.sender_e_lid());
    }

    /// Sem o alternativo, o comportamento anterior continua (não inventa número).
    #[test]
    fn conversa_por_lid_sem_alternativo_mantem_o_jid() {
        let payload = json!({
            "data": {
                "key": { "remoteJid": "82506422431828@lid", "remoteJidAlt": "", "id": "M" },
                "message": { "conversation": "x" }
            }
        });

        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();

        assert_eq!(msg.sender, "82506422431828");
        assert!(msg.sender_e_lid(), "a origem segue marcada: não é telefone");
    }

    /// Conversa já por telefone: o alternativo (que seria o LID) não troca nada.
    #[test]
    fn conversa_por_telefone_ignora_o_alternativo() {
        let payload = json!({
            "data": {
                "key": {
                    "remoteJid": "558899990000@s.whatsapp.net",
                    "remoteJidAlt": "82506422431828@lid",
                    "id": "M"
                },
                "message": { "conversation": "x" }
            }
        });

        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();

        assert_eq!(msg.sender, "558899990000");
        assert_eq!(msg.lid.as_deref(), Some("82506422431828"));
        assert!(!msg.sender_e_lid());
    }

    #[test]
    fn citacao_da_evolution_go_usa_stanza_id_com_d_maiusculo() {
        // Formato do payload da evolution-go (tag JSON `stanzaID` do protobuf do
        // WhatsApp). Ids, texto e número são fictícios.
        let payload = payload_com_message(json!({
            "extendedTextMessage": {
                "text": "Respondendo aqui",
                "contextInfo": {
                    "stanzaID": "3EB0CITADA0001",
                    "participant": "5500000000000@s.whatsapp.net",
                    "quotedMessage": { "conversation": "texto citado" }
                }
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.reply_to.as_deref(), Some("3EB0CITADA0001"));
        assert_eq!(msg.content, "Respondendo aqui");
    }

    #[test]
    fn citacao_aceita_as_duas_grafias_e_ignora_vazio() {
        let com = |ctx: serde_json::Value| {
            let payload = payload_com_message(json!({
                "extendedTextMessage": { "text": "oi", "contextInfo": ctx }
            }));
            NormalizedMessage::parse(&payload, Uuid::new_v4(), 1)
                .unwrap()
                .reply_to
        };
        assert_eq!(
            com(json!({ "stanzaId": "ABC" })).as_deref(),
            Some("ABC"),
            "grafia antiga continua valendo"
        );
        assert_eq!(com(json!({ "stanzaID": "XYZ" })).as_deref(), Some("XYZ"));
        assert_eq!(
            com(json!({ "stanzaID": "" })),
            None,
            "id vazio não é citação"
        );
        assert_eq!(com(json!({})), None);
    }

    #[test]
    fn reacao_da_evolution_go_aponta_pelo_key_id_maiusculo() {
        let payload = payload_com_message(json!({
            "reactionMessage": {
                "text": "👍",
                "key": { "remoteJID": "5500000000000@s.whatsapp.net", "fromMe": false, "ID": "3EB0ALVO0001" }
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        let reacao = msg.reacao.expect("reação sem alvo");
        assert_eq!(reacao.alvo_message_id, "3EB0ALVO0001");
    }

    #[test]
    fn test_parse_image_message_with_reply() {
        let payload = json!({
            "data": {
                "key": {
                    "remoteJid": "5511999998888@s.whatsapp.net",
                    "fromMe": true,
                    "id": "MSG5678"
                },
                "pushName": "João Silva",
                "messageTimestamp": 1719260000,
                "message": {
                    "imageMessage": {
                        "url": "http://example.com/image.jpg",
                        "caption": "Olha essa foto",
                        "contextInfo": {
                            "stanzaId": "MSG1234"
                        }
                    }
                }
            }
        });

        let tenant_id = Uuid::new_v4();
        let msg = NormalizedMessage::parse(&payload, tenant_id, 42).unwrap();

        assert_eq!(msg.message_id, "MSG5678");
        assert_eq!(msg.media_type, MediaType::Image);
        assert_eq!(msg.content, "Olha essa foto");
        assert!(msg.is_from_me);
        assert_eq!(msg.reply_to, Some("MSG1234".to_string()));
    }

    fn payload_com_message(message: serde_json::Value) -> serde_json::Value {
        json!({
            "data": {
                "key": {
                    "remoteJid": "5511999998888@s.whatsapp.net",
                    "fromMe": false,
                    "id": "MSGID"
                },
                "pushName": "Fulano",
                "messageTimestamp": 1719260000,
                "message": message
            }
        })
    }

    #[test]
    fn parse_falha_quando_campo_data_esta_ausente() {
        let payload = json!({});
        let err = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap_err();
        assert!(err.contains("data"));
    }

    #[test]
    fn parse_falha_quando_campo_key_esta_ausente() {
        let payload = json!({ "data": {} });
        let err = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap_err();
        assert!(err.contains("key"));
    }

    #[test]
    fn parse_falha_quando_campo_id_esta_ausente_em_key() {
        let payload = json!({
            "data": {
                "key": { "remoteJid": "5511999998888@s.whatsapp.net" }
            }
        });
        let err = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap_err();
        assert!(err.contains("id"));
    }

    #[test]
    fn parse_falha_quando_remetente_e_vazio() {
        let payload = json!({
            "data": {
                "key": { "remoteJid": "", "id": "MSG1" }
            }
        });
        let err = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap_err();
        assert!(err.contains("remetente") || err.contains("sender"));
    }

    #[test]
    fn parse_mensagem_de_grupo_usa_participant_como_remetente() {
        let payload = json!({
            "data": {
                "key": {
                    "remoteJid": "12036300@g.us",
                    "fromMe": false,
                    "id": "MSGGRP",
                    "participant": "5511977776666@s.whatsapp.net"
                },
                "isGroup": true,
                "message": { "conversation": "oi grupo" }
            }
        });
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert!(msg.is_group);
        assert_eq!(msg.sender, "5511977776666");
    }

    #[test]
    fn parse_mensagem_de_grupo_sem_participant_cai_no_remote_jid() {
        let payload = json!({
            "data": {
                "key": {
                    "remoteJid": "12036300@g.us",
                    "fromMe": false,
                    "id": "MSGGRP2"
                },
                "isGroup": true,
                "message": { "conversation": "oi grupo" }
            }
        });
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.sender, "12036300");
    }

    #[test]
    fn parse_extended_text_message() {
        let payload = payload_com_message(json!({
            "extendedTextMessage": { "text": "texto estendido" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Text);
        assert_eq!(msg.content, "texto estendido");
    }

    #[test]
    fn parse_image_message_sem_caption_cai_para_url() {
        let payload = payload_com_message(json!({
            "imageMessage": { "url": "http://example.com/img.jpg" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Image);
        assert_eq!(msg.content, ""); // URL não é mais copiada para content
    }

    #[test]
    fn parse_audio_message_usa_url_como_conteudo() {
        let payload = payload_com_message(json!({
            "audioMessage": { "url": "http://example.com/audio.ogg" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Audio);
        assert_eq!(msg.content, ""); // URL não é mais copiada para content
    }

    #[test]
    fn parse_audio_preenche_media_payload_mime_e_tamanho() {
        let payload = payload_com_message(json!({
            "audioMessage": {
                "url": "http://example.com/audio.ogg",
                "mimetype": "audio/ogg; codecs=opus",
                "fileLength": "20480"
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Audio);
        assert!(msg.media_payload.is_some());
        assert_eq!(msg.media_mime.as_deref(), Some("audio/ogg; codecs=opus"));
        assert_eq!(msg.media_file_size, Some(20480));
    }

    #[test]
    fn parse_image_preenche_media_payload_com_file_length_numerico() {
        let payload = payload_com_message(json!({
            "imageMessage": {
                "url": "http://example.com/img.jpg",
                "caption": "foto",
                "mimetype": "image/jpeg",
                "fileLength": 51200
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Image);
        assert_eq!(msg.media_mime.as_deref(), Some("image/jpeg"));
        assert_eq!(msg.media_file_size, Some(51200));
        // O sub-objeto bruto é preservado inteiro para o download posterior.
        assert_eq!(
            msg.media_payload
                .as_ref()
                .and_then(|p| p.get("caption"))
                .and_then(|c| c.as_str()),
            Some("foto")
        );
    }

    #[test]
    fn parse_texto_nao_preenche_media_payload() {
        let payload = payload_com_message(json!({ "conversation": "só texto" }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert!(msg.media_payload.is_none());
        assert!(msg.media_mime.is_none());
        assert!(msg.media_file_size.is_none());
    }

    #[test]
    fn parse_video_message_com_caption() {
        let payload = payload_com_message(json!({
            "videoMessage": { "caption": "olha o video", "url": "http://x/v.mp4" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Video);
        assert_eq!(msg.content, "olha o video");
    }

    #[test]
    fn parse_video_message_sem_caption_cai_para_url() {
        let payload = payload_com_message(json!({
            "videoMessage": { "url": "http://x/v.mp4" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Video);
        assert_eq!(msg.content, ""); // URL não é mais copiada para content
    }

    #[test]
    fn parse_document_message_usa_title_quando_presente() {
        let payload = payload_com_message(json!({
            "documentMessage": {
                "title": "Contrato.pdf",
                "fileName": "outro_nome.pdf",
                "url": "http://x/doc.pdf"
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Document);
        assert_eq!(msg.content, "Contrato.pdf");
    }

    #[test]
    fn parse_document_message_sem_title_usa_file_name() {
        let payload = payload_com_message(json!({
            "documentMessage": { "fileName": "outro_nome.pdf", "url": "http://x/doc.pdf" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.content, "outro_nome.pdf");
    }

    #[test]
    fn parse_document_message_sem_title_nem_file_name_cai_para_url() {
        let payload = payload_com_message(json!({
            "documentMessage": { "url": "http://x/doc.pdf" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.content, "http://x/doc.pdf");
    }

    #[test]
    fn parse_location_message_formata_latitude_e_longitude() {
        let payload = payload_com_message(json!({
            "locationMessage": { "degreesLatitude": -23.5, "degreesLongitude": -46.6 }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Location);
        assert_eq!(msg.content, "Latitude: -23.5, Longitude: -46.6");
    }

    #[test]
    fn parse_sticker_message() {
        let payload = payload_com_message(json!({
            "stickerMessage": { "url": "http://x/sticker.webp" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Sticker);
        assert_eq!(msg.content, ""); // URL não é mais copiada para content
    }

    #[test]
    fn parse_contact_message_usa_display_name() {
        let payload = payload_com_message(json!({
            "contactMessage": { "displayName": "Maria" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Contact);
        assert_eq!(msg.content, "Maria");
    }

    #[test]
    fn parse_tipo_desconhecido_cai_em_media_type_other() {
        // O exemplo era `reactionMessage`, que a P8 passou a tratar. Um tipo
        // que o WhatsApp ainda não inventou serve melhor: o ramo genérico existe
        // justamente para o que chegar depois de nós.
        let payload = payload_com_message(json!({
            "hologramMessage": { "caption": "👍" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Other("hologram".to_string()));
        assert_eq!(msg.content, "👍");
    }

    // ------------------------------------------------------------------ P8
    //
    // Enquete, lista, botões, reação e contato caíam todos em `Other` com
    // conteúdo vazio: o ramo genérico procura `url`/`caption`, e nenhum desses
    // tipos tem os dois.

    #[test]
    fn parse_enquete_traz_pergunta_e_alternativas() {
        let payload = payload_com_message(json!({
            "pollCreationMessage": {
                "name": "Qual horário fica melhor?",
                "options": [
                    { "optionName": "Manhã" },
                    { "optionName": "Tarde" }
                ],
                "selectableOptionsCount": 1
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Poll);
        assert_eq!(msg.content, "Qual horário fica melhor?");
        assert_eq!(
            msg.metadados.get("opcoes").unwrap(),
            &json!(["Manhã", "Tarde"])
        );
        // A pergunta é texto escrito por alguém: a IA precisa dela.
        assert_eq!(msg.texto_para_ia(), Some("Qual horário fica melhor?"));
    }

    #[test]
    fn parse_enquete_aceita_as_versoes_v2_e_v3() {
        for chave in ["pollCreationMessageV2", "pollCreationMessageV3"] {
            let mut message = serde_json::Map::new();
            message.insert(
                chave.to_string(),
                json!({ "name": "Enquete", "options": [{ "optionName": "A" }] }),
            );
            let payload = payload_com_message(serde_json::Value::Object(message));
            let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
            assert_eq!(msg.media_type, MediaType::Poll, "{chave}");
            assert_eq!(msg.content, "Enquete", "{chave}");
        }
    }

    #[test]
    fn parse_lista_achata_os_itens_das_secoes() {
        // Os itens vêm aninhados em `sections[].rows[]`. Achatar aqui poupa a
        // tela de conhecer o formato do provedor.
        let payload = payload_com_message(json!({
            "listMessage": {
                "title": "Escolha o serviço",
                "buttonText": "Ver opções",
                "description": "Atendimento",
                "sections": [
                    { "rows": [
                        { "title": "Suporte", "description": "Problemas" },
                        { "title": "Vendas", "description": "Orçamento" }
                    ] }
                ]
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::List);
        assert_eq!(msg.content, "Escolha o serviço");
        let itens = msg.metadados.get("itens").unwrap().as_array().unwrap();
        assert_eq!(itens.len(), 2);
        assert_eq!(itens[1].get("titulo").unwrap(), "Vendas");
        assert_eq!(msg.metadados.get("botao").unwrap(), "Ver opções");
    }

    #[test]
    fn parse_botoes_traz_texto_e_rotulos() {
        let payload = payload_com_message(json!({
            "buttonsMessage": {
                "contentText": "Confirma o horário?",
                "footerText": "Responda em até 1h",
                "buttons": [
                    { "buttonText": { "displayText": "Sim" } },
                    { "buttonText": { "displayText": "Não" } }
                ]
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Buttons);
        assert_eq!(msg.content, "Confirma o horário?");
        assert_eq!(msg.metadados.get("botoes").unwrap(), &json!(["Sim", "Não"]));
        assert_eq!(msg.metadados.get("rodape").unwrap(), "Responda em até 1h");
    }

    #[test]
    fn parse_reacao_aponta_para_a_mensagem_reagida() {
        let payload = payload_com_message(json!({
            "reactionMessage": {
                "text": "👍",
                "key": { "id": "MSGALVO123" }
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Reaction);
        let reacao = msg.reacao.expect("reação sem alvo");
        assert_eq!(reacao.emoji, "👍");
        assert_eq!(reacao.alvo_message_id, "MSGALVO123");
    }

    #[test]
    fn parse_reacao_vazia_e_remocao_e_nao_emoji_em_branco() {
        // O WhatsApp manda `text: ""` quando a pessoa desfaz a reação. Tratar
        // como emoji vazio deixaria um rastro invisível na bolha para sempre.
        let payload = payload_com_message(json!({
            "reactionMessage": { "text": "", "key": { "id": "MSGALVO123" } }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        let reacao = msg.reacao.expect("remoção também aponta para o alvo");
        assert!(reacao.emoji.is_empty());
        assert_eq!(reacao.alvo_message_id, "MSGALVO123");
    }

    #[test]
    fn parse_reacao_sem_alvo_nao_vira_reacao() {
        // Sem `key.id` não há o que marcar. Virar bolha solta no chat seria pior
        // do que descartar.
        let payload = payload_com_message(json!({
            "reactionMessage": { "text": "👍" }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Reaction);
        assert!(msg.reacao.is_none());
    }

    #[test]
    fn parse_contato_guarda_o_vcard() {
        // Sem o vCard a bolha mostra um nome e nenhum telefone — e o atendente
        // não tem como ligar para quem o cliente acabou de indicar.
        let payload = payload_com_message(json!({
            "contactMessage": {
                "displayName": "Maria",
                "vcard": "BEGIN:VCARD\nTEL:+5511999999999\nEND:VCARD"
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Contact);
        assert!(msg
            .metadados
            .get("vcard")
            .unwrap()
            .as_str()
            .unwrap()
            .contains("TEL"));
    }

    #[test]
    fn parse_varios_contatos_de_uma_vez() {
        let payload = payload_com_message(json!({
            "contactsArrayMessage": {
                "contacts": [
                    { "displayName": "Maria" },
                    { "displayName": "João" }
                ]
            }
        }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Contact);
        assert_eq!(msg.content, "Maria, João");
    }

    #[test]
    fn mensagem_comum_nao_ganha_metadados() {
        // `{}` no caso comum: o campo existe para os tipos interativos, e sujar
        // toda linha do thread com um objeto vazio de chaves seria desperdício.
        let payload = payload_com_message(json!({ "conversation": "oi" }));
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.metadados, json!({}));
        assert!(msg.reacao.is_none());
    }

    #[test]
    fn parse_sem_campo_message_usa_texto_vazio_por_padrao() {
        let payload = json!({
            "data": {
                "key": { "remoteJid": "5511999998888@s.whatsapp.net", "id": "MSGX" }
            }
        });
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert_eq!(msg.media_type, MediaType::Text);
        assert_eq!(msg.content, "");
        assert_eq!(msg.push_name, "");
    }

    #[test]
    fn parse_sem_timestamp_usa_o_horario_atual() {
        // `messageTimestamp` ausente cai no fallback `Utc::now().timestamp()`, que
        // trunca para a resolução de segundo — por isso comparamos truncando
        // `antes` da mesma forma, em vez de comparar com precisão de nanosegundos.
        let antes = Utc::now().timestamp();
        let payload = json!({
            "data": {
                "key": { "remoteJid": "5511999998888@s.whatsapp.net", "id": "MSGY" },
                "message": { "conversation": "oi" }
            }
        });
        let msg = NormalizedMessage::parse(&payload, Uuid::new_v4(), 1).unwrap();
        assert!(msg.timestamp.timestamp() >= antes);
    }

    #[test]
    fn parse_propaga_tenant_id_e_instance_id_informados() {
        let tenant_id = Uuid::new_v4();
        let payload = payload_com_message(json!({ "conversation": "oi" }));
        let msg = NormalizedMessage::parse(&payload, tenant_id, 99).unwrap();
        assert_eq!(msg.tenant_id, tenant_id);
        assert_eq!(msg.instance_id, 99);
    }

    /// `legenda`/`texto_para_ia` só existem quando a pessoa escreveu algo. É o que
    /// impede a URL da CDN de virar "pergunta do cliente" na chamada à IA.
    #[test]
    fn texto_para_ia_so_existe_quando_ha_texto_escrito() {
        let texto = NormalizedMessage::parse(
            &payload_com_message(json!({ "conversation": "quanto custa?" })),
            Uuid::new_v4(),
            1,
        )
        .unwrap();
        assert_eq!(texto.texto_para_ia(), Some("quanto custa?"));

        let estendido = NormalizedMessage::parse(
            &payload_com_message(json!({ "extendedTextMessage": { "text": "e o prazo?" } })),
            Uuid::new_v4(),
            1,
        )
        .unwrap();
        assert_eq!(estendido.texto_para_ia(), Some("e o prazo?"));

        let com_legenda = NormalizedMessage::parse(
            &payload_com_message(json!({
                "imageMessage": { "url": "http://x/i.jpg", "caption": "é esse o modelo?" }
            })),
            Uuid::new_v4(),
            1,
        )
        .unwrap();
        assert_eq!(com_legenda.texto_para_ia(), Some("é esse o modelo?"));

        // Áudio sem legenda: `content` vazio, URL fica em media_payload
        let audio = NormalizedMessage::parse(
            &payload_com_message(json!({ "audioMessage": { "url": "http://x/a.ogg" } })),
            Uuid::new_v4(),
            1,
        )
        .unwrap();
        assert_eq!(audio.content, "");
        assert_eq!(audio.legenda, None);
        assert_eq!(audio.texto_para_ia(), None);

        // Imagem sem legenda: `content` vazio, URL fica em media_payload
        let imagem = NormalizedMessage::parse(
            &payload_com_message(json!({ "imageMessage": { "url": "http://x/i.jpg" } })),
            Uuid::new_v4(),
            1,
        )
        .unwrap();
        assert_eq!(imagem.content, "");
        assert_eq!(imagem.texto_para_ia(), None);

        // Documento: o nome do arquivo é metadado, não mensagem.
        let doc = NormalizedMessage::parse(
            &payload_com_message(json!({ "documentMessage": { "title": "Contrato.pdf" } })),
            Uuid::new_v4(),
            1,
        )
        .unwrap();
        assert_eq!(doc.texto_para_ia(), None);
    }

    /// Texto só com espaços não é pergunta: `texto_para_ia` filtra o vazio útil,
    /// senão o bot responderia a um turno em branco.
    #[test]
    fn texto_para_ia_ignora_conteudo_em_branco() {
        let msg = NormalizedMessage::parse(
            &payload_com_message(json!({ "conversation": "   " })),
            Uuid::new_v4(),
            1,
        )
        .unwrap();
        assert_eq!(msg.texto_para_ia(), None);
    }

    #[test]
    fn media_type_enum_suporta_clone_debug_e_eq() {
        // Garante que as derives (Clone/Debug/PartialEq) seguem válidas para
        // todas as variantes, incluindo a variante com dado associado.
        let a = MediaType::Other("custom".to_string());
        let b = a.clone();
        assert_eq!(a, b);
        assert_ne!(MediaType::Text, MediaType::Image);
        assert!(format!("{:?}", MediaType::Audio).contains("Audio"));
    }
}
