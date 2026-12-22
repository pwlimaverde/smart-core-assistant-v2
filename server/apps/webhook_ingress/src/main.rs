use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, DefaultBodyLimit, Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::post,
    Router,
};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::collections::HashMap;
use std::env;
use std::sync::Arc;
use std::time::Duration;
use transport::bus;

/// Mascara um telefone para auditoria/log, preservando apenas os 4 últimos dígitos.
/// Ex.: `5511999998888` → `*********8888`. Evita expor PII completa na trilha.
fn mascarar_telefone(phone: &str) -> String {
    let digitos: Vec<char> = phone.chars().collect();
    if digitos.len() <= 4 {
        return "*".repeat(digitos.len());
    }
    let visiveis: String = digitos[digitos.len() - 4..].iter().collect();
    format!("{}{}", "*".repeat(digitos.len() - 4), visiveis)
}

/// Corpo máximo de um webhook: mídia de 13 MB em base64 com folga.
///
/// A evolution-go embute a mídia em base64 (`WEBHOOK_FILES`, padrão ligado), e
/// um vídeo de ~35 MB chega com ~47 MB: acima deste teto. O base64 não é usado
/// (o worker baixa a mídia por `DownloadWhatsappMedia`); a correção de fundo é
/// desligar o embutido na Evolution — ver ADR
/// `adr-intermediario-webhooks-provedores.md`, §"Teto de corpo".
const LIMITE_DO_WEBHOOK: usize = 32 * 1024 * 1024;

/// A partir daqui o corpo é registrado em WARN: metade do teto, para o volume
/// de mídia embutida aparecer no log antes de virar 413.
const CORPO_GRANDE: usize = LIMITE_DO_WEBHOOK / 2;

/// Rota do webhook por token. Uma fonte só para o roteador e o campo `rota` dos
/// logs: renomear a rota sem isto deixava o log com o caminho antigo.
const ROTA_WEBHOOK: &str = "/webhook/{provider}/{tenant_id}/{instance_id}";

/// `Content-Length` declarado no pedido (`None` quando ausente ou inválido,
/// ex.: envio em partes — não confundir com corpo vazio).
fn tamanho_declarado(headers: &axum::http::HeaderMap) -> Option<u64> {
    headers
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
}

/// Registra a recusa do corpo (WARN) e devolve o status que o axum daria. No
/// 413 o evento se perde depois das repetições do provedor; sem esta linha a
/// perda não aparecia no log deste serviço.
pub(crate) fn registrar_recusa_do_corpo(
    rota: &'static str,
    headers: &axum::http::HeaderMap,
    rejeicao: &BytesRejection,
) -> StatusCode {
    let status = rejeicao.status();
    if status == StatusCode::PAYLOAD_TOO_LARGE {
        tracing::warn!(
            rota,
            content_length = ?tamanho_declarado(headers),
            limite_bytes = LIMITE_DO_WEBHOOK,
            "webhook recusado: corpo acima do limite (remetente não autenticado); se for o provedor, o evento se perde"
        );
    } else {
        tracing::warn!(rota, status = status.as_u16(), erro = %rejeicao, "falha ao ler o corpo do webhook");
    }
    status
}

/// Registra o corpo que não é JSON (WARN) e devolve 400.
///
/// O parse vem antes da validação do token, então qualquer remetente chega aqui:
/// é erro de quem enviou, não do serviço. Em ERROR, sonda e varredura sujavam o
/// sinal de erro — o gate de cutover do `infra/deploy/deploy.sh` manda de
/// propósito um corpo inválido e deixava um ERROR a cada deploy da dev.
pub(crate) fn registrar_corpo_invalido(tamanho: usize, erro: &serde_json::Error) -> StatusCode {
    tracing::warn!(
        rota = ROTA_WEBHOOK,
        tamanho_bytes = tamanho,
        erro = %erro,
        "webhook recusado: corpo não é JSON (remetente não autenticado)"
    );
    StatusCode::BAD_REQUEST
}

/// WARN para corpo aceito mas grande. Provedor, tenant e instância já estão no
/// span do handler; aqui vão a rota, o tamanho e o teto.
fn avisar_corpo_grande(tamanho: usize) -> bool {
    let grande = tamanho >= CORPO_GRANDE;
    if grande {
        tracing::warn!(
            rota = ROTA_WEBHOOK,
            tamanho_bytes = tamanho,
            limite_bytes = LIMITE_DO_WEBHOOK,
            "webhook com corpo grande (mídia embutida em base64); perto do teto"
        );
    }
    grande
}

pub trait WebhookNormalizer: Send + Sync {
    fn provider_name(&self) -> &'static str;
    /// Se o provedor entra pela rota com tenant e token no caminho
    /// (`/webhook/{provider}/{tenant}/{instancia}`, autenticada pelo token da
    /// instância). A Cloud API da Meta NÃO entra por ali: ela autentica por
    /// assinatura HMAC do app e roteia pelo `phone_number_id` (ver `meta.rs`).
    fn aceita_rota_por_token(&self) -> bool {
        true
    }
    fn normalize(
        &self,
        event: &str,
        raw: &serde_json::Value,
        tenant_id: uuid::Uuid,
        instance_id: i32,
    ) -> Option<(&'static str, contracts::TenantEnvelope<serde_json::Value>)>;
}

#[derive(Clone)]
struct AppState {
    redis: redis::aio::ConnectionManager,
    normalizers: HashMap<&'static str, Arc<dyn WebhookNormalizer>>,
    #[allow(dead_code)]
    audit_logger: observability::AuditLogger,
    pg_client: Arc<transport::MuxClient>,
    /// N7.3: cliente RPC do `data_redis`, para o rate-limit unificado (mesma fonte
    /// usada pelo `runtime_api`, via `RegisterRateLimitAttempt`).
    redis_client: Arc<transport::MuxClient>,
}

mod meta;

#[derive(Deserialize, Debug)]
struct WebhookPath {
    provider: String,
    tenant_id: uuid::Uuid,
    instance_id: i32,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    observability::init_telemetry("webhook_ingress", "production")
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    // Panic em task de background mata so a task: o processo segue vivo e a
    // funcionalidade some sem deixar rastro. O hook garante o registro estruturado.
    observability::instalar_hook_de_panic("webhook_ingress");

    if enforce_rate_limit_pedido(env::var("WEBHOOK_RATE_LIMIT_ENFORCE").ok().as_deref()) {
        tracing::warn!(
            "WEBHOOK_RATE_LIMIT_ENFORCE=true ignorado: o rate limit do webhook é sempre \
             log-only (o 429 perderia mensagem autenticada). Remova a chave do env."
        );
    }

    let redis_url =
        env::var("REDIS_BUS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string());

    let client = redis::Client::open(redis_url)?;
    let redis = redis::aio::ConnectionManager::new(client).await?;

    let mut normalizers: HashMap<&'static str, Arc<dyn WebhookNormalizer>> = HashMap::new();
    let evo_norm = Arc::new(EvolutionNormalizer);
    normalizers.insert(evo_norm.provider_name(), evo_norm);
    let meta_norm = Arc::new(meta::MetaNormalizer);
    normalizers.insert(meta_norm.provider_name(), meta_norm);

    let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await?);
    let redis_client = Arc::new(transport::conectar_cliente("data_redis").await?);
    let audit_logger = observability::AuditLogger::new_with_redis(redis.clone(), "webhook_ingress");
    let state = AppState {
        redis,
        normalizers,
        audit_logger,
        pg_client,
        redis_client,
    };

    let app = Router::new()
        // axum 0.8 sintaxe: chaves {param}
        .route(ROTA_WEBHOOK, post(handle_webhook))
        // Cloud API da Meta: um app por ambiente, sem tenant no caminho. GET é
        // o aperto de mão da assinatura do webhook; POST, os eventos.
        .route(
            "/webhook/meta/{app}",
            axum::routing::get(meta::handle_verificacao).post(meta::handle_webhook),
        )
        // Sonda do container. Este serviço não atende no `transport::Server`
        // (é HTTP puro), então o `healthcheck rpc` não o alcança — e sem
        // nenhuma sonda ele era o único ponto de entrada do WhatsApp que podia
        // travar sem que nada acusasse. Responder aqui exercita o roteador do
        // axum, não só a porta aberta.
        .route("/health", axum::routing::get(|| async { "ok" }))
        // A evolution-go manda a mídia em base64 dentro do webhook (até 13 MB
        // de arquivo, ~17 MB codificado). No limite padrão do axum (2 MB) o
        // webhook voltava 413 e a mensagem do cliente se perdia inteira.
        .layer(DefaultBodyLimit::max(LIMITE_DO_WEBHOOK))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:9200").await?;
    tracing::info!("webhook_ingress ouvindo em 0.0.0.0:9200");

    // `with_graceful_shutdown` deixa as requisições em voo terminarem antes de
    // fechar o listener: um webhook do WhatsApp cortado no meio do deploy é
    // mensagem de cliente perdida — a Evolution só reentrega em alguns casos.
    axum::serve(listener, app)
        .with_graceful_shutdown(observability::aguardar_sinal_de_parada())
        .await?;

    observability::shutdown_telemetry();
    Ok(())
}

/// Quem mandou a mensagem: o telefone, o identificador interno do WhatsApp
/// (`…@lid`) ou os dois, como o provedor informou. Só dígitos.
#[derive(Debug, Default, PartialEq, Eq)]
struct Remetente {
    telefone: Option<String>,
    lid: Option<String>,
}

fn extrair_sender(event_type: &str, raw: &serde_json::Value) -> Option<Remetente> {
    // Com o remetente endereçado por LID, o telefone vem no campo alternativo;
    // e o contrário também acontece.
    let (origem, campo, campo_alternativo) = match event_type {
        "messages.upsert" => ("key", "remoteJid", "remoteJidAlt"),
        "Message" => ("Info", "Sender", "SenderAlt"),
        _ => return None,
    };
    let dados = raw.get("data").and_then(|d| d.get(origem))?;
    let ler = |c: &str| dados.get(c).and_then(|j| j.as_str());
    let jid = ler(campo)?;
    let alternativo = ler(campo_alternativo);
    let digitos = |j: &str| Some(domain_whatsapp::telefone::do_jid(j)).filter(|d| !d.is_empty());

    let remetente = if jid.ends_with("@lid") {
        Remetente {
            telefone: alternativo
                .filter(|a| a.ends_with("@s.whatsapp.net"))
                .and_then(digitos),
            lid: digitos(jid),
        }
    } else {
        Remetente {
            telefone: digitos(jid),
            lid: alternativo
                .filter(|a| a.ends_with("@lid"))
                .and_then(digitos),
        }
    };
    (remetente != Remetente::default()).then_some(remetente)
}

/// N8.5/E1 — decide se o evento é de **grupo** e portanto não deve ser ingerido.
///
/// Motivo (herdado da v1, `evolution_sync/services/webhook.py:158-191`): em evento
/// de grupo o `pushName` é do participante que escreveu, não do dono da conversa.
/// Ingerir abre um atendimento individual por participante, com nome errado, e o
/// bot passa a responder dentro do grupo.
///
/// A checagem é **dupla e independente do formato**, porque o campo booleano
/// depende da versão do Evolution Go e não é garantido:
/// 1. `data.isGroup` (payload traduzido) ou `data.Info.IsGroup` (payload cru do Go);
/// 2. fallback pelo sufixo `@g.us` do JID da conversa — `data.key.remoteJid`
///    (traduzido) ou `data.Info.Chat` (cru).
///
/// **Decisão registrada:** não existe "atendimento de grupo" na v2, nem como opção
/// de configuração. Se um dia houver, será um domínio próprio (participantes,
/// menções, autoria), não um atendimento individual disfarçado.
fn evento_de_grupo(raw: &serde_json::Value) -> bool {
    let Some(data) = raw.get("data") else {
        return false;
    };

    let flag = data
        .get("isGroup")
        .or_else(|| data.get("Info").and_then(|i| i.get("IsGroup")))
        .and_then(|g| g.as_bool())
        .unwrap_or(false);
    if flag {
        return true;
    }

    // Fallback pelo JID: só o sufixo importa; o identificador em si é PII e não
    // sai desta função.
    data.get("key")
        .and_then(|k| k.get("remoteJid"))
        .or_else(|| data.get("Info").and_then(|i| i.get("Chat")))
        .and_then(|j| j.as_str())
        .is_some_and(|jid| jid.ends_with("@g.us"))
}

fn extrair_message_id(event_type: &str, raw: &serde_json::Value) -> Option<String> {
    match event_type {
        "messages.upsert" => raw
            .get("data")
            .and_then(|d| d.get("key"))
            .and_then(|k| k.get("id"))
            .and_then(|id| id.as_str())
            .map(|s| s.to_string()),
        "Message" => raw
            .get("data")
            .and_then(|d| d.get("Info"))
            .and_then(|i| i.get("ID"))
            .and_then(|id| id.as_str())
            .map(|s| s.to_string()),
        _ => None,
    }
}

/// N4.2 — consulta `CheckQuota` no data_postgres só para ler `inadimplente`
/// (o recurso "instancias" é irrelevante aqui, descartado). Fail-open: qualquer
/// falha na checagem não bloqueia a ingestão.
async fn verificar_bloqueio_inadimplencia(
    pg_client: &transport::MuxClient,
    tenant_id: uuid::Uuid,
) -> bool {
    let req_payload = serde_json::json!({ "recurso": "instancias" });
    let req_envelope = contracts::Envelope {
        kind: contracts::MessageKind::Request as i32,
        method: "CheckQuota".to_string(),
        tenant_id: tenant_id.to_string(),
        payload: serde_json::to_vec(&req_payload).unwrap_or_default(),
        ..Default::default()
    };
    let resp = match pg_client.call(req_envelope, Duration::from_secs(5)).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(
                "falha ao verificar quota/inadimplência (fail-open): {:?}",
                e
            );
            return false;
        }
    };
    if resp.kind == contracts::MessageKind::Error as i32 {
        tracing::warn!("CheckQuota retornou erro (fail-open)");
        return false;
    }
    let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap_or_default();
    body.get("inadimplente")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// N7.3 — contadores de rate-limit unificados: chama `RegisterRateLimitAttempt`
/// no `data_redis` (mesma fonte usada pelo `runtime_api`), em vez de manter um
/// contador próprio na conexão de bus do webhook (independente da política de
/// eviction do bus). Mesma chave/namespace (`recurso`+`id`) do contador antigo —
/// upgrade transparente, sem descontinuidade na janela em curso.
async fn registrar_rate_limit_unificado(
    redis_client: &transport::MuxClient,
    recurso: &str,
    id: &str,
    window_s: u64,
) -> Result<u64, error_core::AppError> {
    let req_payload = serde_json::json!({ "recurso": recurso, "id": id, "window_s": window_s });
    let req_envelope = contracts::Envelope {
        kind: contracts::MessageKind::Request as i32,
        method: "RegisterRateLimitAttempt".to_string(),
        payload: serde_json::to_vec(&req_payload).unwrap_or_default(),
        ..Default::default()
    };
    let resp = redis_client
        .call(req_envelope, Duration::from_secs(3))
        .await
        .map_err(|e| error_core::AppError::Internal(format!("Falha ao chamar data_redis: {e}")))?;

    if resp.kind == contracts::MessageKind::Error as i32 {
        let msg = resp
            .error
            .map(|err| err.message)
            .unwrap_or_else(|| "Erro desconhecido".to_string());
        return Err(error_core::AppError::Internal(msg));
    }

    let body: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap_or_default();
    Ok(body.get("attempts").and_then(|v| v.as_u64()).unwrap_or(0))
}

/// Decide, a partir da resposta de `IsPhoneWhitelisted`, se o evento deve ser
/// descartado. A whitelist é lista de números a IGNORAR (diretoria/supervisão/
/// testes), não lista de permissão — ver o bloco 3 de `handle_webhook`.
///
/// `None` (resposta sem a flag) resolve para "não ignorar": o caminho normal é
/// ingerir, e um payload inesperado não pode calar a ingestão do tenant inteiro.
fn remetente_deve_ser_ignorado(resposta_whitelist: Option<bool>) -> bool {
    resposta_whitelist.unwrap_or(false)
}

/// Esta requisição barrada merece uma linha na trilha de auditoria?
///
/// Só a **travessia** do teto: a primeira requisição que passou do limite dentro
/// da janela. As outras vão para o log, onde volume não custa.
///
/// Sem isto, a proteção virava amplificação: em 15/09/2026 uma única instância
/// travada no pareamento bateu ~500 vezes por minuto contra um teto de 120, e
/// cada recusa virou uma escrita no Postgres — 185 271 linhas de auditoria em um
/// dia. A informação útil ("esta instância estourou o limite") é uma linha por
/// janela; o resto é a mesma frase repetida.
fn auditar_rate_limit(total: u64, max: u64) -> bool {
    total == max + 1
}

/// O operador pediu o bloqueio por `WEBHOOK_RATE_LIMIT_ENFORCE=true`?
///
/// O pedido é só AVISADO no boot, nunca atendido: o rate limit do webhook é
/// sempre log-only. Motivo: a cota vem depois da validação do token da instância
/// e só conta mensagens, então toda requisição que um 429 recusaria é uma
/// mensagem real, autenticada, do próprio provedor. A Evolution reentrega 4 vezes
/// e desiste, e a mensagem se perde em silêncio (dev, 2026-11-24: 1227 entregas).
/// Como o secret de prod ainda tem `true`, deixar a flag valer faria a próxima
/// release de prod voltar a perder mensagens. A proteção segue pela auditoria da
/// travessia do teto, pelo QuotaGuard e pela idempotência.
fn enforce_rate_limit_pedido(valor: Option<&str>) -> bool {
    valor.is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

/// Este evento consome a cota de rate limit da instância?
///
/// Só mensagens consomem. Recibos de leitura (`Receipt`), presença e conexão são
/// sinalização, não tráfego do tenant, e chegam em volume alto: em 24h de dev,
/// 540 recibos contra 473 mensagens. Contá-los deixava a cota de 120/min ser
/// consumida pela leitura das mensagens enviadas, e a recusa 429 fazia a Evolution
/// reentregar até desistir, perdendo a mensagem real. Eventos que não são
/// mensagem seguem para a normalização mesmo acima do teto.
fn conta_no_rate_limit(event_type: &str) -> bool {
    canonical_event(event_type) == Some("MESSAGE")
}

#[tracing::instrument(
    skip(state, headers, body),
    fields(
        provider    = %params.provider,
        tenant_id   = %params.tenant_id,
        instance_id = params.instance_id,
        event_type  = tracing::field::Empty
    )
)]
async fn handle_webhook(
    Path(params): Path<WebhookPath>,
    headers: axum::http::HeaderMap,
    State(mut state): State<AppState>,
    body: Result<Bytes, BytesRejection>,
) -> Result<impl IntoResponse, StatusCode> {
    // O corpo vem como `Result` para a recusa por tamanho deixar rastro: sem
    // isto o axum devolvia 413 sozinho e a mensagem se perdia (a Evolution
    // desiste após as repetições) sem uma linha no log deste serviço.
    let body = match body {
        Ok(b) => b,
        Err(rejeicao) => return Err(registrar_recusa_do_corpo(ROTA_WEBHOOK, &headers, &rejeicao)),
    };
    let tamanho_do_corpo = body.len();

    let raw: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|e| registrar_corpo_invalido(tamanho_do_corpo, &e))?;

    let event_type = raw.get("event").and_then(|e| e.as_str()).unwrap_or("");
    tracing::Span::current().record("event_type", event_type);

    // 0. Provedor que autentica por outro caminho (assinatura HMAC da Meta)
    // não é aceito aqui: com o token no corpo, alguém que só conhecesse o token
    // da conexão injetaria evento sem a assinatura do app.
    if state
        .normalizers
        .get(params.provider.as_str())
        .is_some_and(|n| !n.aceita_rota_por_token())
    {
        tracing::warn!(provider = %params.provider, "provedor não aceita a rota por token");
        return Err(StatusCode::NOT_FOUND);
    }

    // 1. Extração do Token
    let token = headers
        .get("apikey")
        .or_else(|| headers.get("x-api-key"))
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string())
        .or_else(|| {
            raw.get("instanceToken")
                .or_else(|| raw.get("apikey"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });

    // Carrega o token em SecretString para impedir vazamento acidental em log/Debug.
    let token: SecretString = match token {
        Some(t) => SecretString::from(t),
        None => {
            state.audit_logger.warn(
                params.tenant_id,
                "webhook.rejected",
                "Token de autenticação do webhook ausente",
                serde_json::json!({
                    "provider": params.provider,
                    "instance_id": params.instance_id,
                    "reason": "missing_token"
                }),
                None,
                None,
                None,
            );
            return Err(StatusCode::UNAUTHORIZED);
        }
    };

    // 2. Chamada RPC VerifyWhatsappInstanceToken
    let req_payload = serde_json::json!({
        "id": params.instance_id,
        "token": token.expose_secret()
    });
    let req_envelope = contracts::Envelope {
        kind: contracts::MessageKind::Request as i32,
        method: "VerifyWhatsappInstanceToken".to_string(),
        tenant_id: params.tenant_id.to_string(),
        payload: serde_json::to_vec(&req_payload).unwrap(),
        ..Default::default()
    };
    let resp = state
        .pg_client
        .call(req_envelope, Duration::from_secs(5))
        .await
        .map_err(|e| {
            tracing::error!("Falha na chamada RPC VerifyWhatsappInstanceToken: {:?}", e);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    if resp.kind == contracts::MessageKind::Error as i32 {
        let err_msg = resp
            .error
            .as_ref()
            .map(|e| e.message.as_str())
            .unwrap_or("Erro interno");
        tracing::error!("Erro RPC ao verificar token: {}", err_msg);
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }

    let resp_payload: serde_json::Value =
        serde_json::from_slice(&resp.payload).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let is_valid = resp_payload
        .get("valid")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    // O provedor do CAMINHO tem de ser o da conexão. Resposta sem o campo
    // (data_postgres anterior a esta mudança, durante o deploy) não bloqueia.
    let provedor_confere = provedor_da_conexao_confere(
        resp_payload.get("provider").and_then(|v| v.as_str()),
        &params.provider,
    );
    if is_valid && !provedor_confere {
        state.audit_logger.warn(
            params.tenant_id,
            "webhook.rejected",
            "Provedor do webhook diferente do provedor da conexão",
            serde_json::json!({
                "provider": params.provider,
                "instance_id": params.instance_id,
                "reason": "provider_mismatch"
            }),
            None,
            None,
            None,
        );
        return Err(StatusCode::UNAUTHORIZED);
    }

    if !is_valid {
        state.audit_logger.warn(
            params.tenant_id,
            "webhook.rejected",
            "Token de autenticação do webhook inválido",
            serde_json::json!({
                "provider": params.provider,
                "instance_id": params.instance_id,
                "reason": "invalid_token"
            }),
            None,
            None,
            None,
        );
        return Err(StatusCode::UNAUTHORIZED);
    }

    // Só depois da autenticação: corpo grande de quem não é a Evolution não
    // pode sujar o sinal de mídia embutida.
    avisar_corpo_grande(tamanho_do_corpo);

    processar_evento(&mut state, &params, event_type, &raw).await
}

/// `true` quando o provedor gravado na conexão é o do caminho do webhook, ou
/// quando a resposta não o trouxe (compatibilidade durante o deploy).
fn provedor_da_conexao_confere(da_conexao: Option<&str>, do_caminho: &str) -> bool {
    match da_conexao {
        None => true,
        Some(p) => p.is_empty() || p == do_caminho,
    }
}

/// Pipeline comum a todo provedor depois da autenticação: descarte de grupo,
/// rate limit, normalização, inadimplência, números ignorados, idempotência
/// pelo id nativo da mensagem e publicação no barramento.
///
/// `raw` já está no formato canônico do barramento (o da Evolution/Baileys,
/// `data.key.remoteJid`…), que é o que o worker interpreta. Provedor com
/// formato próprio traduz ANTES de chegar aqui (ver `meta::traduzir_mensagem`).
async fn processar_evento(
    state: &mut AppState,
    params: &WebhookPath,
    event_type: &str,
    raw: &serde_json::Value,
) -> Result<StatusCode, StatusCode> {
    // 2b-bis. N8.5/E1 — descarte de evento de grupo.
    //
    // Vem ANTES do rate limit e da idempotência de propósito: grupo não é tráfego
    // legítimo do tenant, então não pode consumir a cota da instância nem gravar
    // chave de idempotência para uma mensagem que jamais será ingerida.
    //
    // Responde 202, nunca erro: devolver erro faz a Evolution reentregar o evento
    // em retry infinito, sem nunca ter sucesso — mesmo raciocínio já aplicado no
    // descarte por whitelist logo abaixo.
    if evento_de_grupo(raw) {
        // INFO, não WARN: descartar grupo é o comportamento correto e esperado.
        // WARN aqui poluiria o alerta de anomalia com o caso normal.
        tracing::info!(
            motivo = "grupo",
            event_type,
            "Evento de grupo descartado na ingestão"
        );
        observability::usage_metrics::registrar_evento_descartado(
            &params.tenant_id.to_string(),
            "grupo",
        );
        return Ok(StatusCode::ACCEPTED);
    }

    // 2c. Rate limiting amplo por instância/tenant (N4.4). N7.3: contador
    // unificado via RPC no data_redis (mesma fonte do runtime_api), não mais um
    // contador próprio na conexão de bus deste serviço. Fail-open: erro na
    // checagem não derruba a ingestão (mesmo espírito do QuotaGuard).
    // Só mensagens entram na cota: recibos, presença e conexão são sinalização
    // (ver `conta_no_rate_limit`).
    if conta_no_rate_limit(event_type) {
        let max = env::var("WEBHOOK_RATE_LIMIT_MAX")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(120);
        let window_s = env::var("WEBHOOK_RATE_LIMIT_WINDOW_S")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(60);
        // Sempre log-only: excesso é medido e auditado, a mensagem segue. Ver
        // `enforce_rate_limit_pedido` para o motivo de não haver 429 aqui.
        let id = format!("{}:{}", params.tenant_id, params.instance_id);
        match registrar_rate_limit_unificado(&state.redis_client, "webhook", &id, window_s).await {
            Ok(total) if total > max => {
                // Todas as requisições barradas aparecem no log; na AUDITORIA
                // entra só a TRAVESSIA do teto — a primeira que passou do limite
                // nesta janela.
                //
                // Auditar cada uma transformava a proteção em amplificação: em
                // 15/09 foram 185 271 linhas de `webhook.rejected` em um dia,
                // porque uma instância batia 500 vezes por minuto contra um teto
                // de 120 e cada recusa virava uma escrita no Postgres. O que o
                // dono da conta precisa saber é "esta instância estourou o
                // limite", não a contagem individual das tentativas.
                tracing::warn!(
                    provider = %params.provider,
                    instance_id = params.instance_id,
                    attempts = total,
                    max,
                    "Rate limit do webhook excedido (log-only; ingestão seguiu)"
                );
                if auditar_rate_limit(total, max) {
                    state.audit_logger.warn(
                        params.tenant_id,
                        "webhook.rejected",
                        "Rate limit do webhook excedido (log-only; ingestão seguiu)",
                        serde_json::json!({
                            "provider": params.provider,
                            "instance_id": params.instance_id,
                            "reason": "rate_limited",
                            "attempts": total,
                            "max": max,
                            // Mantido na trilha para quem consulta pelo campo:
                            // o rate limit do webhook nunca recusa.
                            "enforce": false,
                            // Deixa explícito para quem lê a trilha que esta linha
                            // representa a janela inteira, não uma requisição.
                            "janela_s": window_s,
                            "evento": "travessia_do_teto"
                        }),
                        None,
                        None,
                        None,
                    );
                }
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(
                    "falha ao registrar rate limit do webhook (fail-open): {:?}",
                    e
                );
            }
        }
    }

    let normalizado = if let Some(normalizer) = state.normalizers.get(params.provider.as_str()) {
        normalizer.normalize(event_type, raw, params.tenant_id, params.instance_id)
    } else {
        tracing::warn!(provider = %params.provider, "Provedor desconhecido no path do webhook");
        None
    };

    if let Some((topic, envelope)) = normalizado {
        let is_msg_event = topic == "whatsapp.message.received" || topic == "message.received";

        // 2b. QuotaGuard — bloqueio por inadimplência (N4.2). Log-only por padrão
        // (SMARTCORE_QUOTA_ENFORCE=false); vira 402 real quando a flag é true.
        if is_msg_event {
            let inadimplente =
                verificar_bloqueio_inadimplencia(&state.pg_client, params.tenant_id).await;
            if inadimplente {
                let enforce = env::var("SMARTCORE_QUOTA_ENFORCE")
                    .map(|v| v.eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                if enforce {
                    // Rejeição real: evento pontual na trilha de auditoria.
                    state.audit_logger.warn(
                        params.tenant_id,
                        "webhook.rejected",
                        "Ingestão rejeitada: assinatura inadimplente",
                        serde_json::json!({
                            "provider": params.provider,
                            "instance_id": params.instance_id,
                            "reason": "inadimplencia",
                            "enforced": true
                        }),
                        None,
                        None,
                        None,
                    );
                    return Err(StatusCode::PAYMENT_REQUIRED);
                }
                // Log-only: não auditar por-mensagem (inundaria a trilha para um
                // tenant inadimplente com tráfego). Apenas sinaliza no log; as
                // métricas de uso captam o volume.
                tracing::warn!(
                    tenant_id = %params.tenant_id,
                    instance_id = params.instance_id,
                    "assinatura inadimplente detectada (log-only; SMARTCORE_QUOTA_ENFORCE=false)"
                );
            }
        }

        // 3. Whitelist de remetentes IGNORADOS.
        //
        // Semântica (doc_dev/modelagem_dados/06_modulo_integracoes.md §WhiteList,
        // herdada da v1): a lista cadastra "números que devem ser completamente
        // ignorados pelas automações do Bot" — diretoria, supervisão, números de
        // teste — para que interagir com a instância não abra atendimento nem gaste
        // token de IA. Estar na lista é motivo para DESCARTAR o evento.
        //
        // A implementação anterior fazia o oposto (`if !whitelisted → 403`),
        // tratando a tabela como lista de permissão: com a base migrada da v1, que
        // contém só um punhado de números internos, TODO cliente real seria
        // rejeitado com 403 e nenhuma mensagem entraria no sistema — e os números
        // que deviam ser ignorados seriam os únicos atendidos.
        if is_msg_event {
            if let Some(remetente) = extrair_sender(event_type, raw) {
                // Vão os dois: a lista pode ter um ou outro, e o par precisa
                // ser guardado mesmo quando a mensagem é descartada aqui.
                let wl_payload = serde_json::json!({
                    "phone": remetente.telefone,
                    "lid": remetente.lid,
                    "instance_id": params.instance_id
                });
                let wl_envelope = contracts::Envelope {
                    kind: contracts::MessageKind::Request as i32,
                    method: "IsPhoneWhitelisted".to_string(),
                    tenant_id: params.tenant_id.to_string(),
                    payload: serde_json::to_vec(&wl_payload).unwrap(),
                    ..Default::default()
                };

                let wl_resp = state
                    .pg_client
                    .call(wl_envelope, Duration::from_secs(5))
                    .await
                    .map_err(|e| {
                        tracing::error!("Falha RPC IsPhoneWhitelisted: {:?}", e);
                        StatusCode::INTERNAL_SERVER_ERROR
                    })?;

                if wl_resp.kind == contracts::MessageKind::Error as i32 {
                    return Err(StatusCode::INTERNAL_SERVER_ERROR);
                }

                let wl_body: serde_json::Value = serde_json::from_slice(&wl_resp.payload)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

                let na_lista_de_ignorados = remetente_deve_ser_ignorado(
                    wl_body.get("whitelisted").and_then(|v| v.as_bool()),
                );
                if na_lista_de_ignorados {
                    state.audit_logger.info(
                        params.tenant_id,
                        "webhook.ignored",
                        "Mensagem ignorada: remetente está na whitelist de números ignorados",
                        serde_json::json!({
                            "provider": params.provider,
                            "instance_id": params.instance_id,
                            "phone": mascarar_telefone(
                                remetente
                                    .telefone
                                    .as_deref()
                                    .or(remetente.lid.as_deref())
                                    .unwrap_or_default()
                            ),
                            "reason": "remetente_ignorado"
                        }),
                        None,
                        None,
                        None,
                    );
                    // 202: o webhook foi processado com sucesso — a decisão foi não
                    // ingerir. Devolver erro faria a Evolution reentregar o evento
                    // em retry, sem nunca ter sucesso.
                    return Ok(StatusCode::ACCEPTED);
                }
            }
        }

        // 4. Verificação de Idempotência. A chave gravada aqui é desfeita se a
        // publicação falhar (passo 5): senão a reentrega do provedor, que é o
        // que recupera a mensagem, seria descartada como duplicada.
        let mut chave_de_idempotencia: Option<String> = None;
        if is_msg_event {
            if let Some(msg_id) = extrair_message_id(event_type, raw) {
                let key = format!("webhook:idempotency:{}:{}", params.tenant_id, msg_id);
                let set_res: Result<bool, _> = redis::cmd("SET")
                    .arg(&key)
                    .arg("1")
                    .arg("NX")
                    .arg("EX")
                    .arg(86400)
                    .query_async(&mut state.redis)
                    .await;

                match set_res {
                    Ok(inserted) => {
                        if inserted {
                            chave_de_idempotencia = Some(key.clone());
                        }
                        if !inserted {
                            state.audit_logger.info(
                                params.tenant_id,
                                "webhook.duplicated",
                                "Webhook duplicado rejeitado",
                                serde_json::json!({
                                    "provider": params.provider,
                                    "instance_id": params.instance_id,
                                    "message_id": msg_id
                                }),
                                None,
                                None,
                                None,
                            );
                            return Ok(StatusCode::ACCEPTED);
                        }
                    }
                    Err(e) => {
                        tracing::error!("Erro de Redis na idempotência: {:?}", e);
                    }
                }
            }
        }

        // 5. Publicação no barramento.
        // Semeia o traceparent W3C a partir do span atual para fechar a cadeia de trace
        // distribuído webhook → bus → worker → RPC data_*.
        let mut carrier = std::collections::HashMap::new();
        observability::injetar_contexto_atual(&mut carrier);
        let envelope = if let Some(tp) = carrier.get("traceparent") {
            envelope.com_traceparent(tp.clone())
        } else {
            envelope
        };

        if let Err(e) = bus::publicar_evento(&mut state.redis, &envelope).await {
            tracing::error!("Falha ao publicar evento no barramento: {:?}", e);
            if let Some(chave) = chave_de_idempotencia {
                let desfeita: Result<i64, _> = redis::cmd("DEL")
                    .arg(&chave)
                    .query_async(&mut state.redis)
                    .await;
                if let Err(e) = desfeita {
                    tracing::error!("chave de idempotência não desfeita: {:?}", e);
                }
            }
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        tracing::info!(topico = topic, "Evento normalizado publicado no barramento");

        if is_msg_event {
            observability::usage_metrics::registrar_mensagem(
                &params.tenant_id.to_string(),
                observability::usage_metrics::DirecaoMensagem::Recebida,
            );
        }
    } else {
        tracing::debug!(
            event = event_type,
            "Evento ignorado (não mapeado para este provedor)"
        );
    }

    // Recebimento de webhook NÃO é evento de auditoria — é telemetria, e vai para
    // o log estruturado, onde o volume não custa nada.
    //
    // Auditar cada chegada custou caro: uma instância travada no pareamento faz a
    // Evolution regenerar o QR e disparar um webhook a cada poucos segundos, sem
    // fim. Medido em 2026-09-16 no banco de dev: 381 363 das 382 670 linhas do
    // `audit_log` eram `webhook.received`/`webhook.rejected` de QR code — 212 MB
    // de 225 MB do banco, 99,7% da trilha. Os 1 306 eventos que a auditoria existe
    // para guardar (convite, permissão, chave de API, assinatura) ficaram
    // soterrados, impossíveis de ler.
    //
    // É a mesma política que o caminho de inadimplência acima já aplicava, com a
    // mesma justificativa escrita lá: não auditar por-mensagem, senão a trilha
    // inunda. O critério do 08 §4.2 é estado sensível ou crítico; a chegada de um
    // webhook não é nenhum dos dois.
    tracing::info!(
        provider = %params.provider,
        instance_id = params.instance_id,
        event_type = event_type,
        "Webhook recebido e processado com sucesso"
    );

    Ok(StatusCode::ACCEPTED)
}

fn canonical_event(raw: &str) -> Option<&'static str> {
    match raw {
        "MESSAGE" | "messages.upsert" | "Message" | "MESSAGES_UPSERT" | "MESSAGE_UPSERT" => {
            Some("MESSAGE")
        }
        "CONNECTION" | "connection.update" | "Connection" | "CONNECTION_UPDATE" | "CONNECTED"
        | "DISCONNECTED" | "LOGGEDOUT" | "LOGGED_OUT" | "LOGOUT" => Some("CONNECTION"),
        "MESSAGE_UPDATE" | "messages.update" | "MESSAGE_UPDATE_RAW" => Some("MESSAGE_UPDATE"),
        "PRESENCE" | "presence.update" | "Presence" | "PRESENCE_UPDATE" => Some("PRESENCE"),
        "CONTACTS" | "contacts.update" | "Contacts" | "CONTACTS_UPDATE" => Some("CONTACTS"),
        // evolution-go: `Contact` (agenda do aparelho) e `PushName` (nome de
        // perfil mudou) chegam no singular, com os campos do whatsmeow (`JID`,
        // `JIDAlt`, `NewPushName`); o worker trata os dois formatos.
        "Contact" | "CONTACT" | "PushName" | "PUSH_NAME" | "PUSHNAME" => Some("CONTACTS"),
        // evolution-go: a foto de perfil de alguém mudou (`events.Picture`).
        "Picture" | "PICTURE" => Some("PICTURE"),
        "QRCODE" | "qrcode.updated" | "QRCode" | "QRCODE_UPDATED" => Some("QRCODE"),
        // Recibo de entrega/leitura da evolution-go (o `events.Receipt` do whatsmeow).
        "Receipt" | "READ_RECEIPT" | "RECEIPT" => Some("RECEIPT"),
        // evolution-go: histórico de conversas do aparelho (`events.HistorySync`),
        // assinado como `HISTORY_SYNC`. Chega cru, do whatsmeow, em lotes de MB.
        "HistorySync" | "HISTORY_SYNC" | "history.sync" | "HISTORYSYNC" => Some("HISTORY_SYNC"),
        _ => {
            let normalized = raw.to_uppercase().replace('.', "_");
            let normalized_singular = if normalized.ends_with('S') {
                normalized[..normalized.len() - 1].to_string()
            } else {
                normalized.clone()
            };

            match normalized.as_str() {
                "MESSAGE" | "MESSAGES_UPSERT" | "MESSAGE_UPSERT" => Some("MESSAGE"),
                "CONNECTION" | "CONNECTION_UPDATE" | "CONNECTED" | "DISCONNECTED" | "LOGGEDOUT"
                | "LOGGED_OUT" | "LOGOUT" => Some("CONNECTION"),
                "MESSAGE_UPDATE" | "MESSAGES_UPDATE" => Some("MESSAGE_UPDATE"),
                "PRESENCE" | "PRESENCE_UPDATE" => Some("PRESENCE"),
                "CONTACTS" | "CONTACTS_UPDATE" => Some("CONTACTS"),
                "QRCODE" | "QRCODE_UPDATED" => Some("QRCODE"),
                _ => match normalized_singular.as_str() {
                    "MESSAGE" => Some("MESSAGE"),
                    "CONNECTION" => Some("CONNECTION"),
                    "MESSAGE_UPDATE" => Some("MESSAGE_UPDATE"),
                    "PRESENCE" => Some("PRESENCE"),
                    "CONTACTS" => Some("CONTACTS"),
                    "QRCODE" => Some("QRCODE"),
                    _ => None,
                },
            }
        }
    }
}

fn translate_go_payload(payload: &serde_json::Value) -> serde_json::Value {
    let Some(data) = payload.get("data").and_then(|d| d.as_object()) else {
        return payload.clone();
    };
    let Some(info) = data.get("Info").and_then(|i| i.as_object()) else {
        return payload.clone();
    };

    let chat = info.get("Chat").and_then(|c| c.as_str()).unwrap_or("");
    let sender = info.get("Sender").and_then(|s| s.as_str()).unwrap_or("");
    // O endereço alternativo do CHAT (o telefone, quando o WhatsApp endereça a
    // conversa por LID). Numa mensagem que chega, é o do remetente; numa que o
    // próprio aparelho enviou (`IsFromMe`), é o do destinatário — o
    // `SenderAlt` seria o nosso número, e a conversa iria parar no contato
    // errado.
    let de_mim = info
        .get("IsFromMe")
        .and_then(|f| f.as_bool())
        .unwrap_or(false);
    let alt = if de_mim {
        info.get("RecipientAlt")
    } else {
        info.get("SenderAlt")
    }
    .and_then(|a| a.as_str())
    .unwrap_or("");

    let ts_raw = info.get("Timestamp");
    let ts_val = if let Some(ts_str) = ts_raw.and_then(|t| t.as_str()) {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts_str) {
            serde_json::json!(dt.timestamp())
        } else {
            ts_raw.cloned().unwrap_or(serde_json::Value::Null)
        }
    } else {
        ts_raw.cloned().unwrap_or(serde_json::Value::Null)
    };

    let go_message = data.get("Message").unwrap_or(&serde_json::Value::Null);
    let media_type = info.get("MediaType").and_then(|m| m.as_str()).unwrap_or("");

    let mut message_out = go_message.clone();
    if let Some(m) = message_out.as_object_mut() {
        m.remove("base64");
    }
    let mut message_type_out = serde_json::Value::Null;

    if !media_type.is_empty() {
        let sub_key = format!("{}Message", media_type);
        if let Some(sub_val) = go_message.get(&sub_key).and_then(|s| s.as_object()) {
            let mut sub = sub_val.clone();

            if let Some(url_val) = sub.get("URL") {
                if !sub.contains_key("url") {
                    sub.insert("url".to_string(), url_val.clone());
                }
            }
            if let Some(sha_val) = sub.get("fileSHA256") {
                if !sub.contains_key("fileSha256") {
                    sub.insert("fileSha256".to_string(), sha_val.clone());
                }
            }
            if let Some(enc_sha_val) = sub.get("fileEncSHA256") {
                if !sub.contains_key("fileEncSha256") {
                    sub.insert("fileEncSha256".to_string(), enc_sha_val.clone());
                }
            }

            // O base64 que a evolution-go embute (até ~17 MB) não segue para o
            // barramento: o worker baixa a mídia pelo provedor, e um evento desse
            // tamanho pesaria em cada consumidor do stream.
            sub.remove("base64");

            message_out = serde_json::json!({
                &sub_key: sub
            });
            message_type_out = serde_json::json!(sub_key);
        }
    }

    serde_json::json!({
        "event": payload.get("event"),
        "instance": payload.get("instanceName").or_else(|| payload.get("instance")),
        "sender": if !sender.is_empty() { sender } else { chat },
        "apikey": payload.get("instanceToken").or_else(|| payload.get("apikey")),
        "data": {
            "key": {
                "remoteJid": chat,
                "remoteJidAlt": alt,
                "fromMe": info.get("IsFromMe").and_then(|f| f.as_bool()).unwrap_or(false),
                "id": info.get("ID"),
                "addressingMode": info.get("AddressingMode"),
            },
            "pushName": info.get("PushName"),
            "message": message_out,
            "messageType": message_type_out,
            "messageTimestamp": ts_val,
            "instanceId": payload.get("instanceId"),
            "isGroup": info.get("IsGroup").and_then(|g| g.as_bool()).unwrap_or(false),
            "mediaType": media_type,
        }
    })
}

struct EvolutionNormalizer;

impl WebhookNormalizer for EvolutionNormalizer {
    fn provider_name(&self) -> &'static str {
        "evolution"
    }

    fn normalize(
        &self,
        event: &str,
        raw: &serde_json::Value,
        tenant_id: uuid::Uuid,
        instance_id: i32,
    ) -> Option<(&'static str, contracts::TenantEnvelope<serde_json::Value>)> {
        let canonical = canonical_event(event)?;

        // O recibo não tem `Info`: vira direto o evento de status que o worker
        // já sabe aplicar. Tipo que não muda o ✓ (retry, sender…) é descartado.
        if canonical == "RECEIPT" {
            let status = status_do_recibo(raw)?;
            let topic = "whatsapp.message.status";
            return Some((
                topic,
                contracts::TenantEnvelope::novo(
                    tenant_id,
                    topic.to_string(),
                    build_message_payload(&status, instance_id),
                ),
            ));
        }

        // Histórico do aparelho: o lote cru (vários MB, com o token da
        // instância no corpo) NÃO vai para o barramento. Sai daqui só o texto
        // das conversas individuais, cortado por conversa e por lote; o resto
        // é contado na métrica.
        if canonical == "HISTORY_SYNC" {
            let lote = domain_whatsapp::historico::extrair(
                raw.get("data")?,
                domain_whatsapp::historico::Limites::default(),
            );
            registrar_contagem_do_historico(&lote);
            if lote.conversas.is_empty() {
                return None;
            }
            let topic = "whatsapp.history.sync";
            return Some((
                topic,
                contracts::TenantEnvelope::novo(
                    tenant_id,
                    topic.to_string(),
                    serde_json::json!({
                        "instance_id": instance_id,
                        "provider": "evolution",
                        "lote": lote,
                    }),
                ),
            ));
        }

        let translated = if raw.get("data").and_then(|d| d.get("Info")).is_some() {
            translate_go_payload(raw)
        } else {
            raw.clone()
        };

        let (topic, payload) = match canonical {
            "MESSAGE" => (
                "whatsapp.message.received",
                build_message_payload(&translated, instance_id),
            ),
            "CONNECTION" => (
                "whatsapp.connection.updated",
                build_connection_payload(&translated, instance_id),
            ),
            "MESSAGE_UPDATE" => (
                "whatsapp.message.status",
                build_message_payload(&translated, instance_id),
            ),
            "PRESENCE" => (
                "whatsapp.presence.updated",
                build_message_payload(&translated, instance_id),
            ),
            "CONTACTS" => (
                "whatsapp.contact.updated",
                build_message_payload(&translated, instance_id),
            ),
            // O worker pede a sincronização da foto do contato (se ele existir).
            "PICTURE" => (
                "whatsapp.contact.picture",
                build_message_payload(&translated, instance_id),
            ),
            _ => return None,
        };

        Some((
            topic,
            contracts::TenantEnvelope::novo(tenant_id, topic.to_string(), payload),
        ))
    }
}

/// Log e métrica do que o lote de histórico trouxe e do que ficou de fora.
/// Só contagens: telefone e texto não saem daqui.
fn registrar_contagem_do_historico(lote: &domain_whatsapp::historico::LoteDoHistorico) {
    use observability::usage_metrics::registrar_historico_whatsapp as registrar;
    let c = lote.contagem;
    registrar("recebida", c.recebidas);
    registrar("fora_de_conversa_individual", c.fora_de_conversa_individual);
    registrar("sem_texto", c.sem_texto);
    registrar("acima_do_limite", c.acima_do_limite);
    registrar("repetida_no_lote", c.repetidas_no_lote);
    tracing::info!(
        tipo_de_sync = lote.tipo_de_sync,
        conversas = lote.conversas.len(),
        aproveitadas = lote.total_de_mensagens(),
        recebidas = c.recebidas,
        fora_de_conversa_individual = c.fora_de_conversa_individual,
        sem_texto = c.sem_texto,
        acima_do_limite = c.acima_do_limite,
        repetidas_no_lote = c.repetidas_no_lote,
        "histórico do WhatsApp recebido"
    );
}

/// O recibo da evolution-go no formato de status que o worker aplica:
/// `{"data": {"status", "key": {"id"}, "ids": [...]}}`.
///
/// O whatsmeow manda `Type` vazio para "entregue", `read` para lida e `played`
/// para áudio ouvido. `read-self` é a leitura feita no próprio aparelho do
/// negócio (de mensagem do cliente), não muda o ✓ do que enviamos.
fn status_do_recibo(raw: &serde_json::Value) -> Option<serde_json::Value> {
    let data = raw.get("data")?;
    let ids: Vec<String> = data
        .get("MessageIDs")
        .and_then(|v| v.as_array())?
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.is_empty())
        .collect();
    let primeiro = ids.first()?.clone();
    let tipo = data.get("Type").and_then(|v| v.as_str()).unwrap_or("");
    let status = match tipo {
        "" | "delivered" => "delivered",
        "read" | "played" => "read",
        _ => return None,
    };
    Some(serde_json::json!({
        "data": {
            "status": status,
            "key": { "id": primeiro },
            "ids": ids,
        }
    }))
}

fn build_message_payload(raw: &serde_json::Value, instance_id: i32) -> serde_json::Value {
    serde_json::json!({
        "instance_id": instance_id,
        "provider": "evolution",
        "raw_event": raw
    })
}

fn build_connection_payload(raw: &serde_json::Value, instance_id: i32) -> serde_json::Value {
    let state = raw
        .get("data")
        .and_then(|d| d.get("state").or_else(|| d.get("status")))
        .and_then(|s| s.as_str())
        .unwrap_or("unknown");

    let normalized_state = match state {
        "open" | "connected" => "connected",
        "close" | "disconnected" | "loggedOut" => "disconnected",
        "connecting" => "connecting",
        _ => "unknown",
    };

    serde_json::json!({
        "instance_id": instance_id,
        "provider": "evolution",
        "state": normalized_state,
        "raw_event": raw
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use tower::ServiceExt;

    #[test]
    fn recibo_de_leitura_vira_status_com_todos_os_ids() {
        let raw = json!({
            "event": "Receipt",
            "data": {
                "Chat": "558897141275@s.whatsapp.net",
                "MessageIDs": ["3EB0A", "3EB0B"],
                "Type": "read"
            }
        });
        let (topico, env) = EvolutionNormalizer
            .normalize("Receipt", &raw, uuid::Uuid::nil(), 181)
            .expect("recibo de leitura vira evento");
        assert_eq!(topico, "whatsapp.message.status");
        let data = &env.payload["raw_event"]["data"];
        assert_eq!(data["status"], "read");
        assert_eq!(data["key"]["id"], "3EB0A");
        assert_eq!(data["ids"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn historico_do_aparelho_vira_lote_compacto_sem_o_corpo_cru() {
        for evento in ["HistorySync", "HISTORY_SYNC"] {
            assert_eq!(canonical_event(evento), Some("HISTORY_SYNC"), "{evento}");
        }
        let raw = json!({
            "event": "HistorySync",
            "instanceToken": "nao-pode-ir-para-o-barramento",
            "data": { "Data": { "syncType": 3, "conversations": [
                { "ID": "5511900000001@s.whatsapp.net", "messages": [
                    { "message": { "key": { "remoteJID": "5511900000001@s.whatsapp.net",
                                            "fromMe": false, "ID": "H1" },
                                   "message": { "conversation": "oi" },
                                   "messageTimestamp": 1_700_000_000 } }
                ]},
                { "ID": "120363000000000000@g.us", "messages": [
                    { "message": { "key": { "fromMe": false, "ID": "G1" },
                                   "message": { "conversation": "grupo" },
                                   "messageTimestamp": 1_700_000_000 } }
                ]}
            ]}}
        });
        let (topico, env) = EvolutionNormalizer
            .normalize("HistorySync", &raw, uuid::Uuid::nil(), 181)
            .expect("histórico com texto vira evento");
        assert_eq!(topico, "whatsapp.history.sync");
        assert_eq!(env.payload["instance_id"], 181);
        let conversas = env.payload["lote"]["conversas"].as_array().unwrap();
        assert_eq!(conversas.len(), 1, "o grupo fica de fora");
        assert_eq!(conversas[0]["mensagens"][0]["message_id"], "H1");
        assert_eq!(
            env.payload["lote"]["contagem"]["fora_de_conversa_individual"],
            1
        );
        assert!(
            !env.payload
                .to_string()
                .contains("nao-pode-ir-para-o-barramento"),
            "o token da instância não pode sair do ingress"
        );

        // Lote sem nada aproveitável não publica evento nenhum.
        let so_grupo = json!({ "event": "HistorySync", "data": { "Data": { "conversations": [
            { "ID": "120363000000000000@g.us", "messages": [] }
        ]}}});
        assert!(EvolutionNormalizer
            .normalize("HistorySync", &so_grupo, uuid::Uuid::nil(), 181)
            .is_none());
    }

    #[test]
    fn midia_da_evolution_go_segue_sem_o_base64() {
        let raw = json!({
            "event": "Message",
            "data": {
                "Info": { "ID": "A1", "Chat": "5588@s.whatsapp.net", "MediaType": "audio" },
                "Message": {
                    "audioMessage": { "URL": "https://mmg", "mimetype": "audio/ogg" },
                    "base64": "QUJD"
                }
            }
        });
        let t = translate_go_payload(&raw);
        let audio = &t["data"]["message"]["audioMessage"];
        assert_eq!(audio["url"], "https://mmg");
        assert!(audio.get("base64").is_none());
    }

    #[test]
    fn contato_e_nome_de_perfil_no_singular_viram_contatos() {
        for evento in ["Contact", "CONTACT", "PushName", "PUSH_NAME", "Contacts"] {
            assert_eq!(canonical_event(evento), Some("CONTACTS"), "{evento}");
        }
        let raw = json!({
            "event": "PushName",
            "data": {
                "JID": "82506422431828@lid",
                "JIDAlt": "558899990000@s.whatsapp.net",
                "OldPushName": "",
                "NewPushName": "Maria"
            }
        });
        let (topico, env) = EvolutionNormalizer
            .normalize("PushName", &raw, uuid::Uuid::nil(), 181)
            .expect("PushName vira evento de contato");
        assert_eq!(topico, "whatsapp.contact.updated");
        assert_eq!(env.payload["raw_event"]["data"]["NewPushName"], "Maria");
        assert_eq!(env.payload["instance_id"], 181);
    }

    #[test]
    fn foto_de_perfil_alterada_vira_evento_proprio() {
        assert_eq!(canonical_event("Picture"), Some("PICTURE"));
        assert_eq!(canonical_event("PICTURE"), Some("PICTURE"));
        let raw = json!({
            "event": "Picture",
            "data": {
                "JID": "558899990000@s.whatsapp.net",
                "Author": "558899990000@s.whatsapp.net",
                "Timestamp": "2026-12-10T01:00:00Z",
                "Remove": false,
                "PictureID": "1700000000"
            }
        });
        let (topico, env) = EvolutionNormalizer
            .normalize("Picture", &raw, uuid::Uuid::nil(), 181)
            .expect("Picture vira evento");
        assert_eq!(topico, "whatsapp.contact.picture");
        assert_eq!(
            env.payload["raw_event"]["data"]["JID"],
            "558899990000@s.whatsapp.net"
        );
        // Foto não é mensagem: não entra na cota do webhook.
        assert!(!conta_no_rate_limit("Picture"));
    }

    #[test]
    fn recibo_sem_tipo_e_entrega() {
        let raw = json!({ "event": "Receipt", "data": { "MessageIDs": ["3EB0A"], "Type": "" } });
        let (_, env) = EvolutionNormalizer
            .normalize("Receipt", &raw, uuid::Uuid::nil(), 181)
            .unwrap();
        assert_eq!(env.payload["raw_event"]["data"]["status"], "delivered");
    }

    #[test]
    fn recibo_que_nao_muda_o_status_e_descartado() {
        for tipo in ["read-self", "retry", "sender"] {
            let raw =
                json!({ "event": "Receipt", "data": { "MessageIDs": ["3EB0A"], "Type": tipo } });
            assert!(EvolutionNormalizer
                .normalize("Receipt", &raw, uuid::Uuid::nil(), 181)
                .is_none());
        }
    }

    /// A lista de ignorados guarda telefone: remetente por LID confere pelo
    /// alternativo.
    #[test]
    fn remetente_por_lid_confere_a_lista_pelo_telefone() {
        let remetente = |telefone: Option<&str>, lid: Option<&str>| {
            Some(Remetente {
                telefone: telefone.map(Into::into),
                lid: lid.map(Into::into),
            })
        };
        let par = || remetente(Some("558899990000"), Some("82506422431828"));
        let go = json!({ "data": { "Info": {
            "Sender": "82506422431828@lid",
            "SenderAlt": "558899990000@s.whatsapp.net"
        } } });
        assert_eq!(extrair_sender("Message", &go), par());

        // O contrário: o telefone no campo principal, o LID no alternativo.
        let invertido = json!({ "data": { "Info": {
            "Sender": "558899990000@s.whatsapp.net",
            "SenderAlt": "82506422431828@lid"
        } } });
        assert_eq!(extrair_sender("Message", &invertido), par());

        let v2 = json!({ "data": { "key": {
            "remoteJid": "82506422431828@lid",
            "remoteJidAlt": "558899990000@s.whatsapp.net"
        } } });
        assert_eq!(extrair_sender("messages.upsert", &v2), par());

        let sem_alt = json!({ "data": { "Info": { "Sender": "558811112222@s.whatsapp.net" } } });
        assert_eq!(
            extrair_sender("Message", &sem_alt),
            remetente(Some("558811112222"), None)
        );

        // Só o LID: segue marcado, para não ser lido como telefone.
        let so_lid = json!({ "data": { "Info": { "Sender": "82506422431828@lid" } } });
        assert_eq!(
            extrair_sender("Message", &so_lid),
            remetente(None, Some("82506422431828"))
        );
    }

    /// O JID alternativo segue o lado da conversa: remetente quando a mensagem
    /// chega, destinatário quando o próprio aparelho enviou.
    #[test]
    fn traducao_go_escolhe_o_alternativo_do_chat() {
        let chegando = json!({
            "event": "Message",
            "data": { "Info": {
                "Chat": "82506422431828@lid", "Sender": "82506422431828@lid",
                "SenderAlt": "558899990000@s.whatsapp.net",
                "RecipientAlt": "", "IsFromMe": false, "ID": "A"
            }, "Message": { "conversation": "oi" } }
        });
        let t = translate_go_payload(&chegando);
        assert_eq!(
            t["data"]["key"]["remoteJidAlt"],
            "558899990000@s.whatsapp.net"
        );

        let enviada = json!({
            "event": "Message",
            "data": { "Info": {
                "Chat": "82506422431828@lid", "Sender": "11111@lid",
                "SenderAlt": "558800000000@s.whatsapp.net",
                "RecipientAlt": "558899990000@s.whatsapp.net",
                "IsFromMe": true, "ID": "B"
            }, "Message": { "conversation": "resposta" } }
        });
        let t = translate_go_payload(&enviada);
        // Nunca o nosso próprio número (SenderAlt) como o contato da conversa.
        assert_eq!(
            t["data"]["key"]["remoteJidAlt"],
            "558899990000@s.whatsapp.net"
        );
    }

    async fn fake_bus(porta: u16) -> redis::aio::ConnectionManager {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", porta))
            .await
            .unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = socket.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        let req = String::from_utf8_lossy(&buf[..n]);
                        for parte in req.split('*') {
                            if parte.is_empty() {
                                continue;
                            }
                            if parte.to_uppercase().contains("PING") {
                                let _ = socket.write_all(b"+PONG\r\n").await;
                            } else {
                                let _ = socket.write_all(b"+OK\r\n").await;
                            }
                        }
                    }
                });
            }
        });
        let client = redis::Client::open(format!("redis://127.0.0.1:{porta}")).unwrap();
        redis::aio::ConnectionManager::new(client).await.unwrap()
    }

    async fn setup_test_app() -> Router {
        // Inicializa o gRPC mock local do data_postgres
        let pg_addr = "tcp://127.0.0.1:29259";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let pg_endpoint = transport::runtime::Endpoint::parse(pg_addr).unwrap();
        let pg_server = transport::runtime::Server::new(pg_endpoint, "flatbuffers")
            .route("VerifyWhatsappInstanceToken", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "valid": true,
                        "phone_number": "5511999998888",
                    });
                    contracts::Envelope {
                        kind: contracts::MessageKind::Reply as i32,
                        method: "VerifyWhatsappInstanceTokenReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("IsPhoneWhitelisted", |env| {
                Box::pin(async move {
                    // Caso normal: cliente comum NÃO está na lista de ignorados —
                    // é o que faz os testes abaixo exercitarem a ingestão de fato.
                    let reply = serde_json::json!({
                        "whitelisted": false,
                    });
                    contracts::Envelope {
                        kind: contracts::MessageKind::Reply as i32,
                        method: "IsPhoneWhitelistedReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });

        // Roda o servidor em background
        tokio::spawn(async move {
            let _ = pg_server.run().await;
        });

        // N7.3: mock do data_redis para o rate-limit unificado (RegisterRateLimitAttempt).
        let redis_rpc_addr = "tcp://127.0.0.1:29261";
        std::env::set_var("SMARTCORE_DATA_REDIS_ENDPOINT", redis_rpc_addr);
        let redis_rpc_endpoint = transport::runtime::Endpoint::parse(redis_rpc_addr).unwrap();
        let redis_rpc_server = transport::runtime::Server::new(redis_rpc_endpoint, "flatbuffers")
            .route("RegisterRateLimitAttempt", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "attempts": 1 });
                    contracts::Envelope {
                        kind: contracts::MessageKind::Reply as i32,
                        method: "RegisterRateLimitAttemptReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });
        tokio::spawn(async move {
            let _ = redis_rpc_server.run().await;
        });

        // Espera um pouco para o servidor iniciar
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let redis_client = Arc::new(transport::conectar_cliente("data_redis").await.unwrap());

        let redis = fake_bus(29257).await;
        let mut normalizers: HashMap<&'static str, Arc<dyn WebhookNormalizer>> = HashMap::new();
        let evo_norm = Arc::new(EvolutionNormalizer);
        normalizers.insert(evo_norm.provider_name(), evo_norm);
        let meta_norm = Arc::new(meta::MetaNormalizer);
        normalizers.insert(meta_norm.provider_name(), meta_norm);

        let audit_logger = observability::AuditLogger::new_dummy("webhook_ingress");
        let state = AppState {
            redis,
            normalizers,
            audit_logger,
            pg_client,
            redis_client,
        };

        Router::new()
            .route(ROTA_WEBHOOK, post(handle_webhook))
            .route(
                "/webhook/meta/{app}",
                axum::routing::get(meta::handle_verificacao).post(meta::handle_webhook),
            )
            .with_state(state)
    }

    // ------------------------------------------------- roteamento por provedor

    #[test]
    fn provedor_do_caminho_tem_de_ser_o_da_conexao() {
        assert!(provedor_da_conexao_confere(Some("evolution"), "evolution"));
        assert!(!provedor_da_conexao_confere(
            Some("meta_cloud"),
            "evolution"
        ));
        // data_postgres antigo (sem o campo) não bloqueia durante o deploy.
        assert!(provedor_da_conexao_confere(None, "evolution"));
        assert!(provedor_da_conexao_confere(Some(""), "evolution"));
    }

    /// A Cloud API não entra pela rota de token: lá não há assinatura do app.
    #[tokio::test]
    async fn rota_por_token_recusa_provedor_que_assina() {
        let app = setup_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/meta_cloud/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .header("apikey", "token-123")
                    .body(Body::from(
                        json!({ "event": "messages.upsert" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    /// Sem o segredo do app a rota da Meta recusa (503) em vez de aceitar sem
    /// conferir; com o segredo, assinatura errada é 401.
    #[tokio::test]
    async fn rota_da_meta_exige_segredo_e_assinatura() {
        std::env::remove_var("META_APP_SECRET");
        std::env::remove_var("META_APP_ID");
        let corpo = json!({ "object": "whatsapp_business_account", "entry": [] }).to_string();
        let pedido = |assinatura: &str| {
            Request::builder()
                .method("POST")
                .uri("/webhook/meta/dev")
                .header("content-type", "application/json")
                .header("x-hub-signature-256", assinatura)
                .body(Body::from(corpo.clone()))
                .unwrap()
        };

        // Um app só: o `setup_test_app` prende portas fixas. As variáveis são
        // lidas a cada requisição, então trocá-las entre chamadas basta.
        let app = setup_test_app().await;
        let r = app.clone().oneshot(pedido("sha256=00")).await.unwrap();
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);

        std::env::set_var("META_APP_SECRET", "segredo-de-teste");
        let r = app.clone().oneshot(pedido("sha256=00")).await.unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

        // Assinatura certa e nenhum evento: 200, nada publicado.
        use hmac::Mac;
        let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(b"segredo-de-teste").unwrap();
        mac.update(corpo.as_bytes());
        let certa = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        let r = app.oneshot(pedido(&certa)).await.unwrap();
        std::env::remove_var("META_APP_SECRET");
        assert_eq!(r.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn aperto_de_mao_da_meta_sem_token_configurado_e_503() {
        std::env::remove_var("META_WEBHOOK_VERIFY_TOKEN");
        std::env::remove_var("META_APP_ID");
        let app = setup_test_app().await;
        let r = app
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/webhook/meta/dev?hub.mode=subscribe&hub.verify_token=x&hub.challenge=1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    /// Subscriber mínimo que guarda o nível de cada evento emitido.
    struct Niveis(Arc<std::sync::Mutex<Vec<tracing::Level>>>);

    impl tracing::Subscriber for Niveis {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, evento: &tracing::Event<'_>) {
            self.0.lock().unwrap().push(*evento.metadata().level());
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// Corpo que não é JSON (o do gate de cutover do deploy, por exemplo) é 400
    /// e vai para o log em WARN, nunca em ERROR: é erro de quem enviou.
    #[test]
    fn corpo_que_nao_e_json_e_400_em_warn() {
        let niveis = Arc::new(std::sync::Mutex::new(Vec::new()));
        let erro = serde_json::from_slice::<serde_json::Value>(b"gate-de-cutover").unwrap_err();
        let status = tracing::subscriber::with_default(Niveis(niveis.clone()), || {
            registrar_corpo_invalido(15, &erro)
        });
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(*niveis.lock().unwrap(), vec![tracing::Level::WARN]);
    }

    /// O pedido de bloqueio só é reconhecido (para o aviso do boot) com `"true"`;
    /// em nenhum caso a ingestão recusa com 429.
    #[test]
    fn pedido_de_enforce_so_e_reconhecido_com_true() {
        assert!(!enforce_rate_limit_pedido(None));
        assert!(!enforce_rate_limit_pedido(Some("")));
        assert!(!enforce_rate_limit_pedido(Some("qualquer-coisa")));
        assert!(!enforce_rate_limit_pedido(Some("false")));
        assert!(enforce_rate_limit_pedido(Some("true")));
        assert!(enforce_rate_limit_pedido(Some("TRUE")));
    }

    /// Regressão: recibo, presença e conexão não podem consumir a cota da instância
    /// (causa: em dev, 540 recibos contra 473 mensagens em 24h). Mensagens, nos dois
    /// formatos de evento (Go e traduzido), continuam contando.
    #[test]
    fn so_mensagem_consome_a_cota_do_rate_limit() {
        assert!(conta_no_rate_limit("Message"));
        assert!(conta_no_rate_limit("messages.upsert"));
        assert!(conta_no_rate_limit("MESSAGE"));
        assert!(!conta_no_rate_limit("Receipt"));
        assert!(!conta_no_rate_limit("READ_RECEIPT"));
        assert!(!conta_no_rate_limit("Presence"));
        assert!(!conta_no_rate_limit("Connected"));
        assert!(!conta_no_rate_limit("QRCode"));
        assert!(!conta_no_rate_limit(""));
    }

    /// A whitelist cadastra números a IGNORAR (diretoria/supervisão/testes), e não
    /// uma lista de permissão. A inversão desta direção derruba a ingestão de todos
    /// os clientes reais de uma vez — por isso o sentido fica fixado em teste.
    #[test]
    fn whitelist_lista_numeros_a_ignorar_e_nao_a_permitir() {
        // Está na lista → ignorar o evento.
        assert!(remetente_deve_ser_ignorado(Some(true)));
        // Não está na lista → é cliente comum, ingerir normalmente.
        assert!(!remetente_deve_ser_ignorado(Some(false)));
        // Resposta sem a flag → não pode calar a ingestão.
        assert!(!remetente_deve_ser_ignorado(None));
    }

    /// N8.5/E1 — o campo `isGroup` não é garantido em toda versão do Evolution Go,
    /// então o filtro precisa acertar pelos dois caminhos, nos dois formatos de
    /// payload (traduzido e cru), sem nunca comer mensagem individual.
    #[test]
    fn evento_de_grupo_detecta_pelos_dois_caminhos_e_poupa_mensagem_individual() {
        // Formato traduzido, flag explícita.
        assert!(evento_de_grupo(&json!({
            "data": { "isGroup": true, "key": { "remoteJid": "12036300@g.us" } }
        })));
        // Formato traduzido, SEM a flag — só o sufixo do JID denuncia o grupo.
        assert!(evento_de_grupo(&json!({
            "data": { "key": { "remoteJid": "12036300@g.us" } }
        })));
        // Formato cru do Go, flag explícita.
        assert!(evento_de_grupo(&json!({
            "data": { "Info": { "IsGroup": true, "Chat": "12036300@g.us" } }
        })));
        // Formato cru do Go, SEM a flag.
        assert!(evento_de_grupo(&json!({
            "data": { "Info": { "Chat": "12036300@g.us" } }
        })));
        // Flag explicitamente falsa e JID individual → mensagem boa, não descartar.
        assert!(!evento_de_grupo(&json!({
            "data": { "isGroup": false, "key": { "remoteJid": "5511999998888@s.whatsapp.net" } }
        })));
        assert!(!evento_de_grupo(&json!({
            "data": { "Info": { "IsGroup": false, "Chat": "5511999998888@s.whatsapp.net" } }
        })));
        // Payload sem `data` (evento de conexão, por exemplo) → não é grupo.
        assert!(!evento_de_grupo(&json!({ "event": "connection.update" })));
    }

    /// Regressão do defeito: a mensagem de grupo tem de morrer na ingestão, com 202
    /// (nunca erro, que faria a Evolution reentregar em loop).
    #[tokio::test]
    async fn webhook_descarta_mensagem_de_grupo() {
        let app = setup_test_app().await;

        let payload = json!({
            "event": "messages.upsert",
            "data": {
                "isGroup": true,
                "participant": "5511999998888@s.whatsapp.net",
                "key": { "id": "MSG-GRUPO-1", "remoteJid": "12036300@g.us" },
                "pushName": "Fulano do Grupo",
                "message": { "conversation": "Olá pessoal" }
            }
        });

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/evolution/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .header("apikey", "token-123")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }

    /// E1 (01/12) — corpo acima do teto continua 413 (a Evolution precisa ver a
    /// recusa), agora passando pelo handler, que registra a perda no log.
    #[tokio::test]
    async fn webhook_acima_do_teto_continua_413() {
        let app = setup_test_app().await.layer(DefaultBodyLimit::max(64));
        let corpo = json!({ "event": "Message", "data": { "x": "a".repeat(200) } }).to_string();
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/evolution/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .header("content-length", corpo.len())
                    .header("apikey", "token-123")
                    .body(Body::from(corpo))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn corpo_grande_so_a_partir_da_metade_do_teto() {
        assert!(!avisar_corpo_grande(0));
        assert!(!avisar_corpo_grande(CORPO_GRANDE - 1));
        assert!(avisar_corpo_grande(CORPO_GRANDE));
        assert!(avisar_corpo_grande(LIMITE_DO_WEBHOOK));
    }

    #[test]
    fn tamanho_declarado_le_o_content_length() {
        let mut h = axum::http::HeaderMap::new();
        assert_eq!(tamanho_declarado(&h), None);
        h.insert(
            axum::http::header::CONTENT_LENGTH,
            "49283072".parse().unwrap(),
        );
        assert_eq!(tamanho_declarado(&h), Some(49_283_072));
    }

    #[tokio::test]
    async fn test_webhook_invalid_json() {
        let app = setup_test_app().await;

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/evolution/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .body(Body::from("{invalid json"))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_webhook_unknown_provider() {
        let app = setup_test_app().await;

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/unknown_prov/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .header("apikey", "token-123")
                    .body(Body::from(
                        json!({ "event": "messages.upsert" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn test_webhook_evolution_message_received() {
        let app = setup_test_app().await;

        let payload = json!({
            "event": "messages.upsert",
            "data": {
                "message": {
                    "conversation": "Olá mundo"
                }
            }
        });

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/evolution/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .header("apikey", "token-123")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn test_webhook_evolution_go_message_received() {
        let app = setup_test_app().await;

        let payload = json!({
            "event": "Message",
            "instanceName": "atendimento",
            "instanceToken": "token-123",
            "instanceId": "00000000-0000-0000-0000-000000000001",
            "data": {
                "Info": {
                    "Chat": "5511999998888@s.whatsapp.net",
                    "Sender": "5511999998888@s.whatsapp.net",
                    "ID": "3EB0123456789",
                    "IsFromMe": false,
                    "IsGroup": false,
                    "PushName": "João",
                    "Timestamp": "2026-06-25T19:13:57-03:00",
                    "Type": "text",
                    "MediaType": ""
                },
                "Message": {
                    "conversation": "Olá de volta"
                }
            }
        });

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/evolution/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn test_webhook_evolution_connection_updated() {
        let app = setup_test_app().await;

        let payload = json!({
            "event": "connection.update",
            "data": {
                "state": "open"
            }
        });

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/evolution/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .header("apikey", "token-123")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn test_webhook_evolution_ignored_event() {
        let app = setup_test_app().await;

        let payload = json!({
            "event": "ignored.event",
            "data": {}
        });

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/webhook/evolution/00000000-0000-0000-0000-000000000001/42")
                    .header("content-type", "application/json")
                    .header("apikey", "token-123")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }

    #[test]
    fn auditoria_de_rate_limit_so_na_travessia_do_teto() {
        // Abaixo e no teto: nem barra, nem audita.
        assert!(!auditar_rate_limit(119, 120));
        assert!(!auditar_rate_limit(120, 120));
        // A primeira que passou: esta é a linha que o dono da conta precisa ver.
        assert!(auditar_rate_limit(121, 120));
        // As 500 seguintes da mesma janela vão só para o log. Era isso que
        // enchia 185 mil linhas por dia.
        assert!(!auditar_rate_limit(122, 120));
        assert!(!auditar_rate_limit(506, 120));
    }
}
