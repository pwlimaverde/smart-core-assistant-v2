//! Histórico do aparelho (`HistorySync` da evolution-go/whatsmeow).
//!
//! Logo depois do pareamento — e em lotes menores depois disso — o WhatsApp
//! manda ao aparelho vinculado as conversas que já existiam. A evolution-go
//! repassa o evento do whatsmeow **cru** (`events.HistorySync`), sem traduzir
//! para o formato de mensagem da Evolution:
//!
//! ```text
//! data.Data.conversations[i].ID                         -> JID do chat
//! data.Data.conversations[i].pnJID                      -> telefone do chat @lid
//! data.Data.conversations[i].messages[j].message.key    -> {remoteJID, fromMe, ID}
//! data.Data.conversations[i].messages[j].message.message          -> o conteúdo
//! data.Data.conversations[i].messages[j].message.messageTimestamp -> segundos
//! data.Data.phoneNumberToLidMappings[k]                 -> {pnJID, lidJID}
//! ```
//!
//! Um lote pode ter vários MB e milhares de mensagens. Este módulo reduz o lote
//! ao que a plataforma grava — mensagens de TEXTO de conversas individuais, com
//! telefone conhecido — e corta o volume por conversa e por lote. O resto é
//! só contado, para a métrica dizer o que ficou de fora e por quê.
//!
//! Regra pura: não sabe de banco, de barramento nem de tenant.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{telefone, MediaType, NormalizedMessage};

/// Conversas aproveitadas de um mesmo lote.
pub const LIMITE_CONVERSAS: usize = 200;
/// Mensagens mais recentes aproveitadas de cada conversa.
pub const LIMITE_MENSAGENS_POR_CONVERSA: usize = 50;
/// Teto de mensagens de um lote inteiro (o evento publicado no barramento
/// fica na casa das centenas de KB, nunca dos MB do webhook).
pub const LIMITE_MENSAGENS_DO_LOTE: usize = 2000;

/// Os cortes de volume. `Default` = as constantes acima.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limites {
    pub conversas: usize,
    pub por_conversa: usize,
    pub lote: usize,
}

impl Default for Limites {
    fn default() -> Self {
        Self {
            conversas: LIMITE_CONVERSAS,
            por_conversa: LIMITE_MENSAGENS_POR_CONVERSA,
            lote: LIMITE_MENSAGENS_DO_LOTE,
        }
    }
}

/// Uma mensagem de texto do histórico, pronta para gravar.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MensagemDoHistorico {
    /// stanzaId: a chave de idempotência (a mesma da ingestão ao vivo).
    pub message_id: String,
    /// Enviada pelo próprio aparelho do tenant.
    pub de_mim: bool,
    /// Horário original, em milissegundos.
    pub timestamp_ms: i64,
    /// Texto da mensagem (PII: nunca em log).
    pub conteudo: String,
}

/// As mensagens de uma conversa individual, da mais antiga para a mais nova.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConversaDoHistorico {
    /// Telefone canônico do contato (só dígitos, com DDI).
    pub telefone: String,
    pub mensagens: Vec<MensagemDoHistorico>,
}

/// O que entrou no lote e o que ficou de fora, por motivo.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContagemDoHistorico {
    /// Mensagens no lote recebido.
    pub recebidas: u64,
    /// Grupo, canal, status ou `@lid` sem telefone conhecido.
    pub fora_de_conversa_individual: u64,
    /// Mídia, reação, aviso do sistema, sem id ou sem horário.
    pub sem_texto: u64,
    /// Cortadas pelos limites de volume.
    pub acima_do_limite: u64,
    /// O mesmo stanzaId repetido dentro do lote.
    pub repetidas_no_lote: u64,
}

/// O lote já reduzido.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoteDoHistorico {
    /// `syncType` do whatsmeow (0 bootstrap, 2 full, 3 recent, 6 sob demanda…).
    pub tipo_de_sync: Option<i64>,
    pub conversas: Vec<ConversaDoHistorico>,
    pub contagem: ContagemDoHistorico,
}

impl LoteDoHistorico {
    /// Mensagens aproveitadas no lote.
    pub fn total_de_mensagens(&self) -> usize {
        self.conversas.iter().map(|c| c.mensagens.len()).sum()
    }
}

/// Número (ou texto com número) de um campo do JSON do whatsmeow.
fn inteiro(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// Primeiro texto não vazio entre as grafias de um campo — a mesma regra da
/// mensagem ao vivo (`stanzaID`/`stanzaId`, `ID`/`id`).
fn texto<'a>(v: &'a Value, chaves: &[&str]) -> Option<&'a str> {
    crate::texto_com_grafias(v, chaves)
}

/// O JID de telefone de um chat do histórico, quando ele é uma conversa
/// individual. `@lid` usa o `pnJID` da conversa ou o mapa do lote.
fn jid_de_telefone(conversa: &Value, mapa_lid: &HashMap<String, String>) -> Option<String> {
    let id = texto(conversa, &["ID", "id"])?;
    if id.ends_with("@s.whatsapp.net") {
        return Some(id.to_string());
    }
    if id.ends_with("@lid") {
        if let Some(pn) =
            texto(conversa, &["pnJID", "pnJid"]).filter(|j| j.ends_with("@s.whatsapp.net"))
        {
            return Some(pn.to_string());
        }
        return mapa_lid.get(id).cloned();
    }
    // Grupo (`@g.us`), canal (`@newsletter`), status (`status@broadcast`).
    None
}

/// Converte uma mensagem do histórico (`WebMessageInfo`) em texto gravável.
///
/// Reaproveita a normalização da ingestão ao vivo: o objeto é remontado no
/// formato que [`NormalizedMessage::parse`] já entende, para a regra de "o que
/// é texto" ser uma só.
fn mensagem_de_texto(item: &Value, jid_do_chat: &str) -> Option<MensagemDoHistorico> {
    let info = item.get("message").unwrap_or(item);
    let chave = info.get("key")?;
    let id = texto(chave, &["ID", "id"])?;
    let de_mim = chave
        .get("fromMe")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // Sem horário a mensagem iria para "agora", fora de ordem: fica de fora.
    let segundos = inteiro(info.get("messageTimestamp")).filter(|s| *s > 0)?;
    let bruto = serde_json::json!({
        "data": {
            "key": { "id": id, "remoteJid": jid_do_chat, "fromMe": de_mim },
            "message": info.get("message").cloned().unwrap_or(Value::Null),
            "messageTimestamp": segundos,
        }
    });
    let normalizada = NormalizedMessage::parse(&bruto, Uuid::nil(), 0).ok()?;
    if normalizada.reacao.is_some()
        || normalizada.media_type != MediaType::Text
        || normalizada.content.trim().is_empty()
    {
        return None;
    }
    Some(MensagemDoHistorico {
        message_id: normalizada.message_id,
        de_mim,
        timestamp_ms: segundos.saturating_mul(1000),
        conteudo: normalizada.content,
    })
}

/// Reduz o `data` do webhook `HistorySync` ao lote gravável.
///
/// Aceita o objeto `data` do corpo (`{"Data": {...}}`) ou o próprio
/// `HistorySync` (`{"conversations": [...]}`).
pub fn extrair(data: &Value, limites: Limites) -> LoteDoHistorico {
    let sync = data
        .get("Data")
        .or_else(|| data.get("data"))
        .unwrap_or(data);
    let mut lote = LoteDoHistorico {
        tipo_de_sync: inteiro(sync.get("syncType")),
        ..Default::default()
    };

    let mapa_lid: HashMap<String, String> = sync
        .get("phoneNumberToLidMappings")
        .and_then(Value::as_array)
        .map(|itens| {
            itens
                .iter()
                .filter_map(|m| {
                    let pn = texto(m, &["pnJID", "pnJid"])?;
                    let lid = texto(m, &["lidJID", "lidJid"])?;
                    Some((lid.to_string(), pn.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();

    let vazio = Vec::new();
    let conversas = sync
        .get("conversations")
        .and_then(Value::as_array)
        .unwrap_or(&vazio);
    let mut vistos: HashSet<String> = HashSet::new();
    let mut total = 0usize;

    for conversa in conversas {
        let itens = conversa
            .get("messages")
            .and_then(Value::as_array)
            .unwrap_or(&vazio);
        let n = itens.len() as u64;
        lote.contagem.recebidas += n;

        let Some(jid) = jid_de_telefone(conversa, &mapa_lid) else {
            lote.contagem.fora_de_conversa_individual += n;
            continue;
        };
        let telefone = telefone::do_jid(&jid);
        if telefone.is_empty() || !telefone.chars().all(|c| c.is_ascii_digit()) {
            lote.contagem.fora_de_conversa_individual += n;
            continue;
        }
        if lote.conversas.len() >= limites.conversas || total >= limites.lote {
            lote.contagem.acima_do_limite += n;
            continue;
        }

        let mut mensagens = Vec::new();
        for item in itens {
            match mensagem_de_texto(item, &jid) {
                Some(m) if vistos.insert(m.message_id.clone()) => mensagens.push(m),
                Some(_) => lote.contagem.repetidas_no_lote += 1,
                None => lote.contagem.sem_texto += 1,
            }
        }

        // As mais recentes primeiro, para o corte guardar o fim da conversa.
        mensagens.sort_by(|a, b| {
            b.timestamp_ms
                .cmp(&a.timestamp_ms)
                .then_with(|| b.message_id.cmp(&a.message_id))
        });
        let cabe = limites.por_conversa.min(limites.lote - total);
        if mensagens.len() > cabe {
            lote.contagem.acima_do_limite += (mensagens.len() - cabe) as u64;
            mensagens.truncate(cabe);
        }
        if mensagens.is_empty() {
            continue;
        }
        mensagens.reverse();
        total += mensagens.len();
        lote.conversas.push(ConversaDoHistorico {
            telefone,
            mensagens,
        });
    }
    lote
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn msg(id: &str, de_mim: bool, ts: i64, corpo: Value) -> Value {
        json!({ "message": {
            "key": { "remoteJID": "x", "fromMe": de_mim, "ID": id },
            "message": corpo,
            "messageTimestamp": ts,
        }})
    }

    fn texto_simples(t: &str) -> Value {
        json!({ "conversation": t })
    }

    fn corpo_de_exemplo() -> Value {
        json!({ "Data": {
            "syncType": 3,
            "phoneNumberToLidMappings": [
                { "pnJID": "5511900000003@s.whatsapp.net", "lidJID": "999@lid" }
            ],
            "conversations": [
                { "ID": "5511900000001@s.whatsapp.net", "messages": [
                    msg("B", true, 1_700_000_200, json!({ "extendedTextMessage": { "text": "resposta" } })),
                    msg("A", false, 1_700_000_100, texto_simples("oi")),
                    msg("C", false, 1_700_000_300, json!({ "imageMessage": { "mimetype": "image/jpeg" } })),
                    msg("D", false, 1_700_000_400, json!({ "reactionMessage": { "text": "👍", "key": { "ID": "A" } } })),
                ]},
                { "ID": "120363000000000000@g.us", "messages": [
                    msg("G1", false, 1_700_000_100, texto_simples("grupo")),
                ]},
                { "ID": "888@lid", "pnJID": "5511900000002@s.whatsapp.net", "messages": [
                    msg("L1", false, 1_700_000_500, texto_simples("via pnJID")),
                ]},
                { "ID": "999@lid", "messages": [
                    msg("L2", false, 1_700_000_600, texto_simples("via mapa")),
                ]},
                { "ID": "777@lid", "messages": [
                    msg("L3", false, 1_700_000_700, texto_simples("sem telefone")),
                ]},
                { "ID": "status@broadcast", "messages": [
                    msg("S1", false, 1_700_000_800, texto_simples("status")),
                ]},
            ]
        }})
    }

    #[test]
    fn extrai_so_texto_de_conversa_individual_em_ordem_cronologica() {
        let lote = extrair(&corpo_de_exemplo(), Limites::default());
        assert_eq!(lote.tipo_de_sync, Some(3));
        let telefones: Vec<&str> = lote.conversas.iter().map(|c| c.telefone.as_str()).collect();
        assert_eq!(
            telefones,
            ["5511900000001", "5511900000002", "5511900000003"]
        );

        let primeira = &lote.conversas[0];
        let ids: Vec<&str> = primeira
            .mensagens
            .iter()
            .map(|m| m.message_id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["A", "B"],
            "da mais antiga para a mais nova; mídia e reação fora"
        );
        assert_eq!(primeira.mensagens[0].timestamp_ms, 1_700_000_100_000);
        assert!(!primeira.mensagens[0].de_mim);
        assert!(primeira.mensagens[1].de_mim);
        assert_eq!(primeira.mensagens[1].conteudo, "resposta");

        assert_eq!(lote.contagem.recebidas, 9);
        // Grupo, @lid sem telefone e status.
        assert_eq!(lote.contagem.fora_de_conversa_individual, 3);
        // Imagem sem legenda e reação.
        assert_eq!(lote.contagem.sem_texto, 2);
        assert_eq!(lote.contagem.acima_do_limite, 0);
        assert_eq!(lote.total_de_mensagens(), 4);
    }

    #[test]
    fn corta_por_conversa_guardando_as_mais_recentes_e_respeita_o_teto_do_lote() {
        let itens: Vec<Value> = (0..10)
            .map(|i| {
                msg(
                    &format!("M{i}"),
                    false,
                    1_700_000_000 + i,
                    texto_simples("t"),
                )
            })
            .collect();
        let corpo = json!({ "Data": { "conversations": [
            { "ID": "5511900000001@s.whatsapp.net", "messages": itens.clone() },
            { "ID": "5511900000002@s.whatsapp.net", "messages": itens },
        ]}});
        let limites = Limites {
            conversas: 10,
            por_conversa: 4,
            lote: 6,
        };
        let lote = extrair(&corpo, limites);

        let ids: Vec<&str> = lote.conversas[0]
            .mensagens
            .iter()
            .map(|m| m.message_id.as_str())
            .collect();
        assert_eq!(ids, ["M6", "M7", "M8", "M9"]);
        // A segunda conversa repete os stanzaIds da primeira: contam como
        // repetidas, não entram duas vezes.
        assert_eq!(lote.contagem.repetidas_no_lote, 4 + 6);
        assert_eq!(lote.total_de_mensagens(), 4);
        assert_eq!(lote.contagem.acima_do_limite, 6);
    }

    #[test]
    fn teto_do_lote_e_de_conversas() {
        let conversa = |n: i64| {
            json!({ "ID": format!("55119000000{n:02}@s.whatsapp.net"), "messages": [
                msg(&format!("X{n}a"), false, 1_700_000_000 + n, texto_simples("t")),
                msg(&format!("X{n}b"), false, 1_700_000_100 + n, texto_simples("t")),
            ]})
        };
        let corpo = json!({ "Data": { "conversations": (0..5).map(conversa).collect::<Vec<_>>() }});
        let lote = extrair(
            &corpo,
            Limites {
                conversas: 2,
                por_conversa: 10,
                lote: 3,
            },
        );
        assert_eq!(lote.conversas.len(), 2);
        assert_eq!(lote.total_de_mensagens(), 3);
        assert_eq!(lote.conversas[1].mensagens.len(), 1);
        // 1 cortada na segunda conversa + 3 conversas inteiras (6).
        assert_eq!(lote.contagem.acima_do_limite, 7);
    }

    #[test]
    fn mensagem_sem_horario_ou_sem_id_fica_de_fora() {
        let corpo = json!({ "Data": { "conversations": [
            { "ID": "5511900000001@s.whatsapp.net", "messages": [
                { "message": { "key": { "fromMe": false, "ID": "SEM_TS" },
                               "message": { "conversation": "x" } } },
                { "message": { "key": { "fromMe": false },
                               "message": { "conversation": "x" }, "messageTimestamp": 1 } },
                { "message": { "key": { "fromMe": false, "ID": "TS_TEXTO" },
                               "message": { "conversation": "x" },
                               "messageTimestamp": "1700000000" } },
            ]},
        ]}});
        let lote = extrair(&corpo, Limites::default());
        assert_eq!(lote.contagem.sem_texto, 2);
        assert_eq!(lote.conversas[0].mensagens[0].message_id, "TS_TEXTO");
        assert_eq!(
            lote.conversas[0].mensagens[0].timestamp_ms,
            1_700_000_000_000
        );
    }

    #[test]
    fn corpo_sem_conversas_devolve_lote_vazio() {
        let lote = extrair(&json!({}), Limites::default());
        assert!(lote.conversas.is_empty());
        assert_eq!(lote.contagem, ContagemDoHistorico::default());
    }
}
