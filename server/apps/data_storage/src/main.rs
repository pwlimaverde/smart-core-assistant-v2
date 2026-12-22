//! Serviço data_storage: provê RPC síncrono para upload, download e assinatura de URLs de mídia.
//! Também consome eventos de purga assíncrona de arquivos do barramento.

use contracts::{Envelope, MessageKind};
use infrastructure_storage::StorageClient;
use std::time::Duration;
use transport::Server;
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    client: StorageClient,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 1. Inicializa observabilidade
    observability::init_telemetry("data_storage", "production")
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    // Panic em task de background mata so a task: o processo segue vivo e a
    // funcionalidade some sem deixar rastro. O hook garante o registro estruturado.
    observability::instalar_hook_de_panic("data_storage");
    tracing::info!("Iniciando serviço data_storage...");

    // 2. Conecta ao Redis para o barramento de purga
    let redis_url =
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string());
    // Só o `Client` é necessário: o consumidor de purga abre a própria conexão
    // dedicada (o `Consumer` recebe o Client). Antes abria-se também um
    // `ConnectionManager` que ninguém usava, mantendo uma conexão ociosa por réplica.
    let redis_client = redis::Client::open(redis_url)?;
    tracing::info!("Cliente Redis do barramento pronto.");

    // 3. Inicializa o cliente de storage S3-compatible (MinIO em dev / R2 em prod)
    //    a partir das variáveis S3_* e garante a existência do bucket.
    let client = StorageClient::from_env()?;
    client.garantir_bucket().await?;
    tracing::info!(bucket = %client.bucket(), "cliente de storage S3 pronto.");

    // N4.3: lifecycle do bucket como defesa em profundidade (best-effort — não
    // impede o boot). Margem conservadora sobre a retenção por plano (default 30d
    // da purga aplicativa): default 90d aqui, configurável por ambiente.
    let lifecycle_days: i32 = std::env::var("S3_LIFECYCLE_EXPIRATION_DAYS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(90);
    client.garantir_lifecycle(lifecycle_days).await;

    // N5.3: CORS do bucket para paridade Web. A mídia é entregue ao Flutter Web por
    // presign (origem cross-site), e o browser aplica CORS mesmo com URL assinada.
    // Origens permitidas vêm de S3_CORS_ALLOWED_ORIGINS (comma-separated); a origem
    // da verdade versionada é infra/r2-cors.json. Best-effort — não trava o boot.
    let cors_origins: Vec<String> = std::env::var("S3_CORS_ALLOWED_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    client.garantir_cors(&cors_origins).await;

    let state = AppState { client };

    // 4. Inicia o Consumidor de Purga de Mídia em background
    let state_clone = state.clone();
    let consumidor_purga = transport::bus::nome_consumidor("data_storage_purge_consumer");
    let purge_consumer = transport::bus::Consumer::new(
        transport::bus::STREAM_EVENTOS,
        "data_storage_purge_group",
        consumidor_purga.clone(),
        redis_client.clone(),
    );
    let purge_handle = tokio::spawn(async move {
        if let Err(e) = purge_consumer
            .run(move |evt| {
                let state = state_clone.clone();
                async move {
                    if evt.event_type == "media.purge" {
                        processar_purga_midia(state, evt).await?;
                    }
                    Ok(())
                }
            })
            .await
        {
            tracing::error!("Consumidor de purga parou com erro crítico: {:?}", e);
        }
    });

    // 4b. Reprocessamento periódico da PEL + varredura de DLQ do grupo de purga.
    //
    // `Consumer::run` relê a PEL só no boot. Uma deleção que falhe (R2 fora do ar,
    // credencial expirada) ficava pendente para sempre: o scheduler já marcou
    // `midia_purgada_em` e não republica, então o objeto permaneceria no bucket até
    // o lifecycle de 90 dias — dado do cliente retido além da política de retenção.
    //
    // Só toca em eventos parados há mais de `MIN_IDLE_REPROCESSAMENTO_MS`: o tick
    // roda em paralelo ao loop de consumo, e sem esse piso reprocessaria a purga que
    // o loop está executando neste instante (deleção duplicada no bucket).
    {
        let state_retry = state.clone();
        let bus_client_retry = redis_client.clone();
        let consumidor_retry = consumidor_purga.clone();
        let intervalo = std::env::var("SMARTCORE_PURGE_PEL_RETRY_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(300u64);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(intervalo));
            loop {
                tick.tick().await;
                let state_tick = state_retry.clone();
                let handler = move |evt: transport::bus::EventoBruto| {
                    let state = state_tick.clone();
                    async move {
                        if evt.event_type == "media.purge" {
                            processar_purga_midia(state, evt).await?;
                        }
                        Ok(())
                    }
                };
                if let Err(e) = transport::bus::reprocessar_pendentes_uma_vez(
                    &bus_client_retry,
                    transport::bus::STREAM_EVENTOS,
                    "data_storage_purge_group",
                    &consumidor_retry,
                    transport::bus::MIN_IDLE_REPROCESSAMENTO_MS,
                    handler,
                )
                .await
                {
                    tracing::warn!(
                        "Falha no reprocessamento periódico da PEL de purga: {:?}",
                        e
                    );
                }
            }
        });
    }

    // 5. Inicia o Servidor RPC síncrono nos 3 protocolos
    let state_clone2 = state.clone();
    let state_for_put = state_clone2.clone();
    let state_for_get = state_clone2.clone();
    let state_for_presign = state_clone2.clone();
    let state_for_presign_files = state_clone2.clone();
    let state_for_presign_upload = state_clone2.clone();
    let state_for_inspecionar = state_clone2.clone();
    let state_for_copiar = state_clone2;

    let server = Server::from_env("DATA_STORAGE")
        .route("PutFile", move |env| {
            let state = state_for_put.clone();
            Box::pin(async move { handler_put_file(state.client, env).await })
        })
        .route("GetFile", move |env| {
            let state = state_for_get.clone();
            Box::pin(async move { handler_get_file(state.client, env).await })
        })
        .route("PresignFile", move |env| {
            let state = state_for_presign.clone();
            Box::pin(async move { handler_presign_file(state.client, env).await })
        })
        // P2a: assinatura de leitura em lote (uma chamada por página da thread
        // ou da galeria). Rota interna; não é exposta por gRPC-Web.
        .route("PresignFiles", move |env| {
            let state = state_for_presign_files.clone();
            Box::pin(async move { handler_presign_files(state.client, env).await })
        })
        // N9/E1: assinatura de PUT (upload do cliente direto ao R2). Separada da
        // de GET porque o método HTTP faz parte da assinatura.
        .route("PresignUpload", move |env| {
            let state = state_for_presign_upload.clone();
            Box::pin(async move { handler_presign_upload(state.client, env).await })
        })
        // N9/E1: confere o conteúdo real do que subiu, antes de virar mensagem.
        .route("InspecionarMidia", move |env| {
            let state = state_for_inspecionar.clone();
            Box::pin(async move { handler_inspecionar_midia(state.client, env).await })
        })
        // Encaminhamento de mídia: cópia no próprio bucket, sem baixar o arquivo.
        // Rota interna; não é exposta por gRPC-Web.
        .route("CopiarObjeto", move |env| {
            let state = state_for_copiar.clone();
            Box::pin(async move { handler_copiar_objeto(state.client, env).await })
        });

    tracing::info!("Servidor RPC do data_storage configurado e pronto.");

    tokio::select! {
        res = server.run() => {
            if let Err(e) = res {
                tracing::error!("Servidor RPC parou com erro crítico: {:?}", e);
            }
        }
        _ = purge_handle => {}
        // Ver a nota em `data_redis`: sem tratar SIGTERM, o deploy mata o
        // processo no braço e perde o que estava em voo.
        _ = observability::aguardar_sinal_de_parada() => {}
    }

    observability::shutdown_telemetry();
    Ok(())
}

async fn processar_purga_midia(
    state: AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let envelope = evt.desserializar::<serde_json::Value>()?;
    let file_name = envelope
        .payload
        .get("file_name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let tenant_id = envelope.tenant_id;

    if !file_name.is_empty() {
        tracing::info!(
            file_name = %file_name,
            tenant_id = %tenant_id,
            "Purga assíncrona: iniciando deleção física do arquivo de mídia."
        );

        // Tamanho ANTES de deletar: `tenants_storage_usage.total_bytes` é um
        // medidor de uso corrente, não um acumulado — a retenção precisa devolver
        // o espaço ao tenant, senão o enforce de quota (N8.3) bloquearia uploads
        // legítimos de um bucket já esvaziado. Best-effort: falha no HEAD só
        // significa "não soube quanto devolver", nunca aborta a purga.
        let bytes_liberados = state
            .client
            .tamanho(tenant_id, file_name)
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(erro = %e, "falha ao consultar tamanho do objeto a purgar; uso de storage não será ajustado");
                None
            })
            .unwrap_or(0);

        state.client.delete(tenant_id, file_name).await?;

        if bytes_liberados > 0 {
            let env_ajuste = Envelope {
                tenant_id: tenant_id.to_string(),
                traceparent: envelope.traceparent.clone(),
                ..Default::default()
            };
            registrar_uso_storage(&env_ajuste, -bytes_liberados).await;
        }
    }

    Ok(())
}

/// Extrai e valida o `file_name` do payload JSON da requisição.
/// Devolve `None` quando ausente/vazio — o caller responde erro de validação.
fn extrair_file_name(payload_json: &serde_json::Value) -> Option<String> {
    payload_json
        .get("file_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// P2a — teto de itens por chamada de `PresignFiles`. Uma página da thread tem
/// 50 mensagens e a galeria até 200 com paginação; 100 cobre a página sem deixar
/// uma única chamada virar trabalho ilimitado.
const TETO_PRESIGN_LOTE: usize = 100;

/// P2a — TTL padrão (s) da URL de leitura assinada em lote: 15 minutos, o tempo
/// de a pessoa ver a conversa. O cliente recarrega quando a URL vence.
const TTL_PADRAO_PRESIGN_LOTE: u64 = 900;

/// P2a — TTL máximo (s) aceito em `PresignFiles`: a URL é credencial de leitura,
/// não deve sobreviver ao expediente.
const TTL_MAXIMO_PRESIGN_LOTE: u64 = 3600;

/// P2a — a chave pode virar caminho no bucket: recusa o que escaparia do prefixo
/// do tenant (`..`, barra inicial, contrabarra) ou carregaria caracteres de
/// controle. O tamanho segue o limite de chave do S3 (1024 bytes).
fn file_name_valido(file_name: &str) -> bool {
    !file_name.is_empty()
        && file_name.len() <= 1024
        && !file_name.starts_with('/')
        && !file_name.contains('\\')
        && !file_name.split('/').any(|seg| seg == "..")
        && !file_name.chars().any(char::is_control)
}

/// P2a — `content_type` opcional do payload. Valor fora do formato `tipo/subtipo`
/// (ou com caractere que quebraria o cabeçalho) é ignorado, não recusado: sem
/// ele o objeto só perde o `Content-Type`, o que não justifica falhar o upload.
fn content_type_do(valor: Option<&serde_json::Value>) -> Option<String> {
    let ct = valor?.as_str()?.trim();
    let valido = !ct.is_empty()
        && ct.len() <= 255
        && ct.contains('/')
        && ct
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$&^_.+-/;= ".contains(c));
    valido.then(|| ct.to_string())
}

/// P2a — um item de `PresignFiles` já validado.
#[derive(Debug, Clone, PartialEq)]
struct ItemPresign {
    file_name: String,
    content_type: Option<String>,
}

/// P2a — valida o payload de `PresignFiles` inteiro antes de assinar qualquer
/// URL. Erro = `AppError::Validation` com o índice do item, **nunca** o nome
/// (a chave pode carregar PII em rotas que não são de mídia).
fn validar_lote_presign(
    payload_json: &serde_json::Value,
) -> Result<(Vec<ItemPresign>, u64), error_core::AppError> {
    let itens = payload_json
        .get("itens")
        .and_then(|v| v.as_array())
        .ok_or_else(|| error_core::AppError::Validation("itens obrigatório no payload".into()))?;
    if itens.len() > TETO_PRESIGN_LOTE {
        return Err(error_core::AppError::Validation(format!(
            "no máximo {TETO_PRESIGN_LOTE} itens por chamada (recebidos {})",
            itens.len()
        )));
    }
    let mut validados = Vec::with_capacity(itens.len());
    for (i, item) in itens.iter().enumerate() {
        let file_name = item
            .get("file_name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or_default();
        if !file_name_valido(file_name) {
            return Err(error_core::AppError::Validation(format!(
                "file_name inválido no item {i}"
            )));
        }
        validados.push(ItemPresign {
            file_name: file_name.to_string(),
            content_type: content_type_do(item.get("content_type")),
        });
    }
    let ttl = payload_json
        .get("expires_in")
        .and_then(|v| v.as_u64())
        .unwrap_or(TTL_PADRAO_PRESIGN_LOTE)
        .clamp(60, TTL_MAXIMO_PRESIGN_LOTE);
    Ok((validados, ttl))
}

async fn chamar_data_postgres(
    method: &str,
    tenant_id: &str,
    payload: serde_json::Value,
    env: &Envelope,
) -> Result<serde_json::Value, error_core::AppError> {
    let pg_client = transport::conectar_cliente("data_postgres")
        .await
        .map_err(|e| {
            error_core::AppError::Internal(format!("Falha ao conectar no data_postgres: {e}"))
        })?;

    let req = Envelope {
        kind: MessageKind::Request as i32,
        method: method.to_string(),
        tenant_id: tenant_id.to_string(),
        payload: serde_json::to_vec(&payload).unwrap_or_default(),
        traceparent: env.traceparent.clone(),
        auth_user_id: env.auth_user_id,
        auth_scopes: env.auth_scopes.clone(),
        ..Default::default()
    };

    let resp = pg_client
        .call(req, Duration::from_secs(5))
        .await
        .map_err(|e| {
            error_core::AppError::Internal(format!("Falha ao chamar RPC {method}: {e}"))
        })?;

    if resp.kind == MessageKind::Error as i32 {
        let msg = resp
            .error
            .map(|err| err.message)
            .unwrap_or_else(|| "Erro desconhecido".to_string());
        return Err(error_core::AppError::Database(msg));
    }

    let val: serde_json::Value = serde_json::from_slice(&resp.payload).map_err(|e| {
        error_core::AppError::Validation(format!(
            "Falha ao parsear payload de resposta da RPC {method}: {e}"
        ))
    })?;

    Ok(val)
}

/// N7.1 — QuotaGuard do recurso `"storage"` (mesmo padrão N4.2 do `data_whatsapp`):
/// consulta `CheckQuota` no data_postgres ANTES do upload ao R2. Modo log-only por
/// padrão (`SMARTCORE_QUOTA_ENFORCE=false`) — só loga e segue; vira bloqueio real
/// quando a flag é `true`. Falha na própria checagem é fail-open: não derruba o
/// upload por causa do guard.
///
/// `delta_bytes` é o quanto ESTE upload vai somar ao uso (já descontado o que a
/// chave ocupava, ver `handler_put_file`). O guard barra tanto quem já estourou o
/// limite quanto quem estouraria com este arquivo — sem isso, um único upload
/// grande passa livre porque a checagem olhava apenas o uso já acumulado.
async fn aplicar_quota_guard_storage(
    env: &Envelope,
    delta_bytes: i64,
) -> Result<(), error_core::AppError> {
    // Auditoria só no ponto de enforce real (invariante N4/N7): em log-only puro
    // (enforce=false) a quota excedida é apenas medição, não deve gerar evento de
    // auditoria. Por isso `auditar` acompanha a flag — o CheckQuota só publica
    // `quota.excedida` quando o guard de fato vai bloquear o upload.
    let enforce = std::env::var("SMARTCORE_QUOTA_ENFORCE")
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let status = match chamar_data_postgres(
        "CheckQuota",
        &env.tenant_id,
        serde_json::json!({ "recurso": "storage", "auditar": enforce, "delta": delta_bytes }),
        env,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(erro = %e, "falha ao verificar quota de storage; prosseguindo (fail-open)");
            return Ok(());
        }
    };

    // `excedido` já cobre os dois casos (uso acumulado e projeção com `delta`);
    // `excedido_projetado` só distingue qual deles disparou, para o log.
    let excedido = status
        .get("excedido")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !excedido {
        return Ok(());
    }

    if !enforce {
        tracing::warn!(
            projetado = status
                .get("excedido_projetado")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            "quota de storage excedida (log-only; SMARTCORE_QUOTA_ENFORCE=false)"
        );
        return Ok(());
    }

    Err(error_core::AppError::RateLimit(
        "quota de armazenamento excedida".to_string(),
    ))
}

/// N7.1 — ajusta o uso de armazenamento do tenant. Best-effort (nunca falha a
/// operação já concluída por causa disso): erro só gera WARN. `delta_bytes`
/// negativo devolve espaço (purga de mídia).
async fn registrar_uso_storage(env: &Envelope, delta_bytes: i64) {
    if delta_bytes == 0 {
        return;
    }
    if let Err(e) = chamar_data_postgres(
        "RegisterStorageUsage",
        &env.tenant_id,
        serde_json::json!({ "delta_bytes": delta_bytes }),
        env,
    )
    .await
    {
        tracing::warn!(erro = %e, "falha ao registrar uso de storage (best-effort)");
    }
}

/// Resposta de erro padronizada dos handlers de storage.
fn responder_erro(app_err: error_core::AppError, env: Envelope, method: &str) -> Envelope {
    let err_env = app_err.to_error_envelope(&env.traceparent, "data_storage");
    Envelope {
        kind: MessageKind::Error as i32,
        method: method.to_string(),
        error: Some(err_env),
        ..env
    }
}

type ChaveDoObjeto = (Uuid, String);
type MapaDeTravas = std::sync::Mutex<
    std::collections::HashMap<ChaveDoObjeto, std::sync::Arc<tokio::sync::Mutex<()>>>,
>;

/// Travas do `PutFile` em uso, uma por chave exata (tenant + nome).
fn mapa_de_travas() -> &'static MapaDeTravas {
    static MAPA: std::sync::OnceLock<MapaDeTravas> = std::sync::OnceLock::new();
    MAPA.get_or_init(Default::default)
}

/// Trava do `PutFile` de uma chave, solta no `Drop`.
///
/// Dois `PutFile` da MESMA chave em paralelo (o worker repete após prazo
/// expirado enquanto a primeira chamada ainda sobe ao R2) liam ambos "objeto
/// inexistente" no HEAD e contabilizavam o tamanho inteiro duas vezes em
/// `tenants_storage_usage`. Em fila, o segundo vê o objeto já gravado e o delta
/// fica zero.
///
/// A trava é da chave exata, não de uma faixa de hash: com faixas, uma foto de
/// contato que caísse na faixa de um vídeo grande esperava o upload inteiro dele
/// e expirava no worker. A entrada sai do mapa quando ninguém mais a usa.
struct TravaDaChave {
    chave: ChaveDoObjeto,
    guarda: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl TravaDaChave {
    async fn travar(tenant_id: Uuid, file_name: &str) -> Self {
        let chave = (tenant_id, file_name.to_string());
        let trava = {
            let mut mapa = mapa_de_travas().lock().unwrap_or_else(|e| e.into_inner());
            // Varre entradas órfãs: se quem esperava na fila foi cancelado (prazo,
            // abort) depois que o dono soltou a trava, ninguém mais passa pelo
            // `Drop` daquela chave e a entrada ficaria no mapa para sempre. O mapa
            // só tem as chaves em uso, então a varredura é curta.
            mapa.retain(|_, t| std::sync::Arc::strong_count(t) > 1);
            mapa.entry(chave.clone()).or_default().clone()
        };
        let guarda = trava.lock_owned().await;
        Self {
            chave,
            guarda: Some(guarda),
        }
    }
}

impl Drop for TravaDaChave {
    fn drop(&mut self) {
        // Solta a trava antes de contar: a guarda segura uma referência.
        self.guarda.take();
        let mut mapa = mapa_de_travas().lock().unwrap_or_else(|e| e.into_inner());
        // Só o mapa referencia a trava: ninguém na fila, pode sair. Com alguém
        // esperando, quem pegar a trava depois remove a entrada ao terminar.
        if mapa
            .get(&self.chave)
            .is_some_and(|t| std::sync::Arc::strong_count(t) == 1)
        {
            mapa.remove(&self.chave);
        }
    }
}

/// A mídia do worker (`media/...`) tem a chave pelo hash do conteúdo: objeto
/// existente com o mesmo tamanho é o mesmo arquivo, e a repetição após prazo
/// expirado não precisa subir tudo de novo ao R2.
fn upload_dispensavel(file_name: &str, bytes_anteriores: Option<i64>, tamanho: usize) -> bool {
    file_name.starts_with("media/") && bytes_anteriores == Some(tamanho as i64) && tamanho > 0
}

async fn handler_put_file(client: StorageClient, mut env: Envelope) -> Envelope {
    let tenant_id = Uuid::parse_str(&env.tenant_id).unwrap_or_else(|_| Uuid::nil());

    // O payload carrega o nome e o conteúdo (base64), já que o `method` do Envelope
    // é o nome da rota RPC e não pode transportar o nome do arquivo. Os bytes
    // crus saem do envelope logo após o parse: uma repetição na fila da trava
    // guarda só o JSON, não as duas cópias (dezenas de MB por vídeo). As
    // respostas montam o próprio `payload`.
    let payload_json: serde_json::Value = serde_json::from_slice(&std::mem::take(&mut env.payload))
        .unwrap_or_else(|_| serde_json::json!({}));
    let Some(file_name) = extrair_file_name(&payload_json) else {
        return responder_erro(
            error_core::AppError::Validation("file_name obrigatório no payload".to_string()),
            env,
            "PutFileReply",
        );
    };
    if !payload_json
        .get("content_base64")
        .is_some_and(serde_json::Value::is_string)
    {
        return responder_erro(
            error_core::AppError::Validation("content_base64 obrigatório no payload".to_string()),
            env,
            "PutFileReply",
        );
    }

    // A trava vai do HEAD até o registro do uso (fim do handler): um PutFile
    // repetido da mesma chave espera o anterior e vê o objeto já gravado. O
    // base64 só é decodificado depois dela: repetições na fila não guardam
    // cada uma a sua cópia decodificada (dezenas de MB por vídeo).
    let _trava = TravaDaChave::travar(tenant_id, &file_name).await;

    let conteudo = match payload_json
        .get("content_base64")
        .and_then(|v| v.as_str())
        .map(|s| base64::Engine::decode(&base64::engine::general_purpose::STANDARD, s))
    {
        Some(Ok(bytes)) => bytes,
        Some(Err(e)) => {
            return responder_erro(
                error_core::AppError::Validation(format!("content_base64 inválido: {e}")),
                env,
                "PutFileReply",
            );
        }
        None => {
            return responder_erro(
                error_core::AppError::Validation(
                    "content_base64 obrigatório no payload".to_string(),
                ),
                env,
                "PutFileReply",
            );
        }
    };

    // Tamanho já ocupado por esta chave (a mídia é content-addressable: o mesmo
    // áudio reenviado sobrescreve a MESMA chave e não consome espaço novo).
    // Só a diferença entra na contabilidade de quota — sem isto, cada reenvio
    // inflaria `tenants_storage_usage` sem ocupar um byte a mais no R2. Vem ANTES
    // do guard porque é a diferença (não o tamanho bruto) que o guard projeta.
    // Fail-open: se o HEAD falhar, assume chave nova (contabiliza tudo).
    let bytes_anteriores = client
        .tamanho(tenant_id, &file_name)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(erro = %e, "falha ao consultar tamanho anterior do objeto; contabilizando como chave nova");
            None
        });

    // Repetição de mídia já gravada (a primeira chamada expirou no worker mas
    // terminou aqui): devolve a URI sem subir de novo nem contar uso.
    if upload_dispensavel(&file_name, bytes_anteriores, conteudo.len()) {
        tracing::info!(
            bytes = conteudo.len(),
            "mídia já gravada com o mesmo tamanho; upload repetido dispensado"
        );
        let res = serde_json::json!({ "uri": client.uri(tenant_id, &file_name) });
        return Envelope {
            kind: MessageKind::Reply as i32,
            method: "PutFileReply".to_string(),
            payload: serde_json::to_vec(&res).unwrap_or_default(),
            error: None,
            ..env
        };
    }
    let delta_bytes = conteudo.len() as i64 - bytes_anteriores.unwrap_or(0);

    // N7.1: guard de quota de storage ANTES do upload (log-only por padrão),
    // já considerando o custo deste arquivo.
    if let Err(e) = aplicar_quota_guard_storage(&env, delta_bytes).await {
        return responder_erro(e, env, "PutFileReply");
    }

    // P2a: `content_type` opcional vira metadado do objeto (ver `StorageClient::put`).
    let content_type = content_type_do(payload_json.get("content_type"));

    match client
        .put(tenant_id, &file_name, &conteudo, content_type.as_deref())
        .await
    {
        Ok(uri) => {
            // N4.2: contador agregado de arquivos (sem PII/nome de arquivo).
            observability::usage_metrics::registrar_midia_armazenada(&env.tenant_id);
            // N7.1: uso em bytes persistido no data_postgres, para a próxima checagem
            // de quota de storage (best-effort — não falha o upload já concluído).
            registrar_uso_storage(&env, delta_bytes).await;
            let res = serde_json::json!({ "uri": uri });
            Envelope {
                kind: MessageKind::Reply as i32,
                method: "PutFileReply".to_string(),
                payload: serde_json::to_vec(&res).unwrap_or_default(),
                error: None,
                ..env
            }
        }
        Err(e) => responder_erro(
            error_core::AppError::Storage(e.to_string()),
            env,
            "PutFileReply",
        ),
    }
}

async fn handler_get_file(client: StorageClient, env: Envelope) -> Envelope {
    let tenant_id = Uuid::parse_str(&env.tenant_id).unwrap_or_else(|_| Uuid::nil());

    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let Some(file_name) = extrair_file_name(&payload_json) else {
        return responder_erro(
            error_core::AppError::Validation("file_name obrigatório no payload".to_string()),
            env,
            "GetFileReply",
        );
    };

    match client.get(tenant_id, &file_name).await {
        Ok(data) => Envelope {
            kind: MessageKind::Reply as i32,
            method: "GetFileReply".to_string(),
            payload: data,
            error: None,
            ..env
        },
        Err(e) => responder_erro(
            error_core::AppError::Storage(e.to_string()),
            env,
            "GetFileReply",
        ),
    }
}

async fn handler_presign_file(client: StorageClient, env: Envelope) -> Envelope {
    let tenant_id = Uuid::parse_str(&env.tenant_id).unwrap_or_else(|_| Uuid::nil());

    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let Some(file_name) = extrair_file_name(&payload_json) else {
        return responder_erro(
            error_core::AppError::Validation("file_name obrigatório no payload".to_string()),
            env,
            "PresignFileReply",
        );
    };
    // Janela de validade da URL pré-assinada (segundos); default 1 hora.
    let expires_in = payload_json
        .get("expires_in")
        .and_then(|v| v.as_u64())
        .unwrap_or(3600);
    // P2a: `content_type` opcional vira `response-content-type` assinado.
    let content_type = content_type_do(payload_json.get("content_type"));

    match client
        .presign(tenant_id, &file_name, expires_in, content_type.as_deref())
        .await
    {
        Ok(url) => {
            let res = serde_json::json!({ "url": url });
            Envelope {
                kind: MessageKind::Reply as i32,
                method: "PresignFileReply".to_string(),
                payload: serde_json::to_vec(&res).unwrap_or_default(),
                error: None,
                ..env
            }
        }
        Err(e) => responder_erro(
            error_core::AppError::Storage(e.to_string()),
            env,
            "PresignFileReply",
        ),
    }
}

/// P2a — assina em lote as URLs de **leitura** de uma página de mídias.
///
/// Existe para o `runtime_api` montar a thread e a galeria com uma chamada por
/// página, e não uma por mensagem. Rota interna de envelope: não vai para o
/// `AdminService`/gRPC-Web.
///
/// Payload: `{ itens: [{ file_name, content_type? }], expires_in? }`.
/// Resposta: `{ urls: [{ file_name, url }] }`, na ordem dos itens.
///
/// O lote é validado inteiro antes de assinar (teto e `file_name`); a assinatura
/// é local (SigV4), não faz I/O com o R2, então um item não falha sozinho.
/// **Nenhuma URL nem `file_name` vai para span ou log** — só a quantidade e o TTL.
#[tracing::instrument(
    skip_all,
    name = "storage.presign_lote",
    fields(
        tenant_id = %env.tenant_id,
        qtd = tracing::field::Empty,
        ttl = tracing::field::Empty,
        error_code = tracing::field::Empty,
    )
)]
async fn handler_presign_files(client: StorageClient, env: Envelope) -> Envelope {
    let span = tracing::Span::current();
    let tenant_id = Uuid::parse_str(&env.tenant_id).unwrap_or_else(|_| Uuid::nil());

    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let (itens, ttl) = match validar_lote_presign(&payload_json) {
        Ok(v) => v,
        Err(e) => {
            span.record("error_code", "validacao");
            return responder_erro(e, env, "PresignFilesReply");
        }
    };
    span.record("qtd", itens.len());
    span.record("ttl", ttl);

    let mut urls = Vec::with_capacity(itens.len());
    for item in &itens {
        match client
            .presign(
                tenant_id,
                &item.file_name,
                ttl,
                item.content_type.as_deref(),
            )
            .await
        {
            Ok(url) => urls.push(serde_json::json!({ "file_name": item.file_name, "url": url })),
            Err(e) => {
                span.record("error_code", "presign_falhou");
                return responder_erro(
                    error_core::AppError::Storage(e.to_string()),
                    env,
                    "PresignFilesReply",
                );
            }
        }
    }

    Envelope {
        kind: MessageKind::Reply as i32,
        method: "PresignFilesReply".to_string(),
        payload: serde_json::to_vec(&serde_json::json!({ "urls": urls })).unwrap_or_default(),
        error: None,
        ..env
    }
}

/// N9/E1 — URL pré-assinada de **PUT** para o cliente subir mídia direto ao R2.
///
/// O binário não trafega pelo gRPC-Web: o navegador faz o PUT no bucket e depois
/// avisa o servidor com a chave. Isso tira o payload grande do caminho do
/// envelope, que é dimensionado para mensagem, não para arquivo.
///
/// **Nunca logar a URL devolvida** — ela é credencial de escrita no bucket até o
/// TTL expirar.
async fn handler_presign_upload(client: StorageClient, env: Envelope) -> Envelope {
    let tenant_id = Uuid::parse_str(&env.tenant_id).unwrap_or_else(|_| Uuid::nil());

    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let Some(file_name) = extrair_file_name(&payload_json) else {
        return responder_erro(
            error_core::AppError::Validation("file_name obrigatório no payload".to_string()),
            env,
            "PresignUploadReply",
        );
    };
    // O `content_type` entra na assinatura: sem ele, o R2 recusaria o PUT que
    // mandasse o header, e aceitá-lo vazio faria o objeto virar
    // `application/octet-stream` (o browser baixaria a imagem em vez de exibir).
    let Some(content_type) = payload_json
        .get("content_type")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    else {
        return responder_erro(
            error_core::AppError::Validation("content_type obrigatório no payload".to_string()),
            env,
            "PresignUploadReply",
        );
    };
    // Janela curta: é tempo de subir um arquivo, não de guardar a credencial.
    let expires_in = payload_json
        .get("expires_in")
        .and_then(|v| v.as_u64())
        .unwrap_or(900)
        .min(3600);

    match client
        .presign_put(tenant_id, &file_name, content_type, expires_in)
        .await
    {
        Ok(url) => {
            let res = serde_json::json!({
                "url": url,
                "content_type": content_type,
                "expires_in": expires_in,
            });
            Envelope {
                kind: MessageKind::Reply as i32,
                method: "PresignUploadReply".to_string(),
                payload: serde_json::to_vec(&res).unwrap_or_default(),
                error: None,
                ..env
            }
        }
        // A mensagem do erro do S3 pode conter a chave do objeto, mas não a URL
        // assinada (que só existe no caminho de sucesso).
        Err(e) => responder_erro(
            error_core::AppError::Storage(e.to_string()),
            env,
            "PresignUploadReply",
        ),
    }
}

/// N9/E1 — passo 2 e meio: o objeto subiu, ele é mesmo o que disseram que era?
///
/// Esta é a validação **que vale**. A do passo 1 age sobre o que o cliente
/// declara; esta lê o conteúdo real no bucket. Fica aqui, e não no
/// `data_postgres`, porque é o `data_storage` que conhece o bucket — dar um
/// cliente de S3 ao dono do banco misturaria dois domínios.
///
/// Devolve o veredito, nunca o conteúdo: só categoria, tamanho e o motivo da
/// recusa em texto pronto para o operador ler.
async fn handler_inspecionar_midia(client: StorageClient, env: Envelope) -> Envelope {
    let tenant_id = Uuid::parse_str(&env.tenant_id).unwrap_or_else(|_| Uuid::nil());

    let payload_json: serde_json::Value =
        serde_json::from_slice(&env.payload).unwrap_or_else(|_| serde_json::json!({}));
    let Some(file_name) = extrair_file_name(&payload_json) else {
        return responder_erro(
            error_core::AppError::Validation("file_name obrigatório no payload".to_string()),
            env,
            "InspecionarMidiaReply",
        );
    };
    let mimetype = payload_json
        .get("mimetype")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    // Tamanho pelo HEAD (não baixa corpo) — é a fonte da verdade do que subiu,
    // não o que o cliente prometeu no passo 1.
    let bytes = match client.tamanho(tenant_id, &file_name).await {
        Ok(Some(b)) => b,
        Ok(None) => {
            return responder_erro(
                error_core::AppError::Validation(
                    "arquivo não encontrado no storage (upload não concluído)".to_string(),
                ),
                env,
                "InspecionarMidiaReply",
            )
        }
        Err(e) => {
            return responder_erro(
                error_core::AppError::Storage(e.to_string()),
                env,
                "InspecionarMidiaReply",
            )
        }
    };

    // 32 bytes cobrem a assinatura de todos os formatos aceitos.
    let cabecalho = match client.primeiros_bytes(tenant_id, &file_name, 32).await {
        Ok(b) => b,
        Err(e) => {
            return responder_erro(
                error_core::AppError::Storage(e.to_string()),
                env,
                "InspecionarMidiaReply",
            )
        }
    };

    match infrastructure_storage::midia::validar(&mimetype, bytes, &cabecalho) {
        Ok(categoria) => {
            tracing::info!(
                categoria = categoria.as_str(),
                bytes,
                "mídia conferida e aprovada"
            );
            Envelope {
                kind: MessageKind::Reply as i32,
                method: "InspecionarMidiaReply".to_string(),
                payload: serde_json::to_vec(&serde_json::json!({
                    "ok": true,
                    "categoria": categoria.as_str(),
                    "bytes": bytes,
                }))
                .unwrap_or_default(),
                error: None,
                ..env
            }
        }
        Err(recusa) => {
            // WARN, não ERROR: arquivo recusado é o sistema funcionando. Vira
            // alerta só se o volume disparar (tentativa de abuso).
            tracing::warn!(motivo = %recusa, bytes, "mídia recusada na conferência");
            Envelope {
                kind: MessageKind::Reply as i32,
                method: "InspecionarMidiaReply".to_string(),
                payload: serde_json::to_vec(&serde_json::json!({
                    "ok": false,
                    "motivo": recusa.to_string(),
                    "bytes": bytes,
                }))
                .unwrap_or_default(),
                error: None,
                ..env
            }
        }
    }
}

/// Chaves de `CopiarObjeto`: a origem só pode ser mídia da conversa e o destino
/// só pode ser anexo de saída. O nome recusado não vai na mensagem de erro.
fn validar_copia(payload: &serde_json::Value) -> Result<(String, String), error_core::AppError> {
    let campo = |nome: &str| {
        payload
            .get(nome)
            .and_then(|v| v.as_str())
            .filter(|c| file_name_valido(c))
            .map(String::from)
    };
    let origem = campo("origem")
        .filter(|c| c.starts_with("media/") || c.starts_with("outbound/"))
        .ok_or_else(|| error_core::AppError::Validation("origem da cópia inválida".into()))?;
    let destino = campo("destino")
        .filter(|c| c.starts_with("outbound/"))
        .ok_or_else(|| error_core::AppError::Validation("destino da cópia inválido".into()))?;
    Ok((origem, destino))
}

/// Encaminhamento de mídia — copia um objeto do tenant para um anexo de saída.
///
/// O uso de armazenamento **não** é contado aqui: quem conta é a gravação da
/// mensagem, na mesma transação. Contar nos dois lugares cobraria em dobro.
#[tracing::instrument(skip_all, fields(tenant_id = %env.tenant_id, bytes = tracing::field::Empty))]
async fn handler_copiar_objeto(client: StorageClient, env: Envelope) -> Envelope {
    const METODO: &str = "CopiarObjetoReply";
    // Sem tenant válido não há prefixo: copiar no "tenant zero" misturaria dados.
    let Ok(tenant_id) = Uuid::parse_str(&env.tenant_id) else {
        return responder_erro(
            error_core::AppError::Validation("tenant inválido".into()),
            env,
            METODO,
        );
    };
    let payload: serde_json::Value = serde_json::from_slice(&env.payload).unwrap_or_default();
    let (origem, destino) = match validar_copia(&payload) {
        Ok(chaves) => chaves,
        Err(e) => return responder_erro(e, env, METODO),
    };
    if let Some(bytes) = payload.get("bytes").and_then(|v| v.as_i64()) {
        tracing::Span::current().record("bytes", bytes);
    }

    match client.copiar(tenant_id, &origem, &destino).await {
        Ok(()) => Envelope {
            kind: MessageKind::Reply as i32,
            method: METODO.to_string(),
            payload: serde_json::to_vec(&serde_json::json!({ "ok": true })).unwrap_or_default(),
            error: None,
            ..env
        },
        // `From` preserva o código: origem ausente chega à borda como
        // `StorageNotFound`, distinta de uma falha do bucket.
        Err(e) => responder_erro(e.into(), env, METODO),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::{Envelope, MessageKind};

    fn chave_no_mapa(tenant: Uuid, chave: &str) -> bool {
        mapa_de_travas()
            .lock()
            .unwrap()
            .contains_key(&(tenant, chave.to_string()))
    }

    /// E2 (02/12) — a repetição do PutFile da mesma chave espera a anterior: o
    /// HEAD dela já vê o objeto e o uso não conta dobrado. Chave diferente não
    /// espera (antes, por faixa de hash, podia esperar um vídeo inteiro).
    #[tokio::test]
    async fn put_file_da_mesma_chave_fica_em_fila_e_outra_chave_nao_espera() {
        let tenant = Uuid::new_v4();
        let chave = "media/t/1/video/abc";
        let primeira = TravaDaChave::travar(tenant, chave).await;

        let segunda = tokio::time::timeout(
            Duration::from_millis(50),
            TravaDaChave::travar(tenant, chave),
        )
        .await;
        assert!(
            segunda.is_err(),
            "a segunda chamada da mesma chave tem de esperar"
        );

        let outra = tokio::time::timeout(
            Duration::from_millis(50),
            TravaDaChave::travar(tenant, "media/t/1/image/def"),
        )
        .await;
        assert!(outra.is_ok(), "chave diferente não espera");
        drop(outra);

        drop(primeira);
        let terceira = tokio::time::timeout(
            Duration::from_millis(50),
            TravaDaChave::travar(tenant, chave),
        )
        .await;
        assert!(terceira.is_ok(), "solta a trava, a próxima entra");
        drop(terceira);
        assert!(
            !chave_no_mapa(tenant, chave),
            "sem uso, a entrada sai do mapa"
        );
        assert!(!chave_no_mapa(tenant, "media/t/1/image/def"));
    }

    #[test]
    fn upload_dispensavel_so_para_midia_com_mesmo_tamanho() {
        assert!(upload_dispensavel("media/t/1/video/abc", Some(10), 10));
        assert!(
            !upload_dispensavel("media/t/1/video/abc", Some(9), 10),
            "tamanho diferente"
        );
        assert!(
            !upload_dispensavel("media/t/1/video/abc", None, 10),
            "objeto novo"
        );
        assert!(
            !upload_dispensavel("fotos/contato.jpg", Some(10), 10),
            "chave fora do hash"
        );
        assert!(
            !upload_dispensavel("media/t/1/video/abc", Some(0), 0),
            "vazio"
        );
    }

    #[test]
    fn test_extrair_file_name_ausente() {
        assert!(extrair_file_name(&serde_json::json!({})).is_none());
    }

    #[test]
    fn test_extrair_file_name_vazio() {
        assert!(extrair_file_name(&serde_json::json!({ "file_name": "" })).is_none());
    }

    #[test]
    fn test_extrair_file_name_apenas_espacos() {
        assert!(extrair_file_name(&serde_json::json!({ "file_name": "   " })).is_none());
    }

    #[test]
    fn test_extrair_file_name_presente_sem_espacos() {
        assert_eq!(
            extrair_file_name(&serde_json::json!({ "file_name": "documento.pdf" })),
            Some("documento.pdf".to_string())
        );
    }

    #[test]
    fn test_extrair_file_name_trim_de_espacos() {
        assert_eq!(
            extrair_file_name(&serde_json::json!({ "file_name": "  foto.jpg  " })),
            Some("foto.jpg".to_string())
        );
    }

    #[test]
    fn test_responder_erro_preenche_kind_e_method() {
        let env = Envelope {
            tenant_id: "550e8400-e29b-41d4-a716-446655440000".to_string(),
            traceparent: "00-trace123-span456-01".to_string(),
            message_id: "abc".to_string(),
            ..Default::default()
        };
        let app_err = error_core::AppError::Validation("campo obrigatório".to_string());
        let resp = responder_erro(app_err, env.clone(), "PutFileReply");

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "PutFileReply");
        assert!(resp.error.is_some());
        assert_eq!(resp.tenant_id, env.tenant_id);
        assert_eq!(resp.traceparent, env.traceparent);
    }

    #[test]
    fn test_responder_erro_storage_preserva_contexto() {
        let env = Envelope {
            tenant_id: "550e8400-e29b-41d4-a716-446655440000".to_string(),
            traceparent: "00-trace999-span999-01".to_string(),
            ..Default::default()
        };
        let resp = responder_erro(
            error_core::AppError::Storage("S3 off".to_string()),
            env,
            "GetFileReply",
        );

        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "GetFileReply");
        assert!(resp.error.is_some());
    }

    #[test]
    fn test_responder_erro_method_presign() {
        let env = Envelope::default();
        let resp = responder_erro(
            error_core::AppError::Validation("file_name obrigatório".to_string()),
            env,
            "PresignFileReply",
        );
        assert_eq!(resp.method, "PresignFileReply");
        assert_eq!(resp.kind, MessageKind::Error as i32);
    }

    // ------------------------------------------------------------------
    // Ramos de validação dos handlers RPC. Todos retornam ANTES de tocar o
    // R2 (rede), então exercitam a lógica de validação sem I/O externo. O
    // `StorageClient` é montado por `from_env` (só constrói o cliente S3; não
    // conecta) com credenciais fictícias — o caminho de sucesso (put/get/presign
    // reais) é integração opt-in, fora do escopo unitário.
    // ------------------------------------------------------------------

    /// Monta um `StorageClient` fictício sem conectar (from_env só constrói).
    fn dummy_storage_client() -> StorageClient {
        std::env::set_var("S3_ENDPOINT", "http://127.0.0.1:9000");
        std::env::set_var("S3_ACCESS_KEY_ID", "test-key");
        std::env::set_var("S3_SECRET_ACCESS_KEY", "test-secret");
        std::env::set_var("S3_BUCKET", "test-bucket");
        StorageClient::from_env().expect("from_env deveria montar o cliente sem conectar")
    }

    /// Monta um Envelope de requisição com payload JSON serializado.
    fn env_com_payload(payload: serde_json::Value) -> Envelope {
        Envelope {
            tenant_id: "550e8400-e29b-41d4-a716-446655440000".to_string(),
            traceparent: "00-trace-span-01".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn handler_put_file_sem_file_name_responde_validation() {
        let client = dummy_storage_client();
        let env = env_com_payload(serde_json::json!({ "content_base64": "AAAA" }));
        let resp = handler_put_file(client, env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "PutFileReply");
        assert!(resp.error.is_some());
    }

    #[tokio::test]
    async fn handler_put_file_sem_content_base64_responde_validation() {
        let client = dummy_storage_client();
        let env = env_com_payload(serde_json::json!({ "file_name": "a.pdf" }));
        let resp = handler_put_file(client, env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "PutFileReply");
    }

    #[tokio::test]
    async fn handler_put_file_content_base64_invalido_responde_validation() {
        let client = dummy_storage_client();
        let env = env_com_payload(serde_json::json!({
            "file_name": "a.pdf",
            "content_base64": "!!! não é base64 !!!"
        }));
        let resp = handler_put_file(client, env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "PutFileReply");
    }

    #[tokio::test]
    async fn handler_get_file_sem_file_name_responde_validation() {
        let client = dummy_storage_client();
        let env = env_com_payload(serde_json::json!({}));
        let resp = handler_get_file(client, env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "GetFileReply");
    }

    #[tokio::test]
    async fn handler_presign_file_sem_file_name_responde_validation() {
        let client = dummy_storage_client();
        let env = env_com_payload(serde_json::json!({ "expires_in": 120 }));
        let resp = handler_presign_file(client, env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "PresignFileReply");
    }

    // ------------------------------------------------------------------
    // P2a — PresignFiles (assinatura de leitura em lote).
    // ------------------------------------------------------------------

    #[test]
    fn file_name_valido_recusa_fuga_do_prefixo_e_controle() {
        assert!(file_name_valido("media/t/1/image/abc123"));
        assert!(!file_name_valido(""));
        assert!(!file_name_valido("/media/x"));
        assert!(!file_name_valido("media/../outro-tenant/x"));
        assert!(!file_name_valido(".."));
        assert!(!file_name_valido("media\\x"));
        assert!(!file_name_valido("media/x\ny"));
        assert!(!file_name_valido(&"a".repeat(1025)));
    }

    #[test]
    fn content_type_do_ignora_valor_fora_do_formato() {
        let v = |s: &str| serde_json::json!(s);
        assert_eq!(
            content_type_do(Some(&v("audio/ogg; codecs=opus"))),
            Some("audio/ogg; codecs=opus".to_string())
        );
        assert_eq!(content_type_do(Some(&v("semBarra"))), None);
        assert_eq!(content_type_do(Some(&v("text/html\r\nX: y"))), None);
        assert_eq!(content_type_do(None), None);
    }

    #[tokio::test]
    async fn handler_presign_files_acima_do_teto_responde_validation() {
        let client = dummy_storage_client();
        let itens: Vec<serde_json::Value> = (0..=TETO_PRESIGN_LOTE)
            .map(|i| serde_json::json!({ "file_name": format!("media/t/1/image/{i}") }))
            .collect();
        let env = env_com_payload(serde_json::json!({ "itens": itens, "expires_in": 900 }));
        let resp = handler_presign_files(client, env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "PresignFilesReply");
    }

    #[tokio::test]
    async fn handler_presign_files_file_name_invalido_responde_validation() {
        let client = dummy_storage_client();
        let env = env_com_payload(serde_json::json!({
            "itens": [
                { "file_name": "media/t/1/image/ok" },
                { "file_name": "../fora" },
            ],
        }));
        let resp = handler_presign_files(client, env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "PresignFilesReply");
    }

    #[tokio::test]
    async fn handler_presign_files_sem_itens_responde_validation() {
        let client = dummy_storage_client();
        let resp = handler_presign_files(client, env_com_payload(serde_json::json!({}))).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
    }

    /// A assinatura SigV4 é local (sem I/O com o R2): o caminho feliz roda com o
    /// cliente fictício e devolve uma URL por item, na ordem pedida.
    #[tokio::test]
    async fn handler_presign_files_assina_cada_item_na_ordem() {
        let client = dummy_storage_client();
        let env = env_com_payload(serde_json::json!({
            "itens": [
                { "file_name": "media/t/1/image/a", "content_type": "image/jpeg" },
                { "file_name": "media/t/1/audio/b" },
            ],
            "expires_in": 900,
        }));
        let resp = handler_presign_files(client, env).await;
        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let corpo: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        let urls = corpo["urls"].as_array().unwrap();
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0]["file_name"], "media/t/1/image/a");
        assert_eq!(urls[1]["file_name"], "media/t/1/audio/b");
        let primeira = urls[0]["url"].as_str().unwrap();
        assert!(primeira.contains("response-content-type"));
        assert!(!urls[1]["url"]
            .as_str()
            .unwrap()
            .contains("response-content-type"));
    }

    #[test]
    fn validar_lote_presign_limita_o_ttl() {
        let (_, ttl) = validar_lote_presign(&serde_json::json!({
            "itens": [],
            "expires_in": 999_999,
        }))
        .unwrap();
        assert_eq!(ttl, TTL_MAXIMO_PRESIGN_LOTE);
        let (_, ttl) = validar_lote_presign(&serde_json::json!({ "itens": [] })).unwrap();
        assert_eq!(ttl, TTL_PADRAO_PRESIGN_LOTE);
    }

    #[tokio::test]
    async fn handler_put_file_tenant_invalido_ainda_valida_payload() {
        // tenant_id inválido cai em Uuid::nil() (não é erro); a validação de payload
        // segue normalmente — aqui falta content_base64 → Validation.
        let client = dummy_storage_client();
        let env = Envelope {
            tenant_id: "não-é-uuid".to_string(),
            payload: serde_json::to_vec(&serde_json::json!({ "file_name": "x.bin" })).unwrap(),
            ..Default::default()
        };
        let resp = handler_put_file(client, env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "PutFileReply");
    }

    #[test]
    fn validar_copia_restringe_origem_e_destino() {
        let v = |origem: &str, destino: &str| {
            validar_copia(&serde_json::json!({ "origem": origem, "destino": destino }))
        };
        assert!(v("media/t/1/image/a", "outbound/2/b").is_ok());
        assert!(v("outbound/1/a", "outbound/2/b").is_ok());
        assert!(v("treinamento/doc.pdf", "outbound/2/b").is_err());
        assert!(v("media/../segredo", "outbound/2/b").is_err());
        assert!(v("media/t/1/image/a", "media/t/1/image/b").is_err());
        assert!(v("media/t/1/image/a", "outbound/../media/b").is_err());
        assert!(v("", "outbound/2/b").is_err());
    }

    #[tokio::test]
    async fn handler_copiar_objeto_recusa_chave_indevida_sem_tocar_no_bucket() {
        let env = env_com_payload(serde_json::json!({
            "origem": "treinamento/doc.pdf",
            "destino": "outbound/2/b",
        }));
        let resp = handler_copiar_objeto(dummy_storage_client(), env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
        assert_eq!(resp.method, "CopiarObjetoReply");
    }

    #[tokio::test]
    async fn handler_copiar_objeto_sem_tenant_valido_e_recusado() {
        let mut env = env_com_payload(serde_json::json!({
            "origem": "media/t/1/image/a",
            "destino": "outbound/2/b",
        }));
        env.tenant_id = "lixo".to_string();
        let resp = handler_copiar_objeto(dummy_storage_client(), env).await;
        assert_eq!(resp.kind, MessageKind::Error as i32);
    }
}
