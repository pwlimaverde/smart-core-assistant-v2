//! Reanálise da mídia que ficou sem descrição (IA sem crédito, fora do ar ou com
//! a chave recusada na hora em que a mensagem chegou).
//!
//! Só preenche `analise_midia`/`resumo_midia`. **Não** responde ao cliente, não
//! envia nada pelo WhatsApp e não recalcula sentimento: a conversa já seguiu, e
//! uma resposta horas depois seria pior que nenhuma.
//!
//! `SMARTCORE_MIDIA_REANALISE=false` desliga.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use uuid::Uuid;

use crate::scheduler::{env_u64, SISTEMA_TENANT_PLACEHOLDER};
use crate::{
    analisar_midia_na_ia, auditar_analise_midia, chamar_rpc, ia_engine, publicar_realtime_unico,
    transcricao_habilitada, AppState, DesfechoAnalise,
};

const CAUSA: &str = "scheduler.reanalise_midia";

/// Um lote por vez neste processo. Entre réplicas, quem separa é a reserva.
static EM_ANDAMENTO: AtomicBool = AtomicBool::new(false);

/// Sem crédito ou com a chave recusada, a próxima mídia da mesma empresa e do
/// mesmo provedor falharia igual: a fila dela espera e retoma sozinha.
const ADIAR_CONTA_RECUSADA_MIN: i32 = 60;
/// Transcrição desligada é escolha da empresa: volta a olhar no dia seguinte.
const ADIAR_DESLIGADA_MIN: i32 = 24 * 60;

/// Tipos que falham juntos: a transcrição usa um provedor e a visão usa outro.
const AUDIO: &[&str] = &["audio"];
const VISAO: &[&str] = &["imagem", "video"];

/// Desliga o "em andamento" mesmo se o lote entrar em pânico.
struct Vez;

impl Drop for Vez {
    fn drop(&mut self) {
        EM_ANDAMENTO.store(false, Ordering::Release);
    }
}

/// Inicia um lote em background, se nenhum estiver rodando.
pub(crate) fn disparar(state: &AppState) {
    if !ligada(std::env::var("SMARTCORE_MIDIA_REANALISE").ok().as_deref())
        || EM_ANDAMENTO.swap(true, Ordering::Acquire)
    {
        return;
    }
    let vez = Vez;
    let state = state.clone();
    tokio::spawn(async move {
        let _vez = vez;
        match executar_lote(&state).await {
            Ok(n) if n > 0 => tracing::info!(tentadas = n, "reanálise de mídia: lote concluído"),
            Ok(_) => {}
            Err(e) => tracing::error!("reanálise de mídia: falha no lote: {:?}", e),
        }
    });
}

/// Ligada por padrão; só um "não" explícito desliga.
fn ligada(valor: Option<&str>) -> bool {
    !matches!(
        valor.map(|v| v.trim().to_lowercase()).as_deref(),
        Some("false" | "0" | "off" | "nao" | "não")
    )
}

/// Desfecho adiado: `(motivo, minutos)` quando a causa é da conta ou da
/// configuração da empresa, e não da mídia.
fn adiamento(desfecho: &DesfechoAnalise) -> Option<(&'static str, i32)> {
    match desfecho {
        DesfechoAnalise::Falhou(motivo @ ("sem_credito" | "credencial")) => {
            Some((*motivo, ADIAR_CONTA_RECUSADA_MIN))
        }
        DesfechoAnalise::Dispensada => Some(("desligada", ADIAR_DESLIGADA_MIN)),
        _ => None,
    }
}

/// O que registrar no banco para cada desfecho da IA.
fn registro_do_desfecho(desfecho: &DesfechoAnalise, grupo: &[&str]) -> serde_json::Value {
    if let Some((motivo, minutos)) = adiamento(desfecho) {
        return serde_json::json!({
            "resultado": "adiada", "motivo": motivo, "minutos": minutos, "tipos": grupo,
        });
    }
    match desfecho {
        DesfechoAnalise::Analisada { analise, resumo } => serde_json::json!({
            "resultado": "analisada", "analise": analise, "resumo": resumo,
        }),
        DesfechoAnalise::Falhou(motivo) => serde_json::json!({
            "resultado": "falhou",
            "motivo": motivo,
            // Áudio sem fala continua sem fala na próxima tentativa.
            "definitiva": *motivo == "sem_fala",
        }),
        DesfechoAnalise::Dispensada => serde_json::Value::Null,
    }
}

/// Um lote: reserva as mais antigas e tenta uma a uma. Devolve quantas foram à IA.
async fn executar_lote(state: &AppState) -> anyhow::Result<usize> {
    let tipos = [AUDIO, VISAO].concat();
    let resp = chamar_rpc(
        &state.pg_client,
        SISTEMA_TENANT_PLACEHOLDER,
        "ReservarMidiasSemAnalise",
        serde_json::json!({
            "limite": env_u64("SMARTCORE_MIDIA_REANALISE_LOTE", 5),
            "tipos": tipos,
            "idade_max_dias": env_u64("SMARTCORE_SCHEDULER_MEDIA_IDADE_MAX_DIAS", 30),
        }),
        CAUSA,
        "",
    )
    .await?;
    let midias = resp
        .get("midias")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut tentadas = 0;
    let mut adiadas: Vec<(Uuid, &'static [&'static str])> = Vec::new();
    for midia in midias {
        let Some(item) = Item::de(&midia) else {
            continue;
        };
        // Já adiada no banco junto com a primeira do grupo.
        if adiadas.contains(&(item.tenant, item.grupo)) {
            continue;
        }
        let inicio = Instant::now();
        let Some(desfecho) = tentar(state, &item).await else {
            continue;
        };
        tentadas += 1;
        if adiamento(&desfecho).is_some() {
            adiadas.push((item.tenant, item.grupo));
        }
        concluir(state, &item, inicio, desfecho).await;
    }
    Ok(tentadas)
}

struct Item {
    tenant: Uuid,
    mensagem_id: i32,
    atendimento_id: i32,
    /// Vocabulário do pipeline: `audio` | `image` | `video`.
    tipo: &'static str,
    /// Tipos que dependem do mesmo provedor.
    grupo: &'static [&'static str],
    chave: String,
    mimetype: String,
}

impl Item {
    fn de(v: &serde_json::Value) -> Option<Self> {
        let id = |c: &str| {
            v.get(c)
                .and_then(|n| n.as_i64())
                .and_then(|n| i32::try_from(n).ok())
        };
        let texto = |c: &str| v.get(c).and_then(|t| t.as_str()).unwrap_or_default();
        let (tipo, grupo) = match texto("tipo") {
            "audio" => ("audio", AUDIO),
            "imagem" => ("image", VISAO),
            "video" => ("video", VISAO),
            _ => return None,
        };
        Some(Self {
            tenant: Uuid::parse_str(texto("tenant_id")).ok()?,
            mensagem_id: id("id")?,
            atendimento_id: id("atendimento_id")?,
            tipo,
            grupo,
            chave: Some(texto("arquivo_midia"))
                .filter(|c| !c.is_empty())?
                .to_string(),
            mimetype: texto("mimetype_midia").to_string(),
        })
    }
}

/// `None` = a falha foi nossa (configuração ou URL), antes de chegar à IA: a
/// mídia volta quando a reserva vencer, sem gastar tentativa.
async fn tentar(state: &AppState, item: &Item) -> Option<DesfechoAnalise> {
    let tenant = item.tenant.to_string();
    if item.tipo == "audio" {
        match transcricao_habilitada(state, &tenant, CAUSA, "").await {
            Ok(true) => {}
            Ok(false) => return Some(DesfechoAnalise::Dispensada),
            Err(e) => {
                tracing::warn!(mensagem_id = item.mensagem_id, erro = %e, "reanálise: configuração da IA indisponível");
                return None;
            }
        }
    }
    let url = match chamar_rpc(
        &state.storage_client,
        &tenant,
        "PresignFile",
        serde_json::json!({ "file_name": item.chave, "expires_in": 900 }),
        CAUSA,
        "",
    )
    .await
    {
        Ok(v) => v
            .get("url")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        Err(e) => {
            tracing::warn!(mensagem_id = item.mensagem_id, erro = %e, "reanálise: URL da mídia indisponível");
            return None;
        }
    };
    let media = ia_engine::client::MediaRefInput {
        url,
        mimetype: item.mimetype.clone(),
        file_name: item.chave.clone(),
    };
    Some(analisar_midia_na_ia(state, &tenant, item.tipo, media, "").await)
}

/// Grava o desfecho, avisa a tela e audita. A falha só entra na trilha quando é
/// definitiva: a primeira já foi auditada quando a mensagem chegou.
async fn concluir(state: &AppState, item: &Item, inicio: Instant, desfecho: DesfechoAnalise) {
    let mut payload = registro_do_desfecho(&desfecho, item.grupo);
    payload["mensagem_id"] = serde_json::json!(item.mensagem_id);
    let resposta = chamar_rpc(
        &state.pg_client,
        &item.tenant.to_string(),
        "RegistrarReanaliseMidia",
        payload,
        CAUSA,
        "",
    )
    .await;
    let estado = match &resposta {
        Ok(v) => v.get("estado").and_then(|e| e.as_str()).unwrap_or(""),
        Err(e) => {
            tracing::warn!(mensagem_id = item.mensagem_id, erro = %e, "reanálise: desfecho não gravado");
            return;
        }
    };
    if estado == "reanalisada" {
        publicar_realtime_unico(
            state,
            item.tenant,
            "mensagem.midia_analisada",
            &item.mensagem_id.to_string(),
            serde_json::json!({
                "atendimento_id": item.atendimento_id,
                "mensagem_id": item.mensagem_id,
                "tipo": item.tipo,
            }),
        )
        .await;
    }
    if matches!(estado, "reanalisada" | "falhou") {
        auditar_analise_midia(
            state,
            item.tenant,
            item.mensagem_id,
            item.tipo,
            inicio,
            CAUSA,
            &desfecho,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use contracts::{Envelope, MessageKind};
    use ia_engine::client::{IaEngineError, InterpretMediaOutput, TranscribeOutput};
    use transport::runtime::{Endpoint, Server};

    type Chamadas = Arc<Mutex<Vec<(String, serde_json::Value)>>>;

    /// Rota que anota a chamada e responde `resposta`.
    fn rota(
        server: Server,
        metodo: &'static str,
        chamadas: &Chamadas,
        resposta: serde_json::Value,
    ) -> Server {
        let chamadas = chamadas.clone();
        server.route(metodo, move |env| {
            let (chamadas, resposta) = (chamadas.clone(), resposta.clone());
            Box::pin(async move {
                let payload = serde_json::from_slice(&env.payload).unwrap_or_default();
                chamadas.lock().unwrap().push((metodo.to_string(), payload));
                Envelope {
                    kind: MessageKind::Reply as i32,
                    payload: serde_json::to_vec(&resposta).unwrap(),
                    ..env
                }
            })
        })
    }

    /// Roda um lote contra servidores falsos e devolve todas as chamadas feitas.
    /// `data_whatsapp` responde aos envios: se algum sair, aparece na lista.
    async fn rodar(
        porta: u16,
        midias: serde_json::Value,
        transcreve: bool,
        ia: ia_engine::MockIaEngineClient,
    ) -> (usize, Vec<(String, serde_json::Value)>) {
        let _guard = crate::tests::WORKER_TEST_MUTEX.lock().await;
        let chamadas: Chamadas = Arc::default();
        let endereco = |n: u16| format!("tcp://127.0.0.1:{}", porta + n);
        let novo = |n: u16| Server::new(Endpoint::parse(&endereco(n)).unwrap(), "flatbuffers");

        let mut pg = novo(0);
        for (metodo, resposta) in [
            (
                "ReservarMidiasSemAnalise",
                serde_json::json!({ "midias": midias }),
            ),
            (
                "RegistrarReanaliseMidia",
                serde_json::json!({ "estado": "reanalisada" }),
            ),
            (
                "ResolverConfigIa",
                serde_json::json!({ "transcription_enabled": transcreve }),
            ),
        ] {
            pg = rota(pg, metodo, &chamadas, resposta);
        }
        let mut whatsapp = novo(1);
        for metodo in [
            "SendWhatsappMessage",
            "SendWhatsappMedia",
            "DownloadWhatsappMedia",
        ] {
            whatsapp = rota(whatsapp, metodo, &chamadas, serde_json::json!({}));
        }
        let storage = rota(
            novo(2),
            "PresignFile",
            &chamadas,
            serde_json::json!({ "url": "https://r2.example/a" }),
        );
        let tarefas = [
            tokio::spawn(async move { pg.run().await.unwrap() }),
            tokio::spawn(async move { whatsapp.run().await.unwrap() }),
            tokio::spawn(async move { storage.run().await.unwrap() }),
        ];
        tokio::time::sleep(Duration::from_millis(150)).await;
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", endereco(0));
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", endereco(1));
        std::env::set_var("SMARTCORE_DATA_STORAGE_ENDPOINT", endereco(2));
        let cliente = |nome: &'static str| async move {
            Arc::new(transport::conectar_cliente(nome).await.unwrap())
        };
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            pg_client: cliente("data_postgres").await,
            whatsapp_client: cliente("data_whatsapp").await,
            storage_client: cliente("data_storage").await,
            ia_client: Arc::new(ia),
            fluxos_cache: crate::FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: crate::IntentsCache::novo(),
        };
        let tentadas = executar_lote(&state).await.unwrap();
        // Tempo para uma tarefa solta (envio, sentimento) aparecer, se existisse.
        tokio::time::sleep(Duration::from_millis(100)).await;
        for t in tarefas {
            t.abort();
        }
        let feitas = chamadas.lock().unwrap().clone();
        (tentadas, feitas)
    }

    fn midia(id: i32, tipo: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id, "tenant_id": Uuid::nil(), "atendimento_id": 9, "tipo": tipo,
            "arquivo_midia": format!("media/t/1/{tipo}/{id}"), "mimetype_midia": "x/y",
        })
    }

    fn registros(chamadas: &[(String, serde_json::Value)]) -> Vec<serde_json::Value> {
        chamadas
            .iter()
            .filter(|(m, _)| m == "RegistrarReanaliseMidia")
            .map(|(_, p)| p.clone())
            .collect()
    }

    /// O dublê da IA só aceita transcrever e descrever: `responder`,
    /// `sentimento` ou `analyse` derrubariam o teste. E nada vai ao WhatsApp.
    #[tokio::test]
    async fn reanalise_grava_a_descricao_e_nao_envia_nem_responde_nada() {
        let mut ia = ia_engine::MockIaEngineClient::new();
        ia.expect_transcribe().times(1).returning(|_, _| {
            Ok(TranscribeOutput {
                transcricao: "bom dia".into(),
                resumo: "saudação".into(),
            })
        });
        ia.expect_interpret_media().times(1).returning(|req, _| {
            assert_eq!(req.media_type, "image");
            Ok(InterpretMediaOutput {
                analise: "uma nota".into(),
                resumo: "nota".into(),
            })
        });
        let fila = serde_json::json!([midia(1, "audio"), midia(2, "imagem")]);
        let (tentadas, chamadas) = rodar(29480, fila, true, ia).await;

        assert_eq!(tentadas, 2);
        let gravados = registros(&chamadas);
        assert_eq!(gravados.len(), 2);
        assert_eq!(gravados[0]["resultado"], "analisada");
        assert_eq!(gravados[0]["analise"], "bom dia");
        assert_eq!(gravados[1]["resumo"], "nota");
        let inesperadas: Vec<_> = chamadas
            .iter()
            .map(|(m, _)| m.as_str())
            .filter(|m| {
                ![
                    "ReservarMidiasSemAnalise",
                    "RegistrarReanaliseMidia",
                    "ResolverConfigIa",
                    "PresignFile",
                ]
                .contains(m)
            })
            .collect();
        assert!(
            inesperadas.is_empty(),
            "chamada fora do escopo: {inesperadas:?}"
        );
    }

    /// Sem crédito na visão, as outras imagens esperam e o áudio segue.
    #[tokio::test]
    async fn sem_credito_adia_e_para_so_o_grupo_do_provedor() {
        let mut ia = ia_engine::MockIaEngineClient::new();
        ia.expect_interpret_media()
            .times(1)
            .returning(|_, _| Err(IaEngineError::SemCredito("x".into())));
        ia.expect_transcribe()
            .times(1)
            .returning(|_, _| Err(IaEngineError::SemFala("x".into())));
        let fila = serde_json::json!([midia(1, "imagem"), midia(2, "video"), midia(3, "audio")]);
        let (tentadas, chamadas) = rodar(29484, fila, true, ia).await;

        assert_eq!(tentadas, 2);
        let gravados = registros(&chamadas);
        assert_eq!(gravados[0]["resultado"], "adiada");
        assert_eq!(gravados[0]["motivo"], "sem_credito");
        assert_eq!(gravados[0]["tipos"], serde_json::json!(["imagem", "video"]));
        assert_eq!(gravados[1]["resultado"], "falhou");
        assert_eq!(gravados[1]["definitiva"], true);
    }

    /// Uma empresa com a chave recusada não segura a fila das outras.
    #[tokio::test]
    async fn chave_recusada_de_uma_empresa_nao_para_a_outra() {
        let mut ia = ia_engine::MockIaEngineClient::new();
        ia.expect_interpret_media().times(2).returning(|req, _| {
            if req.tenant_id == Uuid::nil().to_string() {
                Err(IaEngineError::Credencial("x".into()))
            } else {
                Ok(InterpretMediaOutput {
                    analise: "uma nota".into(),
                    resumo: "nota".into(),
                })
            }
        });
        let mut de_outra = midia(3, "imagem");
        de_outra["tenant_id"] = serde_json::json!(Uuid::from_u128(1));
        let fila = serde_json::json!([midia(1, "imagem"), midia(2, "imagem"), de_outra]);
        let (tentadas, chamadas) = rodar(29492, fila, true, ia).await;

        assert_eq!(tentadas, 2);
        let gravados = registros(&chamadas);
        assert_eq!(gravados[0]["motivo"], "credencial");
        assert_eq!(gravados[1]["resultado"], "analisada");
    }

    #[tokio::test]
    async fn transcricao_desligada_nao_gasta_chamada_nem_tentativa() {
        let mut ia = ia_engine::MockIaEngineClient::new();
        ia.expect_transcribe().never();
        let fila = serde_json::json!([midia(1, "audio")]);
        let (_, chamadas) = rodar(29488, fila, false, ia).await;
        assert_eq!(registros(&chamadas)[0]["resultado"], "adiada");
        assert!(!chamadas.iter().any(|(m, _)| m == "PresignFile"));
    }

    #[test]
    fn so_um_nao_explicito_desliga() {
        for desliga in ["false", "0", " OFF ", "não"] {
            assert!(!ligada(Some(desliga)));
        }
        for liga in [None, Some(""), Some("true"), Some("qualquer")] {
            assert!(ligada(liga));
        }
    }
}
