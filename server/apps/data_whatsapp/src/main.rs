#[allow(unused_imports)]
use async_trait::async_trait;
use contracts::{Envelope, MessageKind, TenantEnvelope};
use infrastructure_evolution::EvolutionProvider;
use infrastructure_messaging::{
    catalogo_planejado, descritor_efetivo, Capacidade, ChannelDescriptor, CredencialInformada,
    EnderecoNoProvedor,
};
#[allow(unused_imports)]
use infrastructure_messaging::{
    AdvancedSettings, ConnectionState, CreateInstanceResult, InstanceManager, MediaType,
    MessageSender, MessagingProvider, MessagingProviderError, PresenceState, ProviderRegistry,
    SendMessageResult, WebhookConfig,
};
use infrastructure_meta_cloud::MetaCloudProvider;
use secrecy::{ExposeSecret, SecretString};
use std::env;
use std::time::Duration;
use transport::Server;
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    registry: ProviderRegistry,
    redis_conn: redis::aio::ConnectionManager,
    /// P6 — cliente HTTP do download do avatar no CDN do WhatsApp, com a
    /// política de redirect anti-SSRF (ver `cliente_http_foto`).
    http_foto: reqwest::Client,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    observability::init_telemetry("data_whatsapp", "production")
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    // Panic em task de background mata so a task: o processo segue vivo e a
    // funcionalidade some sem deixar rastro. O hook garante o registro estruturado.
    observability::instalar_hook_de_panic("data_whatsapp");
    tracing::info!("Iniciando serviço data_whatsapp...");

    let api_url =
        env::var("EVOLUTION_API_URL").unwrap_or_else(|_| "http://localhost:8080".to_string());
    let api_token = env::var("EVOLUTION_GLOBAL_API_KEY")
        .or_else(|_| env::var("EVOLUTION_API_TOKEN"))
        .unwrap_or_default();

    let provider = EvolutionProvider::new(api_url, SecretString::from(api_token));
    // Todo adaptador fica registrado; quem decide se o tenant pode CONECTAR um
    // provedor é `SMARTCORE_CANAIS_HABILITADOS` (ver `provedores_habilitados`).
    // Registrar sempre é o que permite atender uma conexão já gravada mesmo que
    // o provedor seja desabilitado depois.
    let registry = ProviderRegistry::builder()
        .register(std::sync::Arc::new(provider))
        .register(std::sync::Arc::new(MetaCloudProvider::do_ambiente()))
        .build();

    let redis_url =
        env::var("REDIS_BUS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string());

    let redis_client = redis::Client::open(redis_url)?;
    let redis_conn = redis::aio::ConnectionManager::new(redis_client.clone()).await?;

    let state = AppState {
        registry,
        redis_conn,
        http_foto: cliente_http_foto()?,
    };

    let s_create = state.clone();
    let s_delete = state.clone();
    let s_reconnect = state.clone();
    let s_disconnect = state.clone();
    let s_status = state.clone();
    let s_send_text = state.clone();
    let s_send_media = state.clone();
    let s_bulk_disconnect = state.clone();
    let s_reconciliar = state.clone();

    // Novas rotas de capacidades opcionais
    let s_mark_read = state.clone();
    let s_react = state.clone();
    let s_presence = state.clone();
    let s_profile = state.clone();
    let s_agenda_listar = state.clone();
    let s_agenda_contar = state.clone();
    let s_foto = state.clone();
    let s_download = state.clone();
    let s_provedores = state.clone();
    let s_conectar = state.clone();

    // Aliases do contrato de canal (`*Channel`): mesmos handlers das RPCs
    // `*WhatsappInstance`, que seguem valendo durante a transição.
    let s_alias_create = state.clone();
    let s_alias_status = state.clone();
    let s_alias_reconnect = state.clone();
    let s_alias_disconnect = state.clone();
    let s_alias_delete = state.clone();
    let s_alias_send = state.clone();
    let s_alias_media = state;

    let server = Server::from_env("DATA_WHATSAPP")
        .route("CreateWhatsappInstance", move |env| {
            let s = s_create.clone();
            Box::pin(async move { handler_create_whatsapp_instance(s, env).await })
        })
        .route("DeleteWhatsappInstance", move |env| {
            let s = s_delete.clone();
            Box::pin(async move { handler_delete_whatsapp_instance(s, env).await })
        })
        .route("ReconnectWhatsappInstance", move |env| {
            let s = s_reconnect.clone();
            Box::pin(async move { handler_reconnect_whatsapp_instance(s, env).await })
        })
        .route("DisconnectWhatsappInstance", move |env| {
            let s = s_disconnect.clone();
            Box::pin(async move { handler_disconnect_whatsapp_instance(s, env).await })
        })
        .route("GetWhatsappInstanceStatus", move |env| {
            let s = s_status.clone();
            Box::pin(async move { handler_get_whatsapp_instance_status(s, env).await })
        })
        .route("ReconciliarConexaoInstancia", move |env| {
            let s = s_reconciliar.clone();
            Box::pin(async move { handler_reconciliar_conexao_instancia(s, env).await })
        })
        .route("SendWhatsappMessage", move |env| {
            let s = s_send_text.clone();
            Box::pin(async move { handler_send_whatsapp_message(s, env).await })
        })
        .route("SendWhatsappMedia", move |env| {
            let s = s_send_media.clone();
            Box::pin(async move { handler_send_whatsapp_media(s, env).await })
        })
        .route("AdminBulkDisconnectInstances", move |env| {
            let s = s_bulk_disconnect.clone();
            Box::pin(async move { handler_admin_bulk_disconnect(s, env).await })
        })
        .route("MarkWhatsappMessageRead", move |env| {
            let s = s_mark_read.clone();
            Box::pin(async move { handler_mark_whatsapp_message_read(s, env).await })
        })
        .route("SendWhatsappReaction", move |env| {
            let s = s_react.clone();
            Box::pin(async move { handler_send_whatsapp_reaction(s, env).await })
        })
        .route("SetWhatsappPresence", move |env| {
            let s = s_presence.clone();
            Box::pin(async move { handler_set_whatsapp_presence(s, env).await })
        })
        .route("GetWhatsappProfilePicture", move |env| {
            let s = s_profile.clone();
            Box::pin(async move { handler_get_whatsapp_profile_picture(s, env).await })
        })
        // B1 (plano 44) — a agenda que o celular sincronizou com a conexão.
        .route("ListarAgendaDaConexao", move |env| {
            let s = s_agenda_listar.clone();
            Box::pin(async move { handler_listar_agenda_da_conexao(s, env).await })
        })
        .route("ContarAgendaDaConexao", move |env| {
            let s = s_agenda_contar.clone();
            Box::pin(async move { handler_contar_agenda_da_conexao(s, env).await })
        })
        .route("BaixarFotoDoContato", move |env| {
            let s = s_foto.clone();
            Box::pin(async move { handler_baixar_foto_do_contato(s, env).await })
        })
        .route("DownloadWhatsappMedia", move |env| {
            let s = s_download.clone();
            Box::pin(async move { handler_download_whatsapp_media(s, env).await })
        })
        .route("ListChannelProviders", move |env| {
            let s = s_provedores.clone();
            Box::pin(async move { handler_list_channel_providers(s, env).await })
        })
        .route("ConnectChannel", move |env| {
            let s = s_conectar.clone();
            Box::pin(async move { handler_connect_channel(s, env).await })
        })
        .route("CreateChannel", move |env| {
            let s = s_alias_create.clone();
            Box::pin(async move { handler_create_whatsapp_instance(s, env).await })
        })
        .route("GetChannelStatus", move |env| {
            let s = s_alias_status.clone();
            Box::pin(async move { handler_get_whatsapp_instance_status(s, env).await })
        })
        .route("ReconnectChannel", move |env| {
            let s = s_alias_reconnect.clone();
            Box::pin(async move { handler_reconnect_whatsapp_instance(s, env).await })
        })
        .route("DisconnectChannel", move |env| {
            let s = s_alias_disconnect.clone();
            Box::pin(async move { handler_disconnect_whatsapp_instance(s, env).await })
        })
        .route("DeleteChannel", move |env| {
            let s = s_alias_delete.clone();
            Box::pin(async move { handler_delete_whatsapp_instance(s, env).await })
        })
        .route("SendChannelMessage", move |env| {
            let s = s_alias_send.clone();
            Box::pin(async move { handler_send_whatsapp_message(s, env).await })
        })
        .route("SendChannelMedia", move |env| {
            let s = s_alias_media.clone();
            Box::pin(async move { handler_send_whatsapp_media(s, env).await })
        });

    tracing::info!("Servidor RPC do data_whatsapp configurado e pronto.");

    // Ver a nota em `data_redis`: SIGTERM precisa ser tratado, senão todo deploy
    // mata o processo no meio do que estava em voo.
    tokio::select! {
        res = server.run() => {
            if let Err(e) = res {
                tracing::error!("Servidor RPC parou com erro crítico: {:?}", e);
            }
        }
        _ = observability::aguardar_sinal_de_parada() => {}
    }

    observability::shutdown_telemetry();
    Ok(())
}

fn erro(app_err: error_core::AppError, env: &Envelope) -> Envelope {
    let err_env = app_err.to_error_envelope(&env.traceparent, "data_whatsapp");
    Envelope {
        kind: MessageKind::Error as i32,
        error: Some(err_env),
        ..env.clone()
    }
}

fn ok_reply(env: &Envelope, method: &str, payload: serde_json::Value) -> Envelope {
    Envelope {
        kind: MessageKind::Reply as i32,
        method: method.to_string(),
        payload: serde_json::to_vec(&payload).unwrap_or_default(),
        error: None,
        ..env.clone()
    }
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

/// N4.2 — QuotaGuard (decorator): consulta `CheckQuota` no data_postgres antes de
/// operações sujeitas a limite de plano (hoje: provisionamento de instância).
/// Modo log-only por padrão (`SMARTCORE_QUOTA_ENFORCE=false`) — só loga e segue;
/// vira bloqueio real quando a flag é `true`. Falha na própria checagem (RPC fora
/// do ar) é fail-open: não derruba o caminho de negócio por causa do guard.
async fn aplicar_quota_guard(recurso: &str, env: &Envelope) -> Result<(), error_core::AppError> {
    // `auditar: true` — este é o ponto de enforcement (provisionamento), onde a
    // auditoria de `quota.excedida`/inadimplência é um evento pontual legítimo.
    let status = match chamar_data_postgres(
        "CheckQuota",
        &env.tenant_id,
        serde_json::json!({ "recurso": recurso, "auditar": true }),
        env,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(erro = %e, recurso, "falha ao verificar quota; prosseguindo (fail-open)");
            return Ok(());
        }
    };

    let excedido = status
        .get("excedido")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let inadimplente = status
        .get("inadimplente")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if !excedido && !inadimplente {
        return Ok(());
    }

    let enforce = std::env::var("SMARTCORE_QUOTA_ENFORCE")
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    if !enforce {
        tracing::warn!(
            recurso,
            excedido,
            inadimplente,
            "quota/inadimplência detectada (log-only; SMARTCORE_QUOTA_ENFORCE=false)"
        );
        return Ok(());
    }

    if inadimplente {
        return Err(error_core::AppError::RateLimit(
            "assinatura inadimplente; operação bloqueada".into(),
        ));
    }
    Err(error_core::AppError::RateLimit(format!(
        "quota de '{recurso}' excedida"
    )))
}

#[tracing::instrument(skip_all, fields(rpc = "CreateWhatsappInstance", tenant_id = %env.tenant_id))]
async fn handler_create_whatsapp_instance(mut state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    // Vazio ou só espaço é recusado: com o prefixo da dev, viraria a instância
    // literal `dev-` no gateway.
    let instance_name = match payload
        .get("instance_name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("instance_name ausente".into()),
                &env,
            )
        }
    };
    // Nome com o prefixo do ambiente: é ele que vai ao gateway, ao banco e à
    // resposta (o cliente segue pelo `id`). Ver `nome_no_gateway`.
    let nome_efetivo = nome_no_gateway(
        std::env::var("SMARTCORE_WHATSAPP_PREFIXO_INSTANCIA")
            .ok()
            .as_deref(),
        instance_name,
    );
    let instance_name = nome_efetivo.as_str();

    let provider_name = payload
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");

    // 0. QuotaGuard: quota de instâncias do plano vigente (N4.2).
    if let Err(e) = aplicar_quota_guard("instancias", &env).await {
        return erro(e, &env);
    }

    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    // 0a. Este fluxo é o do QR. Provedor que conecta por credenciais (Cloud
    // API) entra por `ConnectChannel`; deixá-lo passar aqui criaria um registro
    // sem conexão nenhuma. Provedor desabilitado no ambiente também para aqui.
    if let Err(e) = conferir_provedor_para_conectar(p.as_ref(), Capacidade::QrPairing) {
        return erro(e, &env);
    }

    // 0b. Nome único no gateway compartilhado. O Evolution é um só para dev e
    // prod: criar com um nome já existente sobrescreveria a URL de webhook e o
    // pareamento da instância que já está lá. Nome repetido é recusado com erro
    // claro. Falha na consulta também recusa (fail-closed): criar às cegas é o
    // que causa a colisão.
    match p.list_all_instances().await {
        Ok(nomes) if nomes.iter().any(|n| n == instance_name) => {
            return erro(
                error_core::AppError::Validation(
                    "nome já em uso no gateway de WhatsApp; escolha outro nome".into(),
                ),
                &env,
            );
        }
        Ok(_) => {}
        Err(e) => {
            return erro(
                error_core::AppError::Internal(format!(
                    "Falha ao verificar nomes no provedor: {e}"
                )),
                &env,
            )
        }
    }

    // 1. Cria a instância no provedor
    let result = match p.create_instance(instance_name, None).await {
        Ok(res) => res,
        Err(e) => {
            return erro(
                error_core::AppError::Internal(format!(
                    "Falha ao criar instância no provedor: {e}"
                )),
                &env,
            )
        }
    };
    let instance_token = SecretString::from(result.instance_token.clone());

    // 2. Salva o registro no banco via data_postgres
    let db_record = match chamar_data_postgres(
        "CreateWhatsappInstanceRecord",
        &env.tenant_id,
        serde_json::json!({
            "name": instance_name,
            "api_key": result.instance_token,
            "provider": provider_name,
        }),
        &env,
    )
    .await
    {
        Ok(r) => r,
        Err(e) => {
            // Rollback no provedor para não deixar sujeira
            let _ = p.delete_instance(instance_name).await;
            return erro(e, &env);
        }
    };

    let db_id = match db_record.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => {
            let _ = p.delete_instance(instance_name).await;
            return erro(
                error_core::AppError::Internal(
                    "ID de banco não retornado pelo data_postgres".into(),
                ),
                &env,
            );
        }
    };

    // 3. Conecta a instância passando webhook Url embutido e eventos de assinatura
    let webhook_conf = webhook_da_instancia(p.as_ref(), provider_name, &env.tenant_id, db_id);

    if let Err(e) = p
        .connect_instance(instance_name, &instance_token, &webhook_conf)
        .await
    {
        let _ = p.delete_instance(instance_name).await;
        let _ = chamar_data_postgres(
            "AdminDeletarInstancia",
            &env.tenant_id,
            serde_json::json!({ "id": db_id }),
            &env,
        )
        .await;
        return erro(
            error_core::AppError::Internal(format!("Falha ao conectar instância no provedor: {e}")),
            &env,
        );
    }

    // 4. Configura advanced settings (alwaysOnline: true, readMessages: false)
    if let Some(adv) = p.advanced_settings() {
        if let Err(e) = adv
            .set_advanced_settings(
                &result.provider_instance_id,
                &instance_token,
                AdvancedSettings::default(),
            )
            .await
        {
            tracing::warn!(
                "Erro ao configurar advanced settings da instância (continuando): {:?}",
                e
            );
        }
    }

    // 5. Salva o provider_instance_id e tenta obter informações adicionais
    let provider_instance_id = result.provider_instance_id;
    let _ = chamar_data_postgres(
        "AtualizarInstanciaProviderId",
        &env.tenant_id,
        serde_json::json!({
            "id": db_id,
            "instance_id": provider_instance_id,
            "phone_number": serde_json::Value::Null,
        }),
        &env,
    )
    .await;

    // 6. Publica evento de auditoria no security:stream.
    //
    // O consumidor (data_postgres::processar_eventos_auditoria_lote) desserializa
    // TODA mensagem deste stream como observability::AuditLogPayload — publicar um
    // serde_json::json!({...}) solto (formato antigo deste arquivo) falha com
    // "missing field `level`" e o evento é descartado em silêncio, nunca gravado
    // em audit_log. Confirmado ao vivo nos logs de produção.
    let tenant_uuid = Uuid::parse_str(&env.tenant_id)
        .ok()
        .filter(|id| !id.is_nil());
    let audit_payload = observability::AuditLogPayload {
        tenant_id: tenant_uuid,
        level: "INFO".to_string(),
        service: "data_whatsapp".to_string(),
        trace_id: Some(env.traceparent.clone()),
        event: "whatsapp.instance.create".to_string(),
        message: format!("Instância WhatsApp '{instance_name}' criada (provedor: {provider_name})"),
        context: serde_json::json!({ "instance_name": instance_name, "provider": provider_name }),
        user_id: (env.auth_user_id > 0).then_some(env.auth_user_id),
        ip_address: None,
        user_agent: user_agent_do_envelope(&env),
    };
    let audit_event = TenantEnvelope::novo(
        tenant_uuid.unwrap_or_else(Uuid::nil),
        "security.audit",
        audit_payload,
    )
    .com_traceparent(env.traceparent.clone());

    let _ = transport::bus::publicar_evento_seguranca(&mut state.redis_conn, &audit_event).await;

    ok_reply(
        &env,
        "CreateWhatsappInstanceReply",
        serde_json::json!({
            "status": "success",
            "id": db_id,
            "instance_name": instance_name,
            "provider": provider_name,
        }),
    )
}

/// Nome com que uma instância NOVA é criada no gateway compartilhado.
///
/// O Evolution é um só para dev e prod, e o nome da instância é a chave dele.
/// Sem separação, um teste na dev ocupa um nome que um cliente da prod poderia
/// querer (a checagem de nome único recusaria o cliente), e quem olha o gateway
/// não sabe de qual ambiente é cada instância. O prefixo vem de
/// `SMARTCORE_WHATSAPP_PREFIXO_INSTANCIA` (por ambiente, no `<env>.vars`); a dev
/// usa `dev-` e a prod fica sem prefixo, para o cliente ver o nome que digitou.
///
/// Só vale na criação: instâncias existentes mantêm o nome (é com ele que o banco
/// as encontra no gateway). Nome que já começa com o prefixo não é prefixado de
/// novo.
fn nome_no_gateway(prefixo: Option<&str>, nome: &str) -> String {
    let prefixo = prefixo.map(str::trim).unwrap_or_default();
    if prefixo.is_empty() || nome.starts_with(prefixo) {
        nome.to_string()
    } else {
        format!("{prefixo}{nome}")
    }
}

#[tracing::instrument(skip_all, fields(rpc = "DeleteWhatsappInstance", tenant_id = %env.tenant_id))]
async fn handler_delete_whatsapp_instance(mut state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    // 1. Busca os detalhes da instância
    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    // O nome da conexão (o que o tenant vê) vai para a trilha; o endereço no
    // provedor só para a chamada ao provedor.
    let name = match instance.get("name").and_then(|v| v.as_str()) {
        Some(s) if !s.is_empty() => s,
        _ => {
            return erro(
                error_core::AppError::Database(
                    "não encontrado: Instância não encontrada no banco".into(),
                ),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    // 2. Remove do provedor. Sem endereço (conexão por credenciais que não
    // chegou a gravar o id externo) não há o que remover lá — e isso não pode
    // impedir a remoção do banco, senão a linha ficaria presa contando na cota.
    match endereco_no_provedor(&state, &instance) {
        Some(endereco) => {
            if let Err(e) = p.delete_instance(endereco).await {
                tracing::warn!(
                    "Erro ao deletar instância no provedor (continuando remoção do banco): {:?}",
                    e
                );
            }
        }
        None => tracing::warn!(
            instance_id = db_id,
            "conexão sem endereço no provedor; removendo só do banco"
        ),
    }

    // 3. Remove do banco
    if let Err(e) = chamar_data_postgres(
        "AdminDeletarInstancia",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        return erro(e, &env);
    }

    // 4. Publica auditoria (ver comentário em handler_create_instance sobre o
    // formato exigido pelo consumidor — AuditLogPayload, não json!({}) solto).
    let tenant_uuid = Uuid::parse_str(&env.tenant_id)
        .ok()
        .filter(|id| !id.is_nil());
    let audit_payload = observability::AuditLogPayload {
        tenant_id: tenant_uuid,
        level: "INFO".to_string(),
        service: "data_whatsapp".to_string(),
        trace_id: Some(env.traceparent.clone()),
        event: "whatsapp.instance.delete".to_string(),
        message: format!("Instância WhatsApp '{name}' removida"),
        context: serde_json::json!({ "instance_name": name }),
        user_id: (env.auth_user_id > 0).then_some(env.auth_user_id),
        ip_address: None,
        user_agent: user_agent_do_envelope(&env),
    };
    let audit_event = TenantEnvelope::novo(
        tenant_uuid.unwrap_or_else(Uuid::nil),
        "security.audit",
        audit_payload,
    )
    .com_traceparent(env.traceparent.clone());
    let _ = transport::bus::publicar_evento_seguranca(&mut state.redis_conn, &audit_event).await;

    ok_reply(
        &env,
        "DeleteWhatsappInstanceReply",
        serde_json::json!({ "status": "success" }),
    )
}

/// Origem da ação para a trilha: o `runtime_api` copia o user-agent do cliente
/// para o envelope. É o que separa o que o dono fez no painel do que um agente
/// MCP fez em nome dele (`SmartCoreAssistant-MCP/<tool>`).
fn user_agent_do_envelope(env: &Envelope) -> Option<String> {
    (!env.user_agent.is_empty()).then(|| env.user_agent.clone())
}

/// Evento de auditoria de uma instância no `security:stream`, no formato
/// `AuditLogPayload` que o consumidor do `data_postgres` exige.
async fn auditar_instancia(
    redis: &mut redis::aio::ConnectionManager,
    env: &Envelope,
    event: &str,
    message: String,
    context: serde_json::Value,
) {
    let tenant_uuid = Uuid::parse_str(&env.tenant_id)
        .ok()
        .filter(|id| !id.is_nil());
    let audit_payload = observability::AuditLogPayload {
        tenant_id: tenant_uuid,
        level: "INFO".to_string(),
        service: "data_whatsapp".to_string(),
        trace_id: Some(env.traceparent.clone()),
        event: event.to_string(),
        message,
        context,
        user_id: (env.auth_user_id > 0).then_some(env.auth_user_id),
        ip_address: None,
        user_agent: user_agent_do_envelope(env),
    };
    let audit_event = TenantEnvelope::novo(
        tenant_uuid.unwrap_or_else(Uuid::nil),
        "security.audit",
        audit_payload,
    )
    .com_traceparent(env.traceparent.clone());
    if let Err(e) = transport::bus::publicar_evento_seguranca(redis, &audit_event).await {
        tracing::error!("Falha ao publicar auditoria de '{}': {:?}", event, e);
    }
}

#[tracing::instrument(skip_all, fields(rpc = "ReconnectWhatsappInstance", tenant_id = %env.tenant_id))]
async fn handler_reconnect_whatsapp_instance(mut state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    // Provedor sem sessão de aparelho (Cloud API) não tem o que religar: o
    // erro diz isso em vez de tentar um `connect` que ele não implementa.
    if !descritor_efetivo(p.as_ref()).suporta(Capacidade::Reconexao) {
        return erro(
            error_core::AppError::Validation(format!(
                "a conexão pelo provedor '{provider_name}' não tem sessão para religar"
            )),
            &env,
        );
    }

    // `connect`, não `reconnect` — a mesma escolha que a reconciliação faz, e
    // pela mesma razão, documentada lá: `/instance/reconnect` responde "no
    // active session found" quando o socket já caiu. Ele serve para uma sessão
    // viva; aqui a sessão está morta, que é justamente por que o usuário
    // apertou o botão. Era isso o "não foi possível conectar" que ele via: o
    // botão chamava a rota que não podia funcionar no caso em que é usada.
    let webhook_conf = webhook_da_instancia(p.as_ref(), provider_name, &env.tenant_id, db_id);

    if let Err(e) = p.connect_instance(name, &api_key_sec, &webhook_conf).await {
        gravar_estado(&env, db_id, "disconnected").await;
        return erro(
            error_core::AppError::Internal(format!(
                "Falha ao reconectar instância no provedor: {e}"
            )),
            &env,
        );
    }

    // O handshake não é instantâneo (ver a nota na reconciliação): perguntar
    // agora devolveria `Connecting` sempre, e o botão diria "pronto" para uma
    // conexão que não voltou.
    tokio::time::sleep(Duration::from_secs(5)).await;

    let estado_final = p
        .get_connection_state(name, &api_key_sec)
        .await
        .unwrap_or(ConnectionState::Unknown);

    let (texto, religada, precisa_parear) = desfecho_da_religada(estado_final);

    if texto != "unknown" {
        gravar_estado(&env, db_id, texto).await;
    }

    auditar_instancia(
        &mut state.redis_conn,
        &env,
        "whatsapp.instance.reconnect",
        format!("Reconexão da instância WhatsApp {db_id} pedida (estado: {texto})"),
        serde_json::json!({
            "instance_id": db_id,
            "state": texto,
            "precisa_parear": precisa_parear,
        }),
    )
    .await;

    // Precisar de QR **não é erro**: é o desfecho normal de uma sessão que o
    // WhatsApp desfez, e o caminho adiante existe — a tela abre a caixa de
    // pareamento no sucesso, justamente porque não dá para saber antes se a
    // reconexão bastaria.
    //
    // Chegou a virar erro aqui, para não repetir o `status: success` fixo que
    // a tela mostrava enquanto nada acontecia. Mas o defeito era o "fixo", não
    // o "success": transformar em erro tirou a tela do caminho que resolve e a
    // deixou com uma mensagem sem saída. O que o cliente precisa é do
    // desfecho, e é ele que vai no corpo.
    if precisa_parear {
        tracing::warn!(
            instance_id = db_id,
            estado = texto,
            "reconexão pedida, mas a instância exige novo pareamento (QR)"
        );
    }

    ok_reply(
        &env,
        "ReconnectWhatsappInstanceReply",
        serde_json::json!({
            "status": "success",
            "state": texto,
            "religada": religada,
            "precisa_parear": precisa_parear
        }),
    )
}

/// P7 — encerra a SESSÃO sem apagar a conexão.
///
/// Era o `logout/` da v1, e a v2 só tinha "remover": trocar de aparelho custava
/// o cadastro inteiro — nome da instância, vínculo de departamento, tudo. Aqui o
/// registro fica, o histórico fica, e o mesmo cadastro volta lendo um QR novo.
///
/// O estado é gravado como `disconnected` mesmo quando o provedor recusa: quem
/// pediu para desconectar não pode ficar com a tela dizendo "Conectada" porque a
/// evolution-go respondeu 500. O erro sobe junto, para a tela contar o que houve.
#[tracing::instrument(skip_all, fields(rpc = "DisconnectWhatsappInstance", tenant_id = %env.tenant_id))]
async fn handler_disconnect_whatsapp_instance(mut state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s.to_string(),
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s.to_string(),
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    if !descritor_efetivo(p.as_ref()).suporta(Capacidade::Desconectar) {
        return erro(
            error_core::AppError::Validation(format!(
                "a conexão pelo provedor '{provider_name}' não tem sessão para encerrar; \
                 remova a conexão para deixar de usá-la"
            )),
            &env,
        );
    }

    let api_key_sec = SecretString::from(api_key);
    let falha = p.disconnect_instance(&name, &api_key_sec).await.err();

    gravar_estado(&env, db_id, "disconnected").await;
    dar_religada_por_esgotada(&state, &name).await;

    // Encerrar a sessão obriga a parear de novo com o aparelho na mão: fica na
    // trilha quem pediu, mesmo quando o provedor recusou.
    auditar_instancia(
        &mut state.redis_conn,
        &env,
        "whatsapp.instance.disconnect",
        format!("Sessão da instância WhatsApp '{name}' encerrada"),
        serde_json::json!({
            "instance_id": db_id,
            "instance_name": name,
            "provedor_recusou": falha.is_some(),
        }),
    )
    .await;

    if let Some(e) = falha {
        tracing::warn!(
            instance_id = db_id,
            "provedor recusou o logout: {:?}. Estado gravado como desconectado assim mesmo.",
            e
        );
        return erro(
            error_core::AppError::Internal(format!("Falha ao encerrar a sessão no provedor: {e}")),
            &env,
        );
    }

    ok_reply(
        &env,
        "DisconnectWhatsappInstanceReply",
        serde_json::json!({ "status": "success", "state": "disconnected" }),
    )
}

/// Confere uma instância com o provedor e a religa se o socket caiu.
///
/// É o que mantém o WhatsApp no ar sem ninguém olhando. O socket cai por
/// motivos banais — rede, restart do container do provedor, o próprio WhatsApp
/// derrubando — e, sem alguém para religá-lo, a instância fica fora
/// indefinidamente. Passados ~14 dias offline o WhatsApp **desvincula o
/// aparelho**, e aí não há reconexão que resolva: só um QR novo, presencial.
/// Religar cedo é o que evita esse ponto sem volta.
///
/// **Nunca pede o QR** — diferente de `GetWhatsappInstanceStatus`, que o pede
/// quando não está conectado. Pedir o QR reinicia o cliente no provedor, e ao
/// quinto código a evolution-go força logout. Num laço periódico isso derrubaria
/// justamente a sessão que viemos preservar.
///
/// Religar usa `connect`, não `reconnect`: `/instance/reconnect` responde
/// "no active session found" quando o socket já caiu — ele serve para uma sessão
/// viva, não para ressuscitar uma morta.
#[tracing::instrument(skip_all, fields(rpc = "ReconciliarConexaoInstancia", tenant_id = %env.tenant_id))]
async fn handler_reconciliar_conexao_instancia(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    let estado_inicial = p
        .get_connection_state(name, &api_key_sec)
        .await
        .unwrap_or(ConnectionState::Unknown);

    // Já no ar: só carimba o estado e sai. É o caminho de todo tick normal.
    if estado_inicial == ConnectionState::Connected {
        esquecer_religada(&state, name).await;
        gravar_estado(&env, db_id, "connected").await;
        return ok_reply(
            &env,
            "ReconciliarConexaoInstanciaReply",
            serde_json::json!({ "state": "connected", "religada": false, "precisa_parear": false }),
        );
    }

    // Provedor que não religa sessão (Cloud API): carimba o estado conferido e
    // sai. Tentar um `connect` aqui só produziria erro a cada tick.
    if !descritor_efetivo(p.as_ref()).suporta(Capacidade::Reconexao) {
        let (texto, _, _) = desfecho_da_religada(estado_inicial.clone());
        if estado_inicial != ConnectionState::Unknown {
            gravar_estado(&env, db_id, texto).await;
        }
        return ok_reply(
            &env,
            "ReconciliarConexaoInstanciaReply",
            serde_json::json!({ "state": texto, "religada": false, "precisa_parear": false }),
        );
    }

    // `Unknown` é "não sei", não "está fora": o provedor pode ter engasgado.
    // Religar por não saber acabaria reiniciando um cliente saudável.
    if estado_inicial == ConnectionState::Unknown {
        tracing::warn!(
            instance_id = db_id,
            "provedor não respondeu o estado; sem ação"
        );
        return ok_reply(
            &env,
            "ReconciliarConexaoInstanciaReply",
            serde_json::json!({ "state": "unknown", "religada": false, "precisa_parear": false }),
        );
    }

    // Só religa quem estava no ar. Uma instância sem sessão (desvinculada,
    // nunca pareada, desligada de propósito) não volta com `connect` — e cada
    // `connect` nela custa caro: a evolution-go 0.7.2 entra em QR, esgota os
    // códigos, força logout e REINICIA o cliente sozinha, para sempre, abrindo
    // um pool de banco novo a cada volta. Um laço por tick. Em 24/09/2026 a
    // instância 181, nunca pareada, acumulou dezenas desses laços, ~47 mil
    // webhooks em 3h, 1040 pools vazados, e derrubou o gateway com pânico.
    let estado_gravado = instance.get("connection_state").and_then(|v| v.as_str());
    // Sessão já pareada em `Connecting` é reconexão (rede, handshake, reinício
    // do provedor), não QR abandonado. Só se consulta o provedor quando o
    // estado é `Connecting`: nos demais a resposta não muda a decisão. Sem
    // resposta (`None`) vale o lado seguro: tratar como pareada, porque apagar
    // a instância desloga o WhatsApp de quem está usando.
    let vinculado = if estado_inicial == ConnectionState::Connecting {
        p.aparelho_vinculado(name).await.unwrap_or(true)
    } else {
        false
    };
    if let Some(motivo) = impedimento_para_religar(&estado_inicial, estado_gravado, vinculado) {
        // QR no ar e ninguém na tela de conexão: o pareamento foi abandonado. A
        // evolution-go não para sozinha (ver `cancelar_pareamento`), então quem
        // encerra é a reconciliação.
        //
        // Exige `connecting` também no tick anterior: uma sessão pareada passa
        // alguns segundos em `Connecting` durante o handshake, e apagar a
        // instância nessa hora faria o provedor deslogar um WhatsApp em uso.
        // Cinco minutos no mesmo estado não é handshake. A última conferência,
        // logo antes de apagar, fecha a janela que sobra.
        //
        // Só vale para instância SEM aparelho vinculado (`aguardando_qr`): com
        // aparelho vinculado, o `Connecting` prolongado é sessão que não voltou,
        // e o DELETE a deslogaria de vez.
        if deve_cancelar_pareamento(motivo, &estado_inicial, estado_gravado)
            && !tela_de_pareamento_aberta(&state, name).await
            && p.get_connection_state(name, &api_key_sec).await.ok()
                == Some(ConnectionState::Connecting)
        {
            let texto = if cancelar_pareamento(p.as_ref(), name, &api_key_sec, &state).await {
                "disconnected"
            } else {
                "connecting"
            };
            if estado_gravado != Some(texto) {
                gravar_estado(&env, db_id, texto).await;
            }
            return ok_reply(
                &env,
                "ReconciliarConexaoInstanciaReply",
                serde_json::json!({ "state": texto, "religada": false, "precisa_parear": true }),
            );
        }

        let texto = if estado_inicial == ConnectionState::Connecting {
            "connecting"
        } else {
            estado_gravado.unwrap_or("disconnected")
        };
        // Avisa na transição, não a cada tick: repetir o mesmo alerta a cada
        // cinco minutos só enterra o que é novo.
        if estado_gravado != Some(texto) {
            gravar_estado(&env, db_id, texto).await;
            if vinculado && estado_inicial == ConnectionState::Connecting {
                tracing::error!(
                    instance_id = db_id,
                    estado = texto,
                    motivo,
                    "instância pareada fora do ar e sem nova tentativa nesta rodada; \
                     a sessão foi preservada (não apagada) e pode exigir novo QR"
                );
            } else {
                tracing::warn!(
                    instance_id = db_id,
                    estado = texto,
                    motivo,
                    "instância exige novo pareamento (QR); reconciliação não religa"
                );
            }
        } else {
            tracing::debug!(
                instance_id = db_id,
                estado = texto,
                motivo,
                "instância segue sem sessão; sem ação"
            );
        }
        return ok_reply(
            &env,
            "ReconciliarConexaoInstanciaReply",
            serde_json::json!({ "state": texto, "religada": false, "precisa_parear": true }),
        );
    }

    let webhook_conf = webhook_da_instancia(p.as_ref(), provider_name, &env.tenant_id, db_id);

    // Alerta de queda: a instância estava no ar e deixou de estar. Uma vez por
    // queda, porque nos ticks seguintes o estado gravado já não é `connected`.
    tracing::warn!(
        instance_id = db_id,
        estado = ?estado_inicial,
        aparelho_vinculado = vinculado,
        "instância pareada fora do ar; religando"
    );

    if let Err(e) = p.connect_instance(name, &api_key_sec, &webhook_conf).await {
        // O estado gravado fica como estava (`connected`) de propósito: o
        // provedor não aceitou o pedido, então nenhum cliente foi iniciado e
        // nenhum laço de QR começou. Tentar de novo no próximo tick é seguro — e
        // é o que traz a instância de volta depois de o provedor reiniciar.
        tracing::warn!(instance_id = db_id, erro = %e, "falha ao religar instância");
        return ok_reply(
            &env,
            "ReconciliarConexaoInstanciaReply",
            serde_json::json!({ "state": "disconnected", "religada": false, "precisa_parear": false }),
        );
    }

    // O handshake não é instantâneo: o socket abre e a sessão é validada logo
    // depois. Conferir no mesmo instante devolveria `Connecting` sempre.
    tokio::time::sleep(Duration::from_secs(5)).await;

    let estado_final = p
        .get_connection_state(name, &api_key_sec)
        .await
        .unwrap_or(ConnectionState::Unknown);

    let (texto, religada, precisa_parear) = desfecho_da_religada(estado_final);

    if texto != "unknown" {
        gravar_estado(&env, db_id, texto).await;
    }

    if religada {
        esquecer_religada(&state, name).await;
        tracing::info!(instance_id = db_id, "instância religada pela reconciliação");
    } else if precisa_parear {
        tracing::warn!(
            instance_id = db_id,
            estado = texto,
            "instância exige novo pareamento (QR); reconexão não resolve"
        );
    }

    ok_reply(
        &env,
        "ReconciliarConexaoInstanciaReply",
        serde_json::json!({
            "state": texto,
            "religada": religada,
            "precisa_parear": precisa_parear
        }),
    )
}

/// Por quanto tempo uma consulta da tela de conexão vale como "alguém está
/// olhando o QR".
///
/// As telas consultam o status a cada 3 s (onboarding) e 8 s (painel); três
/// minutos cobrem com folga uma aba em segundo plano, que o navegador desacelera,
/// sem deixar um QR abandonado girando por muito mais que um ciclo da
/// reconciliação.
fn pareamento_ttl_s() -> usize {
    std::env::var("SMARTCORE_WHATSAPP_PAREAMENTO_TTL_S")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(180)
        .max(60)
}

fn chave_pareamento(name: &str) -> String {
    format!("whatsapp:pareamento:{name}")
}

/// Base padrão do webhook: o nome do serviço na `evolution_net`. É o que a dev
/// usa e o que as instâncias já registradas no Evolution têm gravado.
const WEBHOOK_INGRESS_URL_PADRAO: &str = "http://webhook_ingress:9200";

/// Base da URL que o Evolution chama para entregar os eventos de uma instância.
///
/// Vem de `WEBHOOK_INGRESS_URL` (por ambiente, no `<env>.vars`). Motivo: a
/// `evolution_net` é uma rede só, compartilhada por dev e prod, e nela o nome
/// `webhook_ingress` resolve para os DOIS ambientes — em 2026-11-22 os webhooks
/// do tenant da dev caíram no ingress da prod. A prod aponta para a porta
/// própria dela na ponte do host (`http://172.17.0.1:9211`), que nenhum outro
/// container responde.
fn base_webhook() -> String {
    montar_base_webhook(std::env::var("WEBHOOK_INGRESS_URL").ok().as_deref())
}

/// Parte pura de [`base_webhook`]: vazio ou ausente cai no padrão; barra final
/// é removida para não gerar `//webhook`.
fn montar_base_webhook(valor: Option<&str>) -> String {
    match valor.map(str::trim).map(|v| v.trim_end_matches('/')) {
        Some(v) if !v.is_empty() => v.to_string(),
        _ => WEBHOOK_INGRESS_URL_PADRAO.to_string(),
    }
}

/// URL completa do webhook de uma instância — único lugar que a monta.
fn url_webhook(provider_name: &str, tenant_id: &str, db_id: i64) -> String {
    format!(
        "{}/webhook/{provider_name}/{tenant_id}/{db_id}",
        base_webhook()
    )
}

/// Webhook que o servidor grava no provedor: a URL de sempre e os eventos que
/// o PRÓPRIO adaptador declara no descritor (a lista da Evolution saiu daqui
/// para o `infrastructure_evolution`, sem mudar o conteúdo).
fn webhook_da_instancia(
    p: &dyn MessagingProvider,
    provider_name: &str,
    tenant_id: &str,
    db_id: i64,
) -> WebhookConfig {
    WebhookConfig {
        url: url_webhook(provider_name, tenant_id, db_id),
        subscribe: p.descritor().eventos_webhook,
    }
}

/// `true` se a tela de conexão consultou esta instância há pouco.
///
/// Na dúvida (Redis fora), responde que sim: cancelar o pareamento de quem está
/// com o celular na mão é pior que deixar um QR girando mais um ciclo.
async fn tela_de_pareamento_aberta(state: &AppState, name: &str) -> bool {
    let mut redis = state.redis_conn.clone();
    let existe: Result<bool, _> = redis::cmd("EXISTS")
        .arg(chave_pareamento(name))
        .query_async(&mut redis)
        .await;
    existe.unwrap_or(true)
}

/// Encerra um pareamento abandonado apagando e recriando a instância no
/// provedor, com o mesmo nome e o mesmo token.
///
/// É o único jeito que a API da evolution-go 0.7.2 oferece. Pelo código dela:
/// `logout`, `disconnect` e o esgotamento dos QR mandam o mesmo sinal ao
/// cliente, e o `StartClient` responde a esse sinal SEMPRE com "Restarting
/// client" — um QR novo, para sempre (a documentação promete o contrário; o
/// código não cumpre). Só a remoção fecha e apaga o canal desse sinal e o
/// registro da instância; sem os dois, o próximo `Disconnected` tenta
/// `ReconnectClient`, não acha a instância e o laço termina.
///
/// A recriação devolve o que a instância tinha de útil: nome e token (é com
/// eles que o banco a encontra) e as configurações avançadas. O webhook volta
/// no `connect` que a tela de conexão faz ao abrir o próximo pareamento. A
/// instância nasce parada: o provedor só inicia cliente quando alguém pede QR.
///
/// Devolve `true` se o pareamento foi encerrado.
async fn cancelar_pareamento(
    p: &dyn MessagingProvider,
    name: &str,
    token: &SecretString,
    state: &AppState,
) -> bool {
    if let Err(e) = p.delete_instance(name).await {
        tracing::warn!(instancia = name, erro = %e, "falha ao cancelar pareamento abandonado");
        return false;
    }

    let mut recriada = false;
    for tentativa in 1..=3u64 {
        match p.create_instance(name, Some(token)).await {
            Ok(_) => {
                recriada = true;
                break;
            }
            Err(e) => {
                tracing::warn!(instancia = name, tentativa, erro = %e, "falha ao recriar instância");
                tokio::time::sleep(Duration::from_secs(tentativa)).await;
            }
        }
    }
    if !recriada {
        // Sem a instância no provedor, a tela de conexão falha até alguém
        // recriá-la. Não é silencioso de propósito.
        tracing::error!(
            instancia = name,
            "pareamento cancelado, mas a instância não foi recriada no provedor"
        );
        return true;
    }

    if let Some(adv) = p.advanced_settings() {
        if let Err(e) = adv
            .set_advanced_settings(name, token, AdvancedSettings::default())
            .await
        {
            tracing::warn!(instancia = name, erro = %e, "falha ao reaplicar advanced settings");
        }
    }

    // O QR em cache pertence ao cliente que acabou de ser encerrado.
    let mut redis = state.redis_conn.clone();
    let _: Result<(), _> = redis::cmd("DEL")
        .arg(format!("whatsapp:qr:{name}"))
        .query_async(&mut redis)
        .await;

    tracing::info!(
        instancia = name,
        "pareamento abandonado encerrado no provedor; instância recriada parada"
    );
    true
}

/// Por que a reconciliação **não** deve chamar `connect`, quando não deve.
///
/// Recebe o estado lido agora no provedor (já sabido que não é `Connected` nem
/// `Unknown`) e o último estado gravado no banco.
///
/// - `Connecting` no provedor SEM aparelho vinculado é socket aberto mostrando
///   QR de um pareamento ainda não concluído. Religar só empilharia outro
///   cliente em QR.
/// - `Connecting` COM aparelho vinculado é sessão pareada que está voltando
///   (handshake, rede, reinício do provedor): não é QR. Segue a regra geral
///   abaixo — religa quando o banco a dava por `connected`; se já está
///   `connecting`, não religa de novo (um `connect` por queda) e, sobretudo,
///   nunca é apagada.
/// - Fora isso, religa apenas o que o banco dava por `connected` — a queda que
///   a reconciliação existe para desfazer. Qualquer outro estado gravado quer
///   dizer que uma tentativa anterior já concluiu "só QR resolve", que a
///   instância nunca foi pareada, ou que alguém a desligou de propósito. Em
///   todos, quem destrava é o usuário na tela de conexão, e o `connected` que
///   ela grava ao parear devolve a instância à reconciliação.
fn impedimento_para_religar(
    estado_inicial: &ConnectionState,
    estado_gravado: Option<&str>,
    aparelho_vinculado: bool,
) -> Option<&'static str> {
    if *estado_inicial == ConnectionState::Connecting && !aparelho_vinculado {
        return Some("aguardando_qr");
    }
    if estado_gravado != Some("connected") {
        return Some("sem_sessao_para_religar");
    }
    None
}

/// Só um pareamento abandonado (QR sem aparelho vinculado) pode ser cancelado
/// no provedor, e só depois de `connecting` em dois ticks seguidos. Sessão
/// pareada em reconexão nunca passa por aqui: o motivo dela não é
/// `aguardando_qr`, e o DELETE deslogaria um WhatsApp em uso.
fn deve_cancelar_pareamento(
    motivo: &str,
    estado_inicial: &ConnectionState,
    estado_gravado: Option<&str>,
) -> bool {
    motivo == "aguardando_qr"
        && *estado_inicial == ConnectionState::Connecting
        && estado_gravado == Some("connecting")
}

/// O que o estado, depois da tentativa de religar, significa para quem espera:
/// `(texto_do_banco, religada, precisa_parear)`.
///
/// A distinção que importa é entre "o servidor resolve" e "só o dono do celular
/// resolve" — é ela que decide se o cliente vê um aviso na tela ou se nem fica
/// sabendo que houve queda.
fn desfecho_da_religada(estado: ConnectionState) -> (&'static str, bool, bool) {
    match estado {
        ConnectionState::Connected => ("connected", true, false),
        // Socket aberto e sessão recusada: o aparelho foi desvinculado do lado
        // do WhatsApp. Nenhuma reconexão resolve — é QR na mão do usuário. Quem
        // avisa é a tela, por isso o sinalizador sobe até o cliente.
        ConnectionState::Connecting => ("connecting", false, true),
        ConnectionState::Disconnected => ("disconnected", false, true),
        // "Não sei" não vira alarme: o provedor pode ter engasgado, e mandar o
        // cliente parear um WhatsApp que talvez esteja no ar seria pior que
        // esperar o próximo ciclo.
        ConnectionState::Unknown => ("unknown", false, false),
    }
}

/// Carimba o estado no banco. Best-effort: a reconciliação não deve falhar
/// porque a escrita do estado falhou — o próximo tick tenta de novo.
async fn gravar_estado(env: &Envelope, db_id: i64, estado: &str) {
    let _ = chamar_data_postgres(
        "AtualizarEstadoInstancia",
        &env.tenant_id,
        serde_json::json!({
            "id": db_id,
            "connection_state": estado,
            "origem": "reconciliacao",
        }),
        env,
    )
    .await;
}

/// Fora do ar, quem traz a conexão de volta. Vai para a tela como está.
const RECUPERACAO_AUTOMATICA: &str = "automatica";
const RECUPERACAO_CELULAR: &str = "celular";

/// Quanto tempo uma sessão pareada pode ficar voltando sozinha antes de a tela
/// pedir o celular. A reconciliação roda a cada 5 min; um ciclo e uma folga.
const RELIGANDO_LIMITE_S: i64 = 360;

/// Marca da sessão encerrada de propósito (ver `passou_do_limite`).
const RELIGANDO_ENCERRADA: i64 = 0;

fn chave_religando(name: &str) -> String {
    format!("whatsapp:religando:{name}")
}

async fn esquecer_religada(state: &AppState, name: &str) {
    let mut redis = state.redis_conn.clone();
    let _: Result<(), _> = redis::cmd("DEL")
        .arg(chave_religando(name))
        .query_async(&mut redis)
        .await;
}

/// Sessão encerrada de propósito não volta sozinha: a tela pede o celular já. O
/// provedor pode manter o aparelho no registro, e sem isto pareceria uma queda.
async fn dar_religada_por_esgotada(state: &AppState, name: &str) {
    let mut redis = state.redis_conn.clone();
    let _: Result<(), _> = redis::cmd("SET")
        .arg(chave_religando(name))
        .arg(RELIGANDO_ENCERRADA)
        .arg("EX")
        .arg(86_400)
        .query_async(&mut redis)
        .await;
}

/// `true` se esta queda já dura mais do que a volta sozinha costuma levar.
///
/// Conta da primeira vez que a tela a viu. Redis fora responde `false`: esperar
/// mais um pouco é melhor que refazer o pareamento de quem está pareado.
async fn religada_esgotada(state: &AppState, name: &str) -> bool {
    let mut redis = state.redis_conn.clone();
    let chave = chave_religando(name);
    let agora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let _: Result<(), _> = redis::cmd("SET")
        .arg(&chave)
        .arg(agora)
        .arg("NX")
        .arg("EX")
        .arg(86_400)
        .query_async(&mut redis)
        .await;
    let desde: Result<Option<i64>, _> = redis::cmd("GET").arg(&chave).query_async(&mut redis).await;
    passou_do_limite(desde.ok().flatten(), agora)
}

/// Sem marca, a queda acabou de começar. A marca zero é a da sessão encerrada
/// de propósito: já nasce fora do prazo.
fn passou_do_limite(desde: Option<i64>, agora: i64) -> bool {
    desde.is_some_and(|d| agora - d > RELIGANDO_LIMITE_S)
}

/// Quem resolve a queda: o servidor (`automatica`) ou o dono do celular, lendo
/// um QR novo (`celular`). `None` quando está no ar ou não se sabe.
///
/// Segue a reconciliação: ela só religa quem o banco dá por `connected`
/// (`impedimento_para_religar`), e uma sessão pareada em `Connecting` está
/// voltando, não esperando QR.
fn quem_recupera(
    estado: &ConnectionState,
    estado_gravado: Option<&str>,
    aparelho_vinculado: Option<bool>,
    esgotou: bool,
) -> Option<&'static str> {
    if matches!(
        estado,
        ConnectionState::Connected | ConnectionState::Unknown
    ) {
        return None;
    }
    if aparelho_vinculado == Some(false) || esgotou {
        return Some(RECUPERACAO_CELULAR);
    }
    let sessao_voltando =
        *estado == ConnectionState::Connecting && aparelho_vinculado == Some(true);
    if sessao_voltando || estado_gravado == Some("connected") {
        Some(RECUPERACAO_AUTOMATICA)
    } else {
        Some(RECUPERACAO_CELULAR)
    }
}

/// Janela em que o mesmo QR é reaproveitado, em segundos.
///
/// O padrão de 20 s acompanha a rotação do próprio WhatsApp — pedir mais cedo
/// devolveria o mesmo código e gastaria uma das cinco vidas da instância.
/// Configurável porque a cadência do provedor pode mudar de versão; abaixo de
/// 5 s não faz sentido e é elevado.
fn qr_ttl_s() -> usize {
    std::env::var("SMARTCORE_WHATSAPP_QR_TTL_S")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(20)
        .max(5)
}

#[tracing::instrument(skip_all, fields(rpc = "GetWhatsappInstanceStatus", tenant_id = %env.tenant_id))]
async fn handler_get_whatsapp_instance_status(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    // 1. Obtém o estado atual no provedor (agora exige token)
    let prov_state = match p.get_connection_state(name, &api_key_sec).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("Erro ao consultar estado da instância no provedor: {:?}", e);
            ConnectionState::Unknown
        }
    };

    let state_str = match prov_state {
        ConnectionState::Connected => "connected",
        ConnectionState::Disconnected => "disconnected",
        ConnectionState::Connecting => "connecting",
        ConnectionState::Unknown => "unknown",
    };

    let recuperacao = if p.qr_pairing().is_none() {
        None
    } else if prov_state == ConnectionState::Connected {
        esquecer_religada(&state, name).await;
        None
    } else if prov_state == ConnectionState::Unknown {
        None
    } else {
        let vinculado = p.aparelho_vinculado(name).await;
        let esgotou = if vinculado == Some(false) {
            esquecer_religada(&state, name).await;
            false
        } else {
            religada_esgotada(&state, name).await
        };
        quem_recupera(
            &prov_state,
            instance.get("connection_state").and_then(|v| v.as_str()),
            vinculado,
            esgotou,
        )
    };
    let religando = recuperacao == Some(RECUPERACAO_AUTOMATICA);

    // Atualiza o estado no banco. Enquanto a sessão volta sozinha, não: a
    // reconciliação só religa quem o banco dá por `connected`, e gravar a queda
    // aqui faria abrir a tela impedir a volta. "Não sei" também não se grava,
    // pelo mesmo motivo.
    if !religando && prov_state != ConnectionState::Unknown {
        let _ = chamar_data_postgres(
            "AtualizarEstadoInstancia",
            &env.tenant_id,
            serde_json::json!({ "id": db_id, "connection_state": state_str }),
            &env,
        )
        .await;
    }

    // 2. Enquanto não estiver pareado, busca o QR.
    //
    // A condição era `Disconnected || Unknown`, o que deixava justamente
    // `Connecting` de fora — e `Connecting` é O estado da espera pelo
    // pareamento: socket de pé no provedor, sessão ainda não autenticada,
    // QR na tela aguardando leitura. A tela de conexão ficava girando sem
    // nunca receber o código.
    //
    // 🚨 **Pedir o QR reinicia o cliente no provedor** (ver o comentário em
    // `get_connection_state`, no `infrastructure_evolution`): ao quinto código
    // a Evolution registra "Maximum QR code count reached (5), forcing logout"
    // e derruba a sessão. Como a tela consulta o status em laço para saber
    // quando pareou, sem freio aqui cada consulta gastava um código: com o
    // polling de 3 s do onboarding, os cinco iam embora em 15 SEGUNDOS — menos
    // tempo do que uma pessoa leva para pegar o celular e ler o código.
    //
    // O freio mora no servidor, e não no intervalo do timer da tela, por dois
    // motivos: são duas telas com intervalos diferentes (3 s no onboarding, 8 s
    // no painel), e duas abas abertas na mesma instância dobrariam a taxa de
    // qualquer jeito. Aqui o teto vale para todo mundo.
    //
    // O QR fica em cache pelo tempo de rotação do próprio WhatsApp (~20 s):
    // devolver o mesmo código dentro dessa janela não atrasa nada — é
    // literalmente o código que está valendo — e ainda faz a imagem parar de
    // piscar na tela a cada consulta.
    let mut qr_code = None;
    // Só provedor com QR entra no ciclo de pareamento. Os demais (Cloud API)
    // conectam por credenciais: não há código a mostrar nem cliente a iniciar.
    //
    // Nem a sessão que está voltando sozinha: iniciar um pareamento apaga a
    // instância no provedor e desloga um WhatsApp que ia voltar.
    if prov_state != ConnectionState::Connected && p.qr_pairing().is_some() && !religando {
        let chave = format!("whatsapp:qr:{name}");
        let mut redis = state.redis_conn.clone();

        // Marca a tela como aberta. É o que impede a reconciliação de encerrar
        // o pareamento de quem está com o celular na mão.
        let _: Result<(), _> = redis::cmd("SET")
            .arg(chave_pareamento(name))
            .arg(1)
            .arg("EX")
            .arg(pareamento_ttl_s())
            .query_async(&mut redis)
            .await;

        let em_cache: Option<String> = redis::cmd("GET")
            .arg(&chave)
            .query_async(&mut redis)
            .await
            .unwrap_or(None);

        match em_cache {
            Some(qr) => {
                tracing::debug!("QR servido do cache; provedor nao foi consultado");
                qr_code = Some(qr);
            }
            None => {
                // Sem cliente no provedor, quem o inicia é o `connect`, que
                // grava o webhook antes (uma instância recriada por
                // `cancelar_pareamento` não tem nenhum, e pareava sem entregar
                // mensagem). Com cliente rodando, ele só atualiza a
                // configuração.
                //
                // E NÃO pede o QR na mesma volta. O `connect` inicia o cliente
                // em segundo plano; pedir o QR logo em seguida encontrava o
                // cliente ainda inexistente, e o provedor iniciava um SEGUNDO —
                // dois laços de QR em paralelo (visto em 26/09). A trava de 15 s
                // cobre as consultas da tela enquanto o cliente sobe; na
                // seguinte ele já existe, e o QR sai dele.
                if prov_state == ConnectionState::Disconnected {
                    let primeira: Result<Option<String>, _> = redis::cmd("SET")
                        .arg(format!("whatsapp:conectando:{name}"))
                        .arg(1)
                        .arg("NX")
                        .arg("EX")
                        .arg(15)
                        .query_async(&mut redis)
                        .await;
                    // Redis fora não pode travar o pareamento: segue com o
                    // `connect`, como era antes da trava.
                    if !matches!(primeira, Ok(None)) {
                        // Sessão desfeita pelo WhatsApp: o provedor tenta retomar o
                        // aparelho antigo e nunca gera QR. Recriar a instância (mesmo
                        // nome e token) abre um pareamento novo.
                        cancelar_pareamento(p.as_ref(), name, &api_key_sec, &state).await;
                        let webhook =
                            webhook_da_instancia(p.as_ref(), provider_name, &env.tenant_id, db_id);
                        if let Err(e) = p.connect_instance(name, &api_key_sec, &webhook).await {
                            tracing::warn!(instance_id = db_id, erro = %e, "falha ao preparar a instância para o QR");
                        }
                    }
                } else if let Some(q) = p.qr_pairing() {
                    if let Ok(qr) = q.get_qr_code(name, &api_key_sec).await {
                        // `EX` e nao `PX`: a granularidade de segundos basta, e o
                        // valor fica legivel no `redis-cli TTL`.
                        let _: Result<(), _> = redis::cmd("SET")
                            .arg(&chave)
                            .arg(&qr)
                            .arg("EX")
                            .arg(qr_ttl_s())
                            .query_async(&mut redis)
                            .await;
                        qr_code = Some(qr);
                    }
                }
            }
        }
    }

    ok_reply(
        &env,
        "GetWhatsappInstanceStatusReply",
        serde_json::json!({
            // Duas chaves para o mesmo valor, de propósito: o `control_plane`
            // lê `status` e a fachada gRPC-Web lê `connection_state`. Só
            // `status` existia, então a borda caía no default e o cliente
            // recebia "unknown" para sempre — a tela nunca via `connected` e
            // não avançava nem depois do pareamento.
            "status": state_str,
            "connection_state": state_str,
            "qr_code": qr_code,
            "recuperacao": recuperacao.unwrap_or_default(),
        }),
    )
}

#[tracing::instrument(skip_all, fields(rpc = "SendWhatsappMessage", tenant_id = %env.tenant_id))]
async fn handler_send_whatsapp_message(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let to_number = match payload.get("to_number").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("to_number ausente".into()),
                &env,
            )
        }
    };

    let text = match payload.get("text").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("text ausente".into()),
                &env,
            )
        }
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    let encaminhada = payload
        .get("encaminhada")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    match p
        .send_text(name, &api_key_sec, to_number, text, encaminhada)
        .await
    {
        Ok(res) => {
            observability::usage_metrics::registrar_mensagem(
                &env.tenant_id,
                observability::usage_metrics::DirecaoMensagem::Enviada,
            );
            ok_reply(
                &env,
                "SendWhatsappMessageReply",
                serde_json::json!({
                    "status": "success",
                    "message_id": res.message_id
                }),
            )
        }
        Err(e) => erro(
            error_core::AppError::Internal(format!("Falha ao enviar mensagem pelo provedor: {e}")),
            &env,
        ),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "SendWhatsappMedia", tenant_id = %env.tenant_id))]
async fn handler_send_whatsapp_media(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let to_number = match payload.get("to_number").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("to_number ausente".into()),
                &env,
            )
        }
    };

    let media_type_str = match payload.get("media_type").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("media_type ausente".into()),
                &env,
            )
        }
    };

    let media_url = match payload.get("media_url").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("media_url ausente".into()),
                &env,
            )
        }
    };

    let caption = payload.get("caption").and_then(|v| v.as_str());
    // P2b: nome do arquivo exibido ao contato (o provedor só usa em documento).
    let file_name = payload
        .get("file_name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let encaminhada = payload
        .get("encaminhada")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let media_type = match media_type_str.to_lowercase().as_str() {
        "image" => MediaType::Image,
        "video" => MediaType::Video,
        "audio" => MediaType::Audio,
        "document" => MediaType::Document,
        _ => {
            return erro(
                error_core::AppError::Validation(format!("media_type '{media_type_str}' inválido")),
                &env,
            )
        }
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    match p
        .send_media(
            name,
            &api_key_sec,
            to_number,
            media_type,
            media_url,
            caption,
            file_name,
            encaminhada,
        )
        .await
    {
        Ok(res) => ok_reply(
            &env,
            "SendWhatsappMediaReply",
            serde_json::json!({
                "status": "success",
                "message_id": res.message_id
            }),
        ),
        Err(e) => erro(
            error_core::AppError::Internal(format!("Falha ao enviar mídia pelo provedor: {e}")),
            &env,
        ),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "AdminBulkDisconnectInstances"))]
async fn handler_admin_bulk_disconnect(mut state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    // Apenas quem possui escopo "operacional:admin" pode prosseguir
    if !env.auth_scopes.contains(&"operacional:admin".to_string()) {
        return erro(
            error_core::AppError::Auth(
                "permissão insuficiente: Operação restrita a administradores operacionais".into(),
            ),
            &env,
        );
    }

    // Sem tenant a operação vale para TODOS. Um id ilegível não pode cair nesse
    // caso: quem digitou errado derrubaria o WhatsApp de todos os clientes.
    let tenant_id_opt = match payload
        .get("tenant_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(Uuid::parse_str)
        .transpose()
    {
        Ok(id) => id.filter(|id| !id.is_nil()),
        Err(_) => {
            return erro(
                error_core::AppError::Validation("tenant_id inválido".into()),
                &env,
            )
        }
    };

    let lista_res = if let Some(tenant_id) = tenant_id_opt {
        chamar_data_postgres(
            "ListWhatsappInstances",
            &tenant_id.to_string(),
            serde_json::json!({}),
            &env,
        )
        .await
    } else {
        chamar_data_postgres(
            "AdminListAllConnectedInstances",
            "00000000-0000-0000-0000-000000000000",
            serde_json::json!({}),
            &env,
        )
        .await
    };

    let insts = match lista_res {
        Ok(val) => match val
            .get("instances")
            .or_else(|| val.as_array().map(|_| &val))
        {
            Some(arr) => arr.as_array().cloned().unwrap_or_default(),
            None => Vec::new(),
        },
        Err(e) => return erro(e, &env),
    };

    let mut count = 0;
    // Conexões sem sessão (Cloud API): não desconectam por logout; vão citadas
    // no retorno e na trilha para o administrador decidir removê-las.
    let mut sem_sessao: Vec<i64> = Vec::new();
    for inst in insts {
        let name = inst.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let api_key = inst.get("api_key").and_then(|v| v.as_str()).unwrap_or("");
        let id = inst.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let inst_tenant = inst.get("tenant_id").and_then(|v| v.as_str()).unwrap_or("");

        if name.is_empty() || api_key.is_empty() || id == 0 {
            continue;
        }

        let provider_name = inst
            .get("provider")
            .and_then(|v| v.as_str())
            .unwrap_or("evolution");
        let p = match state.registry.resolve(provider_name) {
            Ok(prov) => prov,
            Err(_) => continue,
        };
        // Sem sessão de aparelho (Cloud API) não há logout: cortar o número é
        // remover a conexão, decisão destrutiva que fica explícita para o
        // administrador. A conexão é contada e citada no retorno, nunca
        // pulada em silêncio.
        if !descritor_efetivo(p.as_ref()).suporta(Capacidade::Desconectar) {
            tracing::warn!(
                instance_id = id,
                provider = provider_name,
                "corte em massa: conexão sem sessão não é desconectada; remova-a para cortar"
            );
            sem_sessao.push(id);
            continue;
        }

        let api_key_sec = SecretString::from(api_key.to_string());
        // Tenta desconectar no provedor
        if let Err(e) = p.disconnect_instance(name, &api_key_sec).await {
            tracing::warn!("Erro ao desconectar instância {name} no provedor: {:?}", e);
        }

        // Atualiza estado no banco
        let _ = chamar_data_postgres(
            "AtualizarEstadoInstancia",
            inst_tenant,
            serde_json::json!({ "id": id, "connection_state": "disconnected" }),
            &env,
        )
        .await;

        count += 1;
    }

    // Publica auditoria admin global se necessário (ver comentário em
    // handler_create_instance sobre o formato exigido pelo consumidor).
    let escopo = if tenant_id_opt.is_some() {
        "tenant"
    } else {
        "global"
    };
    let audit_payload = observability::AuditLogPayload {
        tenant_id: tenant_id_opt,
        level: "WARN".to_string(),
        service: "data_whatsapp".to_string(),
        trace_id: Some(env.traceparent.clone()),
        event: "whatsapp.admin.bulk_disconnect".to_string(),
        message: format!("Desconexão em massa de {count} instância(s) WhatsApp ({escopo})"),
        context: serde_json::json!({
            "count": count,
            "scope": escopo,
            "sem_sessao_nao_desconectadas": sem_sessao,
        }),
        user_id: (env.auth_user_id > 0).then_some(env.auth_user_id),
        ip_address: None,
        user_agent: user_agent_do_envelope(&env),
    };
    let audit_event = TenantEnvelope::novo(
        tenant_id_opt.unwrap_or_else(Uuid::nil),
        "security.audit",
        audit_payload,
    )
    .com_traceparent(env.traceparent.clone());
    let _ = transport::bus::publicar_evento_seguranca(&mut state.redis_conn, &audit_event).await;

    ok_reply(
        &env,
        "AdminBulkDisconnectInstancesReply",
        serde_json::json!({
            "count": count,
            "scope": tenant_id_opt.map(|t| t.to_string()).unwrap_or_else(|| "global".to_string()),
            "sem_sessao_nao_desconectadas": sem_sessao,
        }),
    )
}

#[tracing::instrument(skip_all, fields(rpc = "MarkWhatsappMessageRead", tenant_id = %env.tenant_id))]
async fn handler_mark_whatsapp_message_read(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let chat = match payload.get("chat").and_then(|v| v.as_str()) {
        Some(c) => c,
        None => {
            return erro(
                error_core::AppError::Validation("chat ausente".into()),
                &env,
            )
        }
    };

    let message_ids: Vec<String> = match payload.get("message_ids").and_then(|v| v.as_array()) {
        Some(arr) => arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect(),
        None => {
            return erro(
                error_core::AppError::Validation("message_ids ausente ou inválido".into()),
                &env,
            )
        }
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    // LSP: capacidade ausente vira Unsupported (sem no-op/panic), mapeado para AppError.
    let receipts = match p.read_receipts() {
        Some(r) => r,
        None => {
            return erro(
                error_core::AppError::Internal(
                    MessagingProviderError::Unsupported("read_receipts").to_string(),
                ),
                &env,
            )
        }
    };

    match receipts
        .mark_read(name, &api_key_sec, chat, &message_ids)
        .await
    {
        Ok(_) => ok_reply(
            &env,
            "MarkWhatsappMessageReadReply",
            serde_json::json!({ "status": "success" }),
        ),
        Err(e) => erro(
            error_core::AppError::Internal(format!("Falha ao marcar como lido no provedor: {e}")),
            &env,
        ),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "SendWhatsappReaction", tenant_id = %env.tenant_id))]
async fn handler_send_whatsapp_reaction(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let chat = match payload.get("chat").and_then(|v| v.as_str()) {
        Some(c) => c,
        None => {
            return erro(
                error_core::AppError::Validation("chat ausente".into()),
                &env,
            )
        }
    };

    let message_id = match payload.get("message_id").and_then(|v| v.as_str()) {
        Some(m) => m,
        None => {
            return erro(
                error_core::AppError::Validation("message_id ausente".into()),
                &env,
            )
        }
    };

    let emoji = match payload.get("emoji").and_then(|v| v.as_str()) {
        Some(e) => e,
        None => {
            return erro(
                error_core::AppError::Validation("emoji ausente".into()),
                &env,
            )
        }
    };

    let from_me = payload
        .get("from_me")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    // LSP: capacidade ausente vira Unsupported (sem no-op/panic), mapeado para AppError.
    let reactions = match p.reactions() {
        Some(r) => r,
        None => {
            return erro(
                error_core::AppError::Internal(
                    MessagingProviderError::Unsupported("reactions").to_string(),
                ),
                &env,
            )
        }
    };

    match reactions
        .send_reaction(name, &api_key_sec, chat, message_id, emoji, from_me)
        .await
    {
        Ok(res) => ok_reply(
            &env,
            "SendWhatsappReactionReply",
            serde_json::json!({ "status": "success", "message_id": res.message_id }),
        ),
        Err(e) => erro(
            error_core::AppError::Internal(format!("Falha ao reagir à mensagem no provedor: {e}")),
            &env,
        ),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "SetWhatsappPresence", tenant_id = %env.tenant_id))]
async fn handler_set_whatsapp_presence(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let chat = match payload.get("chat").and_then(|v| v.as_str()) {
        Some(c) => c,
        None => {
            return erro(
                error_core::AppError::Validation("chat ausente".into()),
                &env,
            )
        }
    };

    let state_str = match payload.get("state").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("state ausente".into()),
                &env,
            )
        }
    };

    let is_audio = payload
        .get("is_audio")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let presence_state = match state_str.to_lowercase().as_str() {
        "composing" => PresenceState::Composing,
        "recording" => PresenceState::Recording,
        "paused" => PresenceState::Paused,
        _ => {
            return erro(
                error_core::AppError::Validation(format!("state '{state_str}' inválido")),
                &env,
            )
        }
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    // LSP: capacidade ausente vira Unsupported (sem no-op/panic), mapeado para AppError.
    let presence = match p.presence() {
        Some(pr) => pr,
        None => {
            return erro(
                error_core::AppError::Internal(
                    MessagingProviderError::Unsupported("presence").to_string(),
                ),
                &env,
            )
        }
    };

    match presence
        .set_presence(name, &api_key_sec, chat, presence_state, is_audio)
        .await
    {
        Ok(_) => ok_reply(
            &env,
            "SetWhatsappPresenceReply",
            serde_json::json!({ "status": "success" }),
        ),
        Err(e) => erro(
            error_core::AppError::Internal(format!("Falha ao definir presença no provedor: {e}")),
            &env,
        ),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "GetWhatsappProfilePicture", tenant_id = %env.tenant_id))]
async fn handler_get_whatsapp_profile_picture(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let number = match payload.get("number").and_then(|v| v.as_str()) {
        Some(n) => n,
        None => {
            return erro(
                error_core::AppError::Validation("number ausente".into()),
                &env,
            )
        }
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    // LSP: capacidade ausente vira Unsupported (sem no-op/panic), mapeado para AppError.
    let profiles = match p.profiles() {
        Some(pr) => pr,
        None => {
            return erro(
                error_core::AppError::Internal(
                    MessagingProviderError::Unsupported("profile").to_string(),
                ),
                &env,
            )
        }
    };

    match profiles
        .get_profile_picture(name, &api_key_sec, number)
        .await
    {
        Ok(url) => ok_reply(
            &env,
            "GetWhatsappProfilePictureReply",
            serde_json::json!({ "url": url }),
        ),
        Err(e) => erro(
            error_core::AppError::Internal(format!(
                "Falha ao consultar foto de perfil no provedor: {e}"
            )),
            &env,
        ),
    }
}

/// B1 (plano 44) — lê a agenda da conexão `id` no provedor. A conexão é a do
/// tenant do envelope (o `data_postgres` só devolve conexão do tenant). Erro
/// de provedor sem agenda (Cloud API) é `Validation`; falha do provedor é
/// `Internal` sem o corpo (pode citar números).
async fn agenda_da_conexao(
    state: &AppState,
    env: &Envelope,
) -> Result<Vec<domain_contatos::agenda::ItemBruto>, error_core::AppError> {
    let payload: serde_json::Value = serde_json::from_slice(&env.payload)
        .map_err(|e| error_core::AppError::Validation(e.to_string()))?;
    let db_id = payload
        .get("id")
        .and_then(|v| v.as_i64())
        .filter(|v| *v > 0)
        .ok_or_else(|| error_core::AppError::Validation("conexão não informada".into()))?;
    let instance = chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        env,
    )
    .await?;
    let name = endereco_no_provedor(state, &instance).ok_or_else(|| {
        error_core::AppError::Database("não encontrado: Instância não encontrada".into())
    })?;
    let api_key = instance
        .get("api_key")
        .and_then(|v| v.as_str())
        .ok_or_else(|| error_core::AppError::Validation("Chave da instância ausente".into()))?;
    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = state
        .registry
        .resolve(provider_name)
        .map_err(|e| error_core::AppError::Internal(e.to_string()))?;
    let agenda = p.agenda().ok_or_else(|| {
        error_core::AppError::Validation(
            "esta conexão não tem agenda do celular (só conexões por QR code)".into(),
        )
    })?;
    let brutos = agenda
        .listar_agenda(name, &SecretString::from(api_key.to_string()))
        .await
        .map_err(|e| {
            tracing::warn!(
                error_code = "PROVIDER_ERROR",
                "falha ao ler a agenda no provedor"
            );
            error_core::AppError::Internal(format!("não foi possível ler a agenda agora: {e}"))
        })?;
    Ok(brutos
        .into_iter()
        .map(|b| domain_contatos::agenda::ItemBruto {
            jid: b.jid,
            nome_completo: b.nome_completo,
            primeiro_nome: b.primeiro_nome,
            nome_de_perfil: b.nome_de_perfil,
        })
        .collect())
}

/// B1 (plano 44) — a agenda da conexão, filtrada no servidor pela regra
/// B-D2: só `{telefone, nome}` de quem tem nome da agenda e telefone, e as
/// contagens do que ficou de fora. Nada de nome ou telefone no span.
#[tracing::instrument(
    skip_all,
    name = "agenda.listar_da_conexao",
    fields(rpc = "ListarAgendaDaConexao", tenant_id = %env.tenant_id, itens = tracing::field::Empty)
)]
async fn handler_listar_agenda_da_conexao(state: AppState, env: Envelope) -> Envelope {
    let brutos = match agenda_da_conexao(&state, &env).await {
        Ok(b) => b,
        Err(e) => return erro(e, &env),
    };
    let filtrada = domain_contatos::agenda::filtrar(&brutos);
    tracing::Span::current().record("itens", filtrada.itens.len());
    let itens: Vec<serde_json::Value> = filtrada
        .itens
        .iter()
        .flat_map(|i| {
            i.numeros
                .iter()
                .map(|n| serde_json::json!({ "telefone": n.telefone, "nome": i.nome }))
        })
        .collect();
    ok_reply(
        &env,
        "ListarAgendaDaConexaoReply",
        serde_json::json!({
            "itens": itens,
            "descartados": {
                "so_nome_de_perfil": filtrada.so_nome_de_perfil,
                "sem_telefone": filtrada.sem_telefone,
                "grupos_e_outros": filtrada.grupos_e_outros,
            },
        }),
    )
}

/// B1/B2 (plano 44) — só a contagem da agenda, sem nenhum item: o polling de
/// 5 s depois do pareamento (B-D12).
#[tracing::instrument(
    skip_all,
    name = "agenda.contar",
    fields(rpc = "ContarAgendaDaConexao", tenant_id = %env.tenant_id)
)]
async fn handler_contar_agenda_da_conexao(state: AppState, env: Envelope) -> Envelope {
    match agenda_da_conexao(&state, &env).await {
        Ok(brutos) => {
            let c = domain_contatos::agenda::contar(&brutos);
            ok_reply(
                &env,
                "ContarAgendaDaConexaoReply",
                serde_json::json!({ "com_nome_da_agenda": c.com_nome_da_agenda, "total": c.total }),
            )
        }
        Err(e) => erro(e, &env),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "DownloadWhatsappMedia", tenant_id = %env.tenant_id))]
async fn handler_download_whatsapp_media(state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let db_id = match payload.get("id").and_then(|v| v.as_i64()) {
        Some(id) => id,
        None => return erro(error_core::AppError::Validation("id ausente".into()), &env),
    };

    let message = match payload.get("message") {
        Some(m) if m.is_object() => m,
        _ => {
            return erro(
                error_core::AppError::Validation("message ausente ou inválido".into()),
                &env,
            )
        }
    };

    // Tamanho declarado acima do teto: recusa antes de consultar a instância e de
    // pedir o arquivo à Evolution (antes baixava inteiro para só depois medir).
    // Limite de tamanho (env, default 20 MB — abaixo do teto de 25 MB das APIs
    // de transcrição). Acima do limite é erro tratável, nunca pânico.
    let max_bytes = limite_midia_bytes();
    if let Some(declarado) = excede_limite_declarado(&payload, message, max_bytes) {
        return erro(
            error_core::AppError::Validation(format!(
                "mídia excede o limite de {max_bytes} bytes (declarado {declarado})"
            )),
            &env,
        );
    }

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };

    let name = match endereco_no_provedor(&state, &instance) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
                &env,
            )
        }
    };

    let api_key = match instance.get("api_key").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => {
            return erro(
                error_core::AppError::Validation("Chave da instância ausente".into()),
                &env,
            )
        }
    };

    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };

    let api_key_sec = SecretString::from(api_key.to_string());

    // LSP: capacidade ausente vira Unsupported (sem no-op/panic), mapeado para AppError.
    let downloader = match p.media_downloader() {
        Some(d) => d,
        None => {
            return erro(
                error_core::AppError::Internal(
                    MessagingProviderError::Unsupported("download").to_string(),
                ),
                &env,
            )
        }
    };

    match downloader.download_media(name, &api_key_sec, message).await {
        Ok(res) => {
            // Checagem pós-download continua: `fileLength` ausente, errado ou de
            // um pedido antigo não pode deixar passar mídia acima do teto.
            let bytes_estimados = bytes_estimados_base64(res.base64.len());
            if bytes_estimados > max_bytes {
                return erro(
                    error_core::AppError::Validation(format!(
                        "mídia excede o limite de {max_bytes} bytes (estimado {bytes_estimados})"
                    )),
                    &env,
                );
            }
            ok_reply(
                &env,
                "DownloadWhatsappMediaReply",
                serde_json::json!({
                    "base64": res.base64,
                    "mime_type": res.mime_type
                }),
            )
        }
        Err(e) => erro(
            error_core::AppError::Internal(format!("Falha ao baixar mídia no provedor: {e}")),
            &env,
        ),
    }
}

/// P6 — teto do avatar baixado do CDN do WhatsApp (1 MiB). As fotos de perfil
/// reais ficam na casa das dezenas de KB; acima disso é anomalia.
const TETO_FOTO_CONTATO_BYTES: usize = 1024 * 1024;

/// P6 — só segue URL do CDN do WhatsApp: a URL vem do provedor, mas é dado
/// externo (anti-SSRF). Exige https e host `*.whatsapp.net`.
fn host_permitido(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|h| h == "pps.whatsapp.net" || h.ends_with(".whatsapp.net"))
}

/// P6 — cliente HTTP do download do avatar. Redirect só é seguido se o destino
/// também passa em [`host_permitido`] (no máximo 3 saltos); fora disso a
/// resposta 3xx volta para quem chamou, que a trata como host recusado.
fn cliente_http_foto() -> anyhow::Result<reqwest::Client> {
    let politica = reqwest::redirect::Policy::custom(|tentativa| {
        if tentativa.previous().len() >= 3 || !host_permitido(tentativa.url()) {
            tentativa.stop()
        } else {
            tentativa.follow()
        }
    });
    Ok(reqwest::Client::builder()
        .redirect(politica)
        // Abaixo do prazo de 15 s do worker para o RPC inteiro (provedor + CDN).
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(8))
        .build()?)
}

/// P6 — por que a foto baixada não serviu. Vira o `resultado` do span no worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FotoRecusada {
    HostRecusado,
    GrandeDemais,
    TipoRecusado,
}

impl FotoRecusada {
    fn como_str(self) -> &'static str {
        match self {
            FotoRecusada::HostRecusado => "host_recusado",
            FotoRecusada::GrandeDemais => "grande_demais",
            FotoRecusada::TipoRecusado => "tipo_recusado",
        }
    }
}

/// P6 — o que o download da foto concluiu.
#[derive(Debug)]
enum DownloadDaFoto {
    Baixada { bytes: Vec<u8>, mime: String },
    Recusada(FotoRecusada),
}

/// P6 — `image/*` sem parâmetros (`image/jpeg; charset=…` → `image/jpeg`).
fn mime_de_imagem(content_type: Option<&str>) -> Option<String> {
    let base = content_type?.split(';').next()?.trim().to_ascii_lowercase();
    let subtipo = base.strip_prefix("image/")?;
    let valido = !subtipo.is_empty()
        && subtipo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    valido.then_some(base)
}

/// P6 — confere a resposta do CDN e lê o corpo com teto, sem nunca acumular
/// mais que `teto` bytes (o `Content-Length` pode mentir ou faltar).
async fn ler_imagem_limitada(
    mut resp: reqwest::Response,
    teto: usize,
) -> Result<DownloadDaFoto, reqwest::Error> {
    // Redirect parado pela política = destino fora do CDN do WhatsApp.
    if resp.status().is_redirection() {
        return Ok(DownloadDaFoto::Recusada(FotoRecusada::HostRecusado));
    }
    resp.error_for_status_ref()?;
    let Some(mime) = mime_de_imagem(
        resp.headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
    ) else {
        return Ok(DownloadDaFoto::Recusada(FotoRecusada::TipoRecusado));
    };
    if resp.content_length().is_some_and(|n| n > teto as u64) {
        return Ok(DownloadDaFoto::Recusada(FotoRecusada::GrandeDemais));
    }
    let mut bytes = Vec::new();
    while let Some(pedaco) = resp.chunk().await? {
        if bytes.len() + pedaco.len() > teto {
            return Ok(DownloadDaFoto::Recusada(FotoRecusada::GrandeDemais));
        }
        bytes.extend_from_slice(&pedaco);
    }
    Ok(DownloadDaFoto::Baixada { bytes, mime })
}

/// P6 — baixa o avatar da URL que o provedor devolveu. A URL nunca vai para
/// log nem span: carrega token e identifica o contato.
async fn baixar_foto_do_cdn(
    http: &reqwest::Client,
    url: &str,
    teto: usize,
) -> Result<DownloadDaFoto, String> {
    let Ok(url) = reqwest::Url::parse(url) else {
        return Ok(DownloadDaFoto::Recusada(FotoRecusada::HostRecusado));
    };
    if !host_permitido(&url) {
        return Ok(DownloadDaFoto::Recusada(FotoRecusada::HostRecusado));
    }
    // `without_url`: o erro do reqwest embute a URL, e ela não pode vazar.
    let resp = http
        .get(url)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    ler_imagem_limitada(resp, teto)
        .await
        .map_err(|e| e.without_url().to_string())
}

/// P6 — `BaixarFotoDoContato { id, number }`: pede o avatar ao provedor
/// (`/user/avatar`) e baixa o binário do CDN do WhatsApp.
///
/// Resposta:
/// - `{ base64, mime }` — foto baixada (até 1 MiB, `image/*`);
/// - `{ sem_foto: true }` — o provedor não tem foto (ou a privacidade esconde);
/// - `{ recusada: "host_recusado" | "grande_demais" | "tipo_recusado" }`.
///
/// Erro de envelope só para falha transitória (instância, rede, CDN fora).
/// Nem a URL do CDN nem o número entram em span ou log.
#[tracing::instrument(
    skip_all,
    fields(
        rpc = "BaixarFotoDoContato",
        tenant_id = %env.tenant_id,
        resultado = tracing::field::Empty,
    )
)]
async fn handler_baixar_foto_do_contato(state: AppState, env: Envelope) -> Envelope {
    let span = tracing::Span::current();
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };
    let Some(db_id) = payload.get("id").and_then(|v| v.as_i64()) else {
        return erro(error_core::AppError::Validation("id ausente".into()), &env);
    };
    let Some(number) = payload
        .get("number")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return erro(
            error_core::AppError::Validation("number ausente".into()),
            &env,
        );
    };

    let instance = match chamar_data_postgres(
        "GetWhatsappInstance",
        &env.tenant_id,
        serde_json::json!({ "id": db_id }),
        &env,
    )
    .await
    {
        Ok(inst) => inst,
        Err(e) => return erro(e, &env),
    };
    let Some(name) = endereco_no_provedor(&state, &instance) else {
        return erro(
            error_core::AppError::Database("não encontrado: Instância não encontrada".into()),
            &env,
        );
    };
    let Some(api_key) = instance.get("api_key").and_then(|v| v.as_str()) else {
        return erro(
            error_core::AppError::Validation("Chave da instância ausente".into()),
            &env,
        );
    };
    let provider_name = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Internal(e.to_string()), &env),
    };
    let Some(profiles) = p.profiles() else {
        return erro(
            error_core::AppError::Internal(
                MessagingProviderError::Unsupported("profile").to_string(),
            ),
            &env,
        );
    };

    let api_key_sec = SecretString::from(api_key.to_string());
    let url = match profiles
        .get_profile_picture(name, &api_key_sec, number)
        .await
    {
        Ok(Some(u)) => u,
        Ok(None) => {
            span.record("resultado", "sem_foto");
            return ok_reply(
                &env,
                "BaixarFotoDoContatoReply",
                serde_json::json!({ "sem_foto": true }),
            );
        }
        Err(e) => {
            span.record("resultado", "erro");
            return erro(
                error_core::AppError::Internal(format!(
                    "Falha ao consultar foto de perfil no provedor: {e}"
                )),
                &env,
            );
        }
    };

    match baixar_foto_do_cdn(&state.http_foto, &url, TETO_FOTO_CONTATO_BYTES).await {
        Ok(DownloadDaFoto::Baixada { bytes, mime }) => {
            span.record("resultado", "ok");
            ok_reply(
                &env,
                "BaixarFotoDoContatoReply",
                serde_json::json!({
                    "base64": base64::Engine::encode(
                        &base64::engine::general_purpose::STANDARD,
                        &bytes,
                    ),
                    "mime": mime,
                }),
            )
        }
        Ok(DownloadDaFoto::Recusada(motivo)) => {
            span.record("resultado", motivo.como_str());
            tracing::warn!(motivo = motivo.como_str(), "foto do contato recusada");
            ok_reply(
                &env,
                "BaixarFotoDoContatoReply",
                serde_json::json!({ "recusada": motivo.como_str() }),
            )
        }
        Err(e) => {
            span.record("resultado", "erro");
            erro(
                error_core::AppError::Internal(format!("Falha ao baixar a foto do contato: {e}")),
                &env,
            )
        }
    }
}

// ------------------------------------------------------------------ canais
//
// Contrato genérico de canal: o catálogo de provedores (descritor por
// provedor, que o app usa para montar a tela) e a conexão por credenciais.
// O fluxo do QR continua em `CreateWhatsappInstance`/`GetWhatsappInstanceStatus`.

/// Provedores que o tenant pode CONECTAR neste ambiente.
///
/// `SMARTCORE_CANAIS_HABILITADOS` (lista separada por vírgula, no `<env>.vars`).
/// Ausente ou vazio = só `evolution`, o comportamento de antes desta mudança:
/// um provedor experimental nunca aparece habilitado por esquecimento.
fn provedores_habilitados() -> Vec<String> {
    lista_de_habilitados(
        std::env::var("SMARTCORE_CANAIS_HABILITADOS")
            .ok()
            .as_deref(),
    )
}

fn lista_de_habilitados(valor: Option<&str>) -> Vec<String> {
    let lista: Vec<String> = valor
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if lista.is_empty() {
        vec!["evolution".to_string()]
    } else {
        lista
    }
}

/// Se o tenant pode conectar este provedor agora, e por quê não.
fn situacao_do_provedor(d: &ChannelDescriptor, habilitados: &[String]) -> (bool, String) {
    if d.estagio == infrastructure_messaging::Estagio::Planejado {
        return (
            false,
            "Em planejamento: ainda não há adaptador para este canal.".into(),
        );
    }
    if !habilitados.iter().any(|h| h == &d.provider) {
        return (false, "Não habilitado neste ambiente.".into());
    }
    (true, String::new())
}

/// Recusa conectar por um provedor desabilitado ou por um modo que ele não
/// tem. Devolve o descritor para quem precisa dele em seguida.
fn conferir_provedor_para_conectar(
    p: &dyn MessagingProvider,
    modo: Capacidade,
) -> Result<ChannelDescriptor, error_core::AppError> {
    let d = descritor_efetivo(p);
    let (habilitado, motivo) = situacao_do_provedor(&d, &provedores_habilitados());
    if !habilitado {
        return Err(error_core::AppError::Validation(format!(
            "o provedor '{}' não pode ser conectado: {motivo}",
            d.provider
        )));
    }
    if !d.suporta(modo) {
        let como = match modo {
            Capacidade::QrPairing => "por QR code",
            Capacidade::TokenConnect => "por credenciais",
            _ => "por este caminho",
        };
        return Err(error_core::AppError::Validation(format!(
            "o provedor '{}' não conecta {como}",
            d.provider
        )));
    }
    Ok(d)
}

/// Como o adaptador desta instância a endereça no provedor: o NOME (Evolution)
/// ou o id externo gravado em `instance_id` (Cloud API: o `phone_number_id`).
///
/// Para a Evolution o resultado é idêntico ao `instance.get("name")` de antes —
/// é o que mantém as instâncias existentes (a 181 da dev) intactas.
fn endereco_no_provedor<'a>(state: &AppState, instance: &'a serde_json::Value) -> Option<&'a str> {
    let provider = instance
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("evolution");
    let endereco = state
        .registry
        .resolve(provider)
        .map(|p| p.descritor().endereco)
        .unwrap_or(EnderecoNoProvedor::Nome);
    match endereco {
        EnderecoNoProvedor::Nome => instance.get("name").and_then(|v| v.as_str()),
        EnderecoNoProvedor::IdExterno => instance
            .get("instance_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty()),
    }
}

/// O catálogo: um descritor por provedor registrado, mais os canais planejados
/// (sem adaptador), cada um com `habilitado` e o motivo quando não está.
#[tracing::instrument(skip_all, fields(rpc = "ListChannelProviders", tenant_id = %env.tenant_id))]
async fn handler_list_channel_providers(state: AppState, env: Envelope) -> Envelope {
    let habilitados = provedores_habilitados();
    let registrados: Vec<ChannelDescriptor> = state
        .registry
        .listar()
        .iter()
        .map(|p| descritor_efetivo(p.as_ref()))
        .collect();
    let planejados = catalogo_planejado()
        .into_iter()
        .filter(|d| !registrados.iter().any(|r| r.provider == d.provider));

    let provedores: Vec<serde_json::Value> = registrados
        .iter()
        .cloned()
        .chain(planejados)
        .map(|d| {
            let (habilitado, motivo) = situacao_do_provedor(&d, &habilitados);
            let mut v = serde_json::to_value(&d).unwrap_or_default();
            v["habilitado"] = serde_json::json!(habilitado);
            v["motivo_indisponivel"] = serde_json::json!(motivo);
            v
        })
        .collect();

    ok_reply(
        &env,
        "ListChannelProvidersReply",
        serde_json::json!({ "provedores": provedores }),
    )
}

/// A falha do `AtualizarInstanciaProviderId` é a unicidade do id externo
/// (número já em outra conexão viva) — e não queda ou timeout do banco, que
/// têm de chegar à tela como são.
fn id_externo_duplicado(erro: &str) -> bool {
    let e = erro.to_ascii_lowercase();
    e.contains("duplicate key") || e.contains("unique") || e.contains("instance_id_viva")
}

/// URL pública que o app da Meta do ambiente chama. Vai na resposta da
/// conexão para a tela mostrar onde configurar; vazia quando o ambiente não a
/// declarou (`META_WEBHOOK_URL_PUBLICA`).
fn url_publica_do_webhook_meta() -> String {
    std::env::var("META_WEBHOOK_URL_PUBLICA")
        .ok()
        .map(|v| v.trim().to_string())
        .unwrap_or_default()
}

/// Conecta um canal por credenciais (`TokenConnect`).
///
/// Ordem pensada para não deixar sujeira: valida no provedor ANTES de gravar
/// (credencial errada não vira linha no banco); grava o registro; grava o id
/// externo — se falhar (o número já está em outra conexão: `instance_id` é
/// único), desfaz o registro.
#[tracing::instrument(skip_all, fields(rpc = "ConnectChannel", tenant_id = %env.tenant_id))]
async fn handler_connect_channel(mut state: AppState, env: Envelope) -> Envelope {
    let payload: serde_json::Value = match serde_json::from_slice(&env.payload) {
        Ok(v) => v,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };

    let Some(nome) = payload
        .get("instance_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return erro(
            error_core::AppError::Validation("instance_name ausente".into()),
            &env,
        );
    };
    let Some(provider_name) = payload.get("provider").and_then(|v| v.as_str()) else {
        return erro(
            error_core::AppError::Validation("provider ausente".into()),
            &env,
        );
    };

    let p = match state.registry.resolve(provider_name) {
        Ok(prov) => prov,
        Err(e) => return erro(error_core::AppError::Validation(e.to_string()), &env),
    };
    let descritor = match conferir_provedor_para_conectar(p.as_ref(), Capacidade::TokenConnect) {
        Ok(d) => d,
        Err(e) => return erro(e, &env),
    };
    let Some(conector) = p.token_connect() else {
        return erro(
            error_core::AppError::Validation("provedor sem conexão por credenciais".into()),
            &env,
        );
    };

    if let Err(e) = aplicar_quota_guard("instancias", &env).await {
        return erro(e, &env);
    }

    // Só chaves do formulário declarado: campo inventado pelo cliente não
    // chega ao adaptador.
    let campos: Vec<CredencialInformada> = payload
        .get("campos")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|c| {
                    let chave = c.get("chave")?.as_str()?;
                    let valor = c.get("valor")?.as_str()?;
                    descritor
                        .config_schema
                        .iter()
                        .any(|f| f.chave == chave)
                        .then(|| CredencialInformada {
                            chave: chave.to_string(),
                            valor: SecretString::from(valor.to_string()),
                        })
                })
                .collect()
        })
        .unwrap_or_default();

    // 1. Valida no provedor.
    let conectado = match conector.conectar_com_credenciais(&campos).await {
        Ok(c) => c,
        Err(e) => {
            return erro(
                error_core::AppError::Validation(format!("o provedor recusou as credenciais: {e}")),
                &env,
            )
        }
    };

    // 2. Registro da conexão. O token vai cifrado em `api_key`.
    let db_record = match chamar_data_postgres(
        "CreateWhatsappInstanceRecord",
        &env.tenant_id,
        serde_json::json!({
            "name": nome,
            "api_key": conectado.token.expose_secret(),
            "provider": provider_name,
        }),
        &env,
    )
    .await
    {
        Ok(r) => r,
        Err(e) => return erro(e, &env),
    };
    let Some(db_id) = db_record.get("id").and_then(|v| v.as_i64()) else {
        return erro(
            error_core::AppError::Internal("ID de banco não retornado pelo data_postgres".into()),
            &env,
        );
    };

    // 3. Id externo: é a chave de roteamento do webhook.
    if let Err(e) = chamar_data_postgres(
        "AtualizarInstanciaProviderId",
        &env.tenant_id,
        serde_json::json!({
            "id": db_id,
            "instance_id": conectado.id_externo,
            "phone_number": conectado.telefone,
        }),
        &env,
    )
    .await
    {
        if let Err(falha) = chamar_data_postgres(
            "AdminDeletarInstancia",
            &env.tenant_id,
            serde_json::json!({ "id": db_id }),
            &env,
        )
        .await
        {
            tracing::error!(
                instance_id = db_id,
                erro = %falha,
                "desfazer o registro falhou: conexão sem id externo ficou no banco (removível pela tela)"
            );
        }
        let duplicado = id_externo_duplicado(&e.to_string());
        tracing::warn!(erro = %e, duplicado, "id externo recusado; registro desfeito");
        return erro(
            if duplicado {
                error_core::AppError::Validation(
                    "este número já está conectado em outra conexão".into(),
                )
            } else {
                e
            },
            &env,
        );
    }

    // 4. Tipo do canal e configuração não secreta. Best-effort: sem ela a
    // conexão funciona (envio e saúde só usam o id externo e o token).
    if let Err(e) = chamar_data_postgres(
        "GravarConfigDoCanal",
        &env.tenant_id,
        serde_json::json!({
            "id": db_id,
            "channel_kind": descritor.kind,
            "provider_config": conectado.config,
        }),
        &env,
    )
    .await
    {
        tracing::warn!(instance_id = db_id, erro = %e, "falha ao gravar a configuração do canal");
    }

    gravar_estado(&env, db_id, "connected").await;

    auditar_instancia(
        &mut state.redis_conn,
        &env,
        "whatsapp.instance.create",
        format!("Conexão '{nome}' criada por credenciais (provedor: {provider_name})"),
        serde_json::json!({ "instance_id": db_id, "instance_name": nome, "provider": provider_name }),
    )
    .await;

    let webhook_url = url_publica_do_webhook_meta();
    let instrucoes = if webhook_url.is_empty() {
        "Conexão validada. O recebimento de mensagens depende do webhook do app \
         da Meta deste ambiente, configurado pelo administrador do servidor."
            .to_string()
    } else {
        format!(
            "Conexão validada. No app da Meta, o webhook do WhatsApp deve apontar \
             para {webhook_url} com o campo \"messages\" assinado."
        )
    };

    ok_reply(
        &env,
        "ConnectChannelReply",
        serde_json::json!({
            "status": "success",
            "id": db_id,
            "instance_name": nome,
            "provider": provider_name,
            "phone_number": conectado.telefone,
            "connection_state": "connected",
            "webhook_url": webhook_url,
            "instrucoes": instrucoes,
        }),
    )
}

/// Limite de tamanho de mídia baixada, em bytes. Configurável por
/// `SMARTCORE_MEDIA_MAX_BYTES`; default 20 MiB.
fn limite_midia_bytes() -> u64 {
    std::env::var("SMARTCORE_MEDIA_MAX_BYTES")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(20 * 1024 * 1024)
}

/// Inteiro não negativo vindo como número ou string (`"123"`); o resto é `None`.
fn como_tamanho(v: &serde_json::Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

/// Tamanho declarado da mídia: `file_length` do pedido (worker novo) ou, sem ele
/// (`null`/ausente — worker antigo), o `fileLength` do sub-objeto da mensagem
/// (`imageMessage`, `videoMessage`…). Sem nenhum dos dois, `None`.
fn tamanho_declarado_midia(
    payload: &serde_json::Value,
    message: &serde_json::Value,
) -> Option<u64> {
    if let Some(n) = payload.get("file_length").and_then(como_tamanho) {
        return Some(n);
    }
    for sub in message.as_object()?.values() {
        if let Some(n) = sub.get("fileLength").and_then(como_tamanho) {
            return Some(n);
        }
    }
    None
}

/// `Some(tamanho)` quando o tamanho declarado passa do teto (recusa antes do
/// download). No limite exato ou sem tamanho declarado, segue para o download.
fn excede_limite_declarado(
    payload: &serde_json::Value,
    message: &serde_json::Value,
    max_bytes: u64,
) -> Option<u64> {
    tamanho_declarado_midia(payload, message).filter(|n| *n > max_bytes)
}

/// Estima os bytes decodificados a partir do comprimento de uma string base64
/// (evita decodificar só para medir). base64 padrão: cada 4 chars ≈ 3 bytes.
fn bytes_estimados_base64(base64_len: usize) -> u64 {
    (base64_len as u64).saturating_mul(3) / 4
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- P6: foto do contato (anti-SSRF, teto e tipo) ---

    fn url(s: &str) -> reqwest::Url {
        reqwest::Url::parse(s).expect("url de teste")
    }

    #[test]
    fn host_permitido_aceita_so_https_do_cdn_do_whatsapp() {
        assert!(host_permitido(&url(
            "https://pps.whatsapp.net/v/t61/abc.jpg"
        )));
        assert!(host_permitido(&url("https://mmg.whatsapp.net/d/f/x")));
        // Esquema errado.
        assert!(!host_permitido(&url(
            "http://pps.whatsapp.net/v/t61/abc.jpg"
        )));
        // Sufixo sem o ponto não é subdomínio.
        assert!(!host_permitido(&url("https://evilwhatsapp.net/x")));
        // O host real é o último rótulo, não o que aparece no começo.
        assert!(!host_permitido(&url("https://pps.whatsapp.net.evil.com/x")));
        // Credencial embutida não muda o host verificado.
        assert!(!host_permitido(&url(
            "https://pps.whatsapp.net@169.254.169.254/x"
        )));
        // Rede interna e loopback.
        assert!(!host_permitido(&url("https://127.0.0.1/x")));
        assert!(!host_permitido(&url("https://evolution:8080/x")));
    }

    #[test]
    fn mime_de_imagem_so_aceita_image() {
        assert_eq!(
            mime_de_imagem(Some("image/jpeg")),
            Some("image/jpeg".into())
        );
        assert_eq!(
            mime_de_imagem(Some("Image/WEBP; charset=binary")),
            Some("image/webp".into())
        );
        assert_eq!(mime_de_imagem(Some("text/html")), None);
        assert_eq!(mime_de_imagem(Some("image/")), None);
        assert_eq!(mime_de_imagem(Some("image/svg+xml\r\nX: y")), None);
        assert_eq!(mime_de_imagem(None), None);
    }

    #[tokio::test]
    async fn baixar_foto_recusa_host_fora_do_cdn_sem_fazer_requisicao() {
        // O wiremock não recebe nada: a recusa acontece antes do GET.
        let servidor = MockServer::start().await;
        let http = reqwest::Client::new();
        let r = baixar_foto_do_cdn(&http, &format!("{}/foto.jpg", servidor.uri()), 1024)
            .await
            .expect("recusa não é erro");
        assert!(matches!(
            r,
            DownloadDaFoto::Recusada(FotoRecusada::HostRecusado)
        ));
        assert!(servidor
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty());
    }

    #[tokio::test]
    async fn ler_imagem_limitada_aplica_teto_tipo_e_redirect() {
        let servidor = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/grande"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(vec![0u8; 2048]),
            )
            .mount(&servidor)
            .await;
        Mock::given(method("GET"))
            .and(path("/html"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/html")
                    .set_body_string("<html></html>"),
            )
            .mount(&servidor)
            .await;
        Mock::given(method("GET"))
            .and(path("/ok"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(vec![7u8; 100]),
            )
            .mount(&servidor)
            .await;
        Mock::given(method("GET"))
            .and(path("/desvio"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "http://169.254.169.254/"),
            )
            .mount(&servidor)
            .await;

        // A mesma política de produção: o redirect para fora do CDN não é seguido.
        let http = cliente_http_foto().expect("cliente");
        let get = |p: &str| http.get(format!("{}{p}", servidor.uri())).send();

        let grande = ler_imagem_limitada(get("/grande").await.unwrap(), 1024)
            .await
            .unwrap();
        assert!(matches!(
            grande,
            DownloadDaFoto::Recusada(FotoRecusada::GrandeDemais)
        ));

        let html = ler_imagem_limitada(get("/html").await.unwrap(), 1024)
            .await
            .unwrap();
        assert!(matches!(
            html,
            DownloadDaFoto::Recusada(FotoRecusada::TipoRecusado)
        ));

        let desvio = ler_imagem_limitada(get("/desvio").await.unwrap(), 1024)
            .await
            .unwrap();
        assert!(matches!(
            desvio,
            DownloadDaFoto::Recusada(FotoRecusada::HostRecusado)
        ));

        match ler_imagem_limitada(get("/ok").await.unwrap(), 1024)
            .await
            .unwrap()
        {
            DownloadDaFoto::Baixada { bytes, mime } => {
                assert_eq!(bytes.len(), 100);
                assert_eq!(mime, "image/jpeg");
            }
            outro => panic!("esperava a foto baixada, veio {outro:?}"),
        }
    }

    // --- O que a reconciliação conclui depois de tentar religar ---
    //
    // A regra que decide se o cliente é incomodado ou não. Errar aqui custa dos
    // dois lados: pedir QR de um WhatsApp saudável, ou ficar em silêncio
    // enquanto nenhuma mensagem entra.

    #[test]
    fn religada_com_sucesso_nao_incomoda_o_cliente() {
        let (texto, religada, parear) = desfecho_da_religada(ConnectionState::Connected);
        assert_eq!(texto, "connected");
        assert!(religada);
        assert!(!parear, "religou sozinho: o atendente nem precisa saber");
    }

    #[test]
    fn sessao_recusada_apos_religar_exige_pareamento() {
        // Socket aberto e sessão não confirmada DEPOIS de um connect é o retrato
        // do aparelho desvinculado pelo WhatsApp: reconectar de novo não muda
        // nada, só o QR resolve.
        let (texto, religada, parear) = desfecho_da_religada(ConnectionState::Connecting);
        assert_eq!(texto, "connecting");
        assert!(!religada);
        assert!(parear);
    }

    #[test]
    fn socket_que_nem_abriu_tambem_pede_pareamento() {
        let (texto, religada, parear) = desfecho_da_religada(ConnectionState::Disconnected);
        assert_eq!(texto, "disconnected");
        assert!(!religada);
        assert!(parear);
    }

    // --- Quando a reconciliação nem tenta religar ---
    //
    // Cada `connect` numa instância sem sessão prende a evolution-go num laço
    // de QR que não termina sozinho. O filtro abaixo é o que impede o tick
    // periódico de empilhar esses laços até derrubar o gateway.

    #[test]
    fn tela_de_pareamento_vale_por_tres_minutos_e_nunca_menos_de_um() {
        std::env::remove_var("SMARTCORE_WHATSAPP_PAREAMENTO_TTL_S");
        assert_eq!(pareamento_ttl_s(), 180);
        std::env::set_var("SMARTCORE_WHATSAPP_PAREAMENTO_TTL_S", "10");
        assert_eq!(
            pareamento_ttl_s(),
            60,
            "abaixo de um minuto a tela lenta perderia o QR"
        );
        std::env::remove_var("SMARTCORE_WHATSAPP_PAREAMENTO_TTL_S");
    }

    #[test]
    fn nome_no_gateway_recebe_o_prefixo_do_ambiente_uma_vez() {
        // Sem prefixo (prod): o nome digitado vai como está.
        assert_eq!(nome_no_gateway(None, "loja"), "loja");
        assert_eq!(nome_no_gateway(Some(""), "loja"), "loja");
        assert_eq!(nome_no_gateway(Some("   "), "loja"), "loja");
        // Com prefixo (dev): prefixa uma única vez.
        assert_eq!(nome_no_gateway(Some("dev-"), "loja"), "dev-loja");
        assert_eq!(nome_no_gateway(Some(" dev- "), "loja"), "dev-loja");
        assert_eq!(nome_no_gateway(Some("dev-"), "dev-loja"), "dev-loja");
    }

    #[test]
    fn base_do_webhook_e_configuravel_por_ambiente() {
        assert_eq!(montar_base_webhook(None), "http://webhook_ingress:9200");
        assert_eq!(montar_base_webhook(Some("")), "http://webhook_ingress:9200");
        assert_eq!(
            montar_base_webhook(Some("  ")),
            "http://webhook_ingress:9200"
        );
        assert_eq!(
            montar_base_webhook(Some("http://172.17.0.1:9211")),
            "http://172.17.0.1:9211"
        );
        assert_eq!(
            montar_base_webhook(Some(" http://172.17.0.1:9211/ ")),
            "http://172.17.0.1:9211",
            "barra final geraria //webhook"
        );
    }

    #[test]
    fn webhook_da_instancia_aponta_para_o_ingress_do_tenant() {
        // Os eventos agora vêm do descritor da Evolution; a lista tem de ser
        // a mesma de antes (é o que a 181 da dev assina).
        let evolution = EvolutionProvider::new("http://x", SecretString::from("k".to_string()));
        let w = webhook_da_instancia(&evolution, "evolution", "t-1", 181);
        assert_eq!(
            w.url,
            "http://webhook_ingress:9200/webhook/evolution/t-1/181"
        );
        assert!(w.subscribe.iter().any(|e| e == "CONNECTION"));
        assert!(w.subscribe.iter().any(|e| e == "MESSAGE"));
        assert!(w.subscribe.iter().any(|e| e == "READ_RECEIPT"));
        // Histórico do aparelho: sem a assinatura, a evolution-go o descarta.
        assert!(w.subscribe.iter().any(|e| e == "HISTORY_SYNC"));
    }

    #[test]
    fn queda_de_instancia_que_estava_no_ar_religa() {
        assert_eq!(
            impedimento_para_religar(&ConnectionState::Disconnected, Some("connected"), false),
            None
        );
    }

    #[test]
    fn instancia_ja_em_qr_nao_ganha_outro_cliente() {
        // Mesmo gravada como `connected`: socket aberto sem sessão é aparelho
        // desvinculado, e o provedor já está exibindo QR.
        assert_eq!(
            impedimento_para_religar(&ConnectionState::Connecting, Some("connected"), false),
            Some("aguardando_qr")
        );
    }

    #[test]
    fn sessao_pareada_em_connecting_e_religada_e_nao_cancelada() {
        // Aparelho vinculado + Connecting + banco `connected`: é queda de uma
        // sessão viva. Religa (sem impedimento), em vez de tratar como QR.
        assert_eq!(
            impedimento_para_religar(&ConnectionState::Connecting, Some("connected"), true),
            None
        );
    }

    #[test]
    fn sessao_pareada_connecting_prolongado_nunca_gera_delete() {
        // O caso do relatório: pareada, `connecting` no tick anterior e agora.
        // Antes caía em `aguardando_qr` e o handler apagava a instância.
        let motivo =
            impedimento_para_religar(&ConnectionState::Connecting, Some("connecting"), true)
                .expect("não religa de novo na mesma queda");
        assert_eq!(motivo, "sem_sessao_para_religar");
        assert!(
            !deve_cancelar_pareamento(motivo, &ConnectionState::Connecting, Some("connecting")),
            "sessão pareada não pode ser apagada no provedor"
        );
    }

    #[test]
    fn qr_abandonado_sem_aparelho_continua_cancelavel() {
        // Incidente de 24/09: instância nunca pareada presa em QR. Dois ticks em
        // `connecting` sem aparelho vinculado continuam levando ao cancelamento.
        let motivo =
            impedimento_para_religar(&ConnectionState::Connecting, Some("connecting"), false)
                .unwrap();
        assert_eq!(motivo, "aguardando_qr");
        assert!(deve_cancelar_pareamento(
            motivo,
            &ConnectionState::Connecting,
            Some("connecting")
        ));
        // No primeiro tick (banco ainda `connected`) só se marca, não se apaga.
        assert!(!deve_cancelar_pareamento(
            motivo,
            &ConnectionState::Connecting,
            Some("connected")
        ));
    }

    #[test]
    fn instancia_sem_sessao_nao_e_religada_a_cada_tick() {
        for gravado in [Some("connecting"), Some("disconnected"), None] {
            assert_eq!(
                impedimento_para_religar(&ConnectionState::Disconnected, gravado, false),
                Some("sem_sessao_para_religar"),
                "gravado = {gravado:?}"
            );
        }
    }

    #[test]
    fn provedor_mudo_nao_vira_pedido_de_qr() {
        // "Não sei" não é "está fora". Mandar parear por causa de um provedor
        // que engasgou seria pior que esperar o próximo ciclo.
        let (texto, religada, parear) = desfecho_da_religada(ConnectionState::Unknown);
        assert_eq!(texto, "unknown");
        assert!(!religada);
        assert!(!parear);
    }
    use contracts::Envelope;
    use secrecy::SecretString;
    use transport::{Endpoint, Server};
    use wiremock::matchers::{method, path};
    use wiremock::Mock;
    use wiremock::MockServer;
    use wiremock::ResponseTemplate;

    // FakeProvider para provar o DIP e LSP nos testes
    struct FakeMessagingProvider;

    #[async_trait]
    impl InstanceManager for FakeMessagingProvider {
        fn provider_name(&self) -> &'static str {
            "fake"
        }
        async fn create_instance(
            &self,
            name: &str,
            custom_token: Option<&SecretString>,
        ) -> Result<CreateInstanceResult, MessagingProviderError> {
            let _ = (name, custom_token);
            Ok(CreateInstanceResult {
                provider_instance_id: "fake-id-123".to_string(),
                instance_token: "fake-token".to_string(),
            })
        }
        async fn delete_instance(&self, name: &str) -> Result<(), MessagingProviderError> {
            let _ = name;
            Ok(())
        }
        async fn connect_instance(
            &self,
            name: &str,
            token: &SecretString,
            webhook: &WebhookConfig,
        ) -> Result<(), MessagingProviderError> {
            let _ = (name, token, webhook);
            Ok(())
        }
        async fn disconnect_instance(
            &self,
            name: &str,
            token: &SecretString,
        ) -> Result<(), MessagingProviderError> {
            let _ = (name, token);
            Ok(())
        }
        async fn reconnect_instance(
            &self,
            name: &str,
            token: &SecretString,
        ) -> Result<(), MessagingProviderError> {
            let _ = (name, token);
            Ok(())
        }
        async fn get_connection_state(
            &self,
            name: &str,
            token: &SecretString,
        ) -> Result<ConnectionState, MessagingProviderError> {
            let _ = (name, token);
            Ok(ConnectionState::Connected)
        }
        async fn list_all_instances(&self) -> Result<Vec<String>, MessagingProviderError> {
            Ok(vec!["fake-id-123".to_string()])
        }
    }

    #[async_trait]
    impl MessageSender for FakeMessagingProvider {
        async fn send_text(
            &self,
            name: &str,
            token: &SecretString,
            to: &str,
            text: &str,
            encaminhada: bool,
        ) -> Result<SendMessageResult, MessagingProviderError> {
            let _ = (name, token, to, text, encaminhada);
            Ok(SendMessageResult {
                message_id: "fake-msg-id".to_string(),
            })
        }
        async fn send_media(
            &self,
            name: &str,
            token: &SecretString,
            to: &str,
            media: MediaType,
            url: &str,
            caption: Option<&str>,
            file_name: Option<&str>,
            encaminhada: bool,
        ) -> Result<SendMessageResult, MessagingProviderError> {
            let _ = (name, token, to, media, url, caption, file_name, encaminhada);
            Ok(SendMessageResult {
                message_id: "fake-media-id".to_string(),
            })
        }
    }

    #[async_trait]
    impl infrastructure_messaging::QrPairing for FakeMessagingProvider {
        async fn get_qr_code(
            &self,
            name: &str,
            token: &SecretString,
        ) -> Result<String, MessagingProviderError> {
            let _ = (name, token);
            Ok("fake-qr".to_string())
        }
    }

    impl MessagingProvider for FakeMessagingProvider {
        fn descritor(&self) -> ChannelDescriptor {
            ChannelDescriptor {
                provider: "fake".into(),
                kind: infrastructure_messaging::ChannelKind::Whatsapp,
                nome: "Fake".into(),
                descricao: "provedor de teste".into(),
                estagio: infrastructure_messaging::Estagio::Estavel,
                connection_mode: infrastructure_messaging::ConnectionMode::QrPairing,
                endereco: EnderecoNoProvedor::Nome,
                config_schema: vec![],
                capacidades: vec![
                    Capacidade::Health,
                    Capacidade::Reconexao,
                    Capacidade::Desconectar,
                    Capacidade::RegistraWebhook,
                    Capacidade::EnvioTexto,
                    Capacidade::EnvioMidia,
                ],
                eventos_webhook: vec!["MESSAGE".into()],
            }
        }
        fn qr_pairing(&self) -> Option<&dyn infrastructure_messaging::QrPairing> {
            Some(self)
        }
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
                            let cmd = parte.to_uppercase();
                            if cmd.contains("PING") {
                                let _ = socket.write_all(b"+PONG\r\n").await;
                            } else if cmd.contains("GET") {
                                // Nil, como o Redis de verdade responde para
                                // chave ausente.
                                //
                                // Responder `+OK` a TUDO parecia inofensivo
                                // enquanto nada lia do Redis. Assim que o cache
                                // do QR passou a ler com GET, o falso devolveu
                                // a string "OK" e o handler a serviu como se
                                // fosse o código — o teste do QR quebrou
                                // exatamente aí, e quem mentia era o falso.
                                let _ = socket.write_all(b"$-1\r\n").await;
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

    async fn setup_test_env() -> (MockServer, AppState, tokio::task::JoinHandle<()>) {
        let wiremock_server = MockServer::start().await;

        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", "tcp://127.0.0.1:29292");
        std::env::set_var("SMARTCORE_DATA_POSTGRES_CODEC", "flatbuffers");

        let pg_server = Server::new(Endpoint::parse("tcp://127.0.0.1:29292").unwrap(), "flatbuffers")
            .route("CreateWhatsappInstanceRecord", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "id": 42 })).unwrap(),
                        ..env
                    }
                })
            })
            .route("GetWhatsappInstance", |env| {
                Box::pin(async move {
                    // Id 77 é uma conexão da Cloud API: endereçada pelo id
                    // externo (`instance_id` = phone_number_id), não pelo nome.
                    let pedido: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    let instancia = if pedido.get("id").and_then(|v| v.as_i64()) == Some(77) {
                        serde_json::json!({
                            "id": 77,
                            "name": "atendimento-meta",
                            "instance_id": "555000",
                            "api_key": "meta-token",
                            "provider": "meta_cloud"
                        })
                    } else {
                        serde_json::json!({
                            "id": 42,
                            "name": "instancia-test",
                            "api_key": "inst-key-123",
                            "provider": "evolution"
                        })
                    };
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&instancia).unwrap(),
                        ..env
                    }
                })
            })
            .route("GravarConfigDoCanal", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "status": "success" })).unwrap(),
                        ..env
                    }
                })
            })
            .route("AdminDeletarInstancia", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "status": "success" })).unwrap(),
                        ..env
                    }
                })
            })
            .route("AtualizarInstanciaProviderId", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "status": "success" })).unwrap(),
                        ..env
                    }
                })
            })
            .route("AtualizarEstadoInstancia", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "status": "success" })).unwrap(),
                        ..env
                    }
                })
            })
            .route("ListWhatsappInstances", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({
                            "instances": [
                                { "id": 42, "name": "inst-1", "api_key": "key-1", "tenant_id": "00000000-0000-0000-0000-000000000001", "provider": "evolution" }
                            ]
                        })).unwrap(),
                        ..env
                    }
                })
            })
            .route("AdminListAllConnectedInstances", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!([
                            { "id": 42, "name": "inst-1", "api_key": "key-1", "tenant_id": "00000000-0000-0000-0000-000000000001", "provider": "evolution" }
                        ])).unwrap(),
                        ..env
                    }
                })
            });

        let pg_handle = tokio::spawn(async move {
            let _ = pg_server.run().await;
        });

        tokio::time::sleep(tokio::time::Duration::from_millis(150)).await;

        let provider = EvolutionProvider::new(
            wiremock_server.uri(),
            SecretString::from("global-key".to_string()),
        );

        let registry = ProviderRegistry::builder()
            .register(std::sync::Arc::new(provider))
            .register(std::sync::Arc::new(FakeMessagingProvider))
            // A Cloud API responde no mesmo wiremock: os caminhos não colidem
            // com os da Evolution (`/{phone_number_id}/messages`).
            .register(std::sync::Arc::new(MetaCloudProvider::new(
                wiremock_server.uri(),
            )))
            .build();

        let redis_conn = fake_bus(29257).await;

        let state = AppState {
            registry,
            redis_conn,
            http_foto: reqwest::Client::new(),
        };

        (wiremock_server, state, pg_handle)
    }

    #[tokio::test]
    async fn test_handler_create_whatsapp_instance() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("POST"))
            .and(path("/instance/create"))
            .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
                "instance": {
                    "instanceName": "instancia-test",
                    "token": "token-123"
                }
            })))
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/instance/connect"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;

        Mock::given(method("PUT"))
            .and(path("/instance/instancia-test/advanced-settings"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;

        // Gateway sem nenhuma instância: o nome está livre.
        Mock::given(method("GET"))
            .and(path("/instance/all"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;

        let payload = serde_json::json!({
            "instance_name": "instancia-test",
            "provider": "evolution"
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "CreateWhatsappInstance".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_create_whatsapp_instance(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let res_payload: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(
            res_payload.get("status").unwrap().as_str().unwrap(),
            "success"
        );
        assert_eq!(res_payload.get("id").unwrap().as_i64().unwrap(), 42);

        pg_handle.abort();
    }

    /// Regressão: nome já existente no gateway compartilhado é recusado ANTES de
    /// criar. `expect(0)` no POST derruba o teste se a criação for chamada mesmo
    /// assim, o que sobrescreveria a instância de outro ambiente.
    #[tokio::test]
    async fn test_handler_create_whatsapp_instance_nome_repetido_recusa_sem_criar() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("GET"))
            .and(path("/instance/all"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                { "name": "instancia-test" }
            ])))
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/instance/create"))
            .respond_with(ResponseTemplate::new(201))
            .expect(0)
            .mount(&server)
            .await;

        let payload = serde_json::json!({
            "instance_name": "instancia-test",
            "provider": "evolution"
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "CreateWhatsappInstance".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_create_whatsapp_instance(state, env).await;
        assert_eq!(res.kind, MessageKind::Error as i32);

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_handler_delete_whatsapp_instance() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("DELETE"))
            .and(path("/instance/delete/instancia-test"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;

        let payload = serde_json::json!({
            "id": 42
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "DeleteWhatsappInstance".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_delete_whatsapp_instance(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let res_payload: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(
            res_payload.get("status").unwrap().as_str().unwrap(),
            "success"
        );

        pg_handle.abort();
    }

    #[tokio::test]
    /// O botão religa por `connect` e confere o desfecho.
    ///
    /// Antes ele chamava `/instance/reconnect`, que responde "no active
    /// session found" quando o socket já caiu — ou seja, falhava exatamente no
    /// caso em que alguém aperta o botão. A reconciliação periódica já usava
    /// `connect` pelo mesmo motivo, documentado lá.
    ///
    /// O mock **não** oferece `/instance/reconnect`: se o handler voltar a
    /// chamá-la, o wiremock não casa e o teste cai.
    async fn test_handler_reconnect_whatsapp_instance() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("POST"))
            .and(path("/instance/connect"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/instance/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "state": "open"
            })))
            .mount(&server)
            .await;

        let payload = serde_json::json!({
            "id": 42
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "ReconnectWhatsappInstance".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_reconnect_whatsapp_instance(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let res_payload: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(
            res_payload.get("status").unwrap().as_str().unwrap(),
            "success"
        );
        assert_eq!(
            res_payload.get("state").unwrap().as_str().unwrap(),
            "connected"
        );

        pg_handle.abort();
    }

    /// Aparelho desvinculado: a resposta precisa DIZER isso.
    ///
    /// O socket abre e a sessão é recusada — o provedor fica em `connecting`
    /// para sempre e nenhuma reconexão resolve; é QR na mão do usuário.
    ///
    /// O desfecho vai no corpo, e não como erro. Já foi erro por um momento,
    /// para não repetir o `status: success` fixo que a tela mostrava enquanto
    /// nada acontecia — mas o defeito era o "fixo", não o "success": virar
    /// erro tirou a tela do caminho que resolve (ela abre a caixa de
    /// pareamento no sucesso) e a deixou com uma mensagem sem saída.
    #[tokio::test]
    async fn reconectar_aparelho_desvinculado_sinaliza_pareamento() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("POST"))
            .and(path("/instance/connect"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/instance/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "state": "connecting"
            })))
            .mount(&server)
            .await;

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "ReconnectWhatsappInstance".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&serde_json::json!({ "id": 42 })).unwrap(),
            ..Default::default()
        };

        let res = handler_reconnect_whatsapp_instance(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let corpo: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(
            corpo.get("precisa_parear").and_then(|v| v.as_bool()),
            Some(true),
            "sem este sinal a tela não distingue 'voltou' de 'precisa de QR'"
        );
        assert_eq!(
            corpo.get("religada").and_then(|v| v.as_bool()),
            Some(false),
            "não religou, e dizer que sim é o defeito que veio antes"
        );

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_handler_get_whatsapp_instance_status() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("GET"))
            .and(path("/instance/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "state": "open"
            })))
            .mount(&server)
            .await;

        let payload = serde_json::json!({
            "id": 42
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "GetWhatsappInstanceStatus".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_get_whatsapp_instance_status(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let res_payload: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(
            res_payload.get("status").unwrap().as_str().unwrap(),
            "connected"
        );

        pg_handle.abort();
    }

    /// Só promete voltar sozinha a conexão que a reconciliação de fato religa.
    #[test]
    fn quem_recupera_a_conexao_fora_do_ar() {
        use ConnectionState::{Connected, Connecting, Disconnected, Unknown};
        for (estado, gravado, vinculado, esgotou, esperado) in [
            (Connected, Some("connected"), Some(true), false, None),
            (Unknown, Some("connected"), Some(true), false, None),
            // Sessão pareada voltando, com qualquer estado gravado.
            (
                Connecting,
                Some("connecting"),
                Some(true),
                false,
                Some("automatica"),
            ),
            (
                Disconnected,
                Some("connected"),
                Some(true),
                false,
                Some("automatica"),
            ),
            // Sem resposta sobre o aparelho, o banco desempata.
            (
                Disconnected,
                Some("connected"),
                None,
                false,
                Some("automatica"),
            ),
            (Connecting, None, None, false, Some("celular")),
            // Nunca pareada, encerrada pela pessoa ou demorando demais.
            (
                Connecting,
                Some("connected"),
                Some(false),
                false,
                Some("celular"),
            ),
            (
                Disconnected,
                Some("disconnected"),
                Some(true),
                false,
                Some("celular"),
            ),
            (
                Connecting,
                Some("connecting"),
                Some(true),
                true,
                Some("celular"),
            ),
        ] {
            assert_eq!(
                quem_recupera(&estado, gravado, vinculado, esgotou),
                esperado,
                "{estado:?} {gravado:?} {vinculado:?} {esgotou}"
            );
        }
    }

    #[test]
    fn religada_tem_prazo_e_sessao_encerrada_ja_nasce_fora_dele() {
        let agora = 1_800_000_000;
        assert!(!passou_do_limite(None, agora));
        assert!(!passou_do_limite(Some(agora - RELIGANDO_LIMITE_S), agora));
        assert!(passou_do_limite(
            Some(agora - RELIGANDO_LIMITE_S - 1),
            agora
        ));
        assert!(passou_do_limite(Some(RELIGANDO_ENCERRADA), agora));
    }

    /// Regressao dupla da tela de conexao do WhatsApp.
    ///
    /// A evolution-go responde o pareamento pendente como
    /// `{"Connected": true, "LoggedIn": false}` — socket de pe, sessao ainda
    /// nao autenticada, ou seja `Connecting`. A condicao do QR era
    /// `Disconnected || Unknown` e deixava justamente esse estado de fora: a
    /// tela ficava girando sem nunca receber o codigo. E o reply so trazia
    /// `status`, enquanto a fachada gRPC-Web le `connection_state` — o cliente
    /// recebia "unknown" para sempre e nao avancava nem depois de parear.
    #[tokio::test]
    async fn test_status_pendente_devolve_qr_e_as_duas_chaves() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("GET"))
            .and(path("/instance/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": { "Connected": true, "LoggedIn": false, "Name": "" },
                "message": "success"
            })))
            .mount(&server)
            .await;

        Mock::given(method("GET"))
            .and(path("/instance/qr"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {
                    "qrcode": "data:image/png;base64,iVBORw0KG",
                    "code": "https://wa.me/settings/linked_devices#2@abc"
                },
                "message": "success"
            })))
            .mount(&server)
            .await;

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "GetWhatsappInstanceStatus".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&serde_json::json!({ "id": 42 })).unwrap(),
            ..Default::default()
        };

        let res = handler_get_whatsapp_instance_status(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let corpo: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();

        assert_eq!(corpo["status"], "connecting");
        // A fachada gRPC-Web le esta chave; sem ela o cliente via "unknown".
        assert_eq!(corpo["connection_state"], "connecting");
        // E a IMAGEM, nao o link: a tela desenha com `Image.memory`.
        assert_eq!(corpo["qr_code"], "data:image/png;base64,iVBORw0KG");
        assert_eq!(corpo["recuperacao"], "celular");

        pg_handle.abort();
    }

    /// Abrir a tela com uma sessão pareada voltando não pode pedir QR: isso
    /// reiniciaria o cliente e derrubaria o WhatsApp que ia voltar sozinho.
    #[tokio::test]
    async fn status_de_sessao_pareada_voltando_nao_inicia_pareamento() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("GET"))
            .and(path("/instance/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": { "Connected": true, "LoggedIn": false, "Name": "" },
                "message": "success"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/instance/all"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{ "name": "instancia-test", "jid": "551100000000:1@s.whatsapp.net", "connected": false }]
            })))
            .mount(&server)
            .await;
        Mock::given(path("/instance/qr"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "GetWhatsappInstanceStatus".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&serde_json::json!({ "id": 42 })).unwrap(),
            ..Default::default()
        };

        let res = handler_get_whatsapp_instance_status(state.clone(), env).await;
        let corpo: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(corpo["connection_state"], "connecting");
        assert_eq!(corpo["recuperacao"], "automatica");
        assert!(corpo["qr_code"].is_null());

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_handler_send_whatsapp_message() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("POST"))
            .and(path("/send/text"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "key": {
                    "id": "msg-123"
                }
            })))
            .mount(&server)
            .await;

        let payload = serde_json::json!({
            "id": 42,
            "to_number": "5511999998888",
            "text": "Olá"
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "SendWhatsappMessage".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_send_whatsapp_message(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let res_payload: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(
            res_payload.get("status").unwrap().as_str().unwrap(),
            "success"
        );
        assert_eq!(
            res_payload.get("message_id").unwrap().as_str().unwrap(),
            "msg-123"
        );

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_handler_send_whatsapp_media() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("POST"))
            .and(path("/send/media"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "key": {
                    "id": "media-123"
                }
            })))
            .mount(&server)
            .await;

        let payload = serde_json::json!({
            "id": 42,
            "to_number": "5511999998888",
            "media_type": "image",
            "media_url": "http://media.url/image.png",
            "caption": "Foto"
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "SendWhatsappMedia".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_send_whatsapp_media(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let res_payload: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(
            res_payload.get("status").unwrap().as_str().unwrap(),
            "success"
        );
        assert_eq!(
            res_payload.get("message_id").unwrap().as_str().unwrap(),
            "media-123"
        );

        pg_handle.abort();
    }

    /// Id ilegível é recusado: antes virava "sem tenant" e valia para todos.
    #[tokio::test]
    async fn bulk_disconnect_recusa_tenant_ilegivel() {
        let (_server, state, pg_handle) = setup_test_env().await;
        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "AdminBulkDisconnectInstances".to_string(),
            auth_scopes: vec!["operacional:admin".to_string()],
            payload: serde_json::to_vec(&serde_json::json!({ "tenant_id": "nao-e-uuid" })).unwrap(),
            ..Default::default()
        };

        let res = handler_admin_bulk_disconnect(state, env).await;

        assert_eq!(res.kind, MessageKind::Error as i32);
        assert_eq!(res.error.unwrap().code, "VALIDATION_FAILED");

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_handler_admin_bulk_disconnect() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("DELETE"))
            .and(path("/instance/logout"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;

        let payload = serde_json::json!({
            "tenant_id": "00000000-0000-0000-0000-000000000001"
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "AdminBulkDisconnectInstances".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            auth_scopes: vec!["operacional:admin".to_string()],
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_admin_bulk_disconnect(state, env).await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let res_payload: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(res_payload.get("count").unwrap().as_i64().unwrap(), 1);

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_lsp_unsupported_error() {
        // Testa a resolução de provedor fake e retorno do erro Unsupported (LSP)
        let (_, _state, pg_handle) = setup_test_env().await;

        // O GetWhatsappInstance mockado retorna "provider": "evolution", mas se for um RPC de reações
        // que tenta usar o fake, mudamos o banco no mock do pg_server?
        // Sim, o pg_server de GetWhatsappInstance retorna "provider": "evolution".
        // Para simular o "fake", podemos fazer o gRPC de GetWhatsappInstance do flatbuffers retornar "fake".
        // No pg_server, o GetWhatsappInstance é hardcoded "evolution".
        // Mas podemos testar diretamente chamando handler_send_whatsapp_reaction em que a instância no banco está mockada.
        // Espera, para simular o GetWhatsappInstance retornando "fake", teríamos que mudar o gRPC mockado do flatbuffers.
        // Para simplificar, vamos criar outro gRPC mock para o banco? Não, não precisa de pg_server completo,
        // nos testes unitários podemos testar diretamente o comportamento de Unsupported resolvendo e chamando!
        // De qualquer forma, no data_postgres mockado que roda na 29292, podemos colocar "provider": "fake" para este teste!
        // No entanto, para não mudar o mock global pg_server, nos testes de integração podemos fazer:
        let pg_server_fake = Server::new(
            Endpoint::parse("tcp://127.0.0.1:29293").unwrap(),
            "flatbuffers",
        )
        .route("GetWhatsappInstance", |_env| {
            Box::pin(async move {
                Envelope {
                    kind: MessageKind::Reply as i32,
                    payload: serde_json::to_vec(&serde_json::json!({
                        "id": 42,
                        "name": "inst-fake",
                        "api_key": "inst-key-123",
                        "provider": "fake"
                    }))
                    .unwrap(),
                    .._env
                }
            })
        });

        let pg_handle_fake = tokio::spawn(async move {
            let _ = pg_server_fake.run().await;
        });
        tokio::time::sleep(tokio::time::Duration::from_millis(150)).await;

        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", "tcp://127.0.0.1:29293");

        let redis_conn = fake_bus(29258).await;
        let registry = ProviderRegistry::builder()
            .register(std::sync::Arc::new(FakeMessagingProvider))
            .build();

        let state_fake = AppState {
            registry,
            redis_conn,
            http_foto: reqwest::Client::new(),
        };

        let payload = serde_json::json!({
            "id": 42,
            "chat": "5511999998888",
            "message_id": "msg-123",
            "emoji": "❤️",
            "from_me": false
        });

        let env = Envelope {
            kind: MessageKind::Request as i32,
            method: "SendWhatsappReaction".to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        };

        let res = handler_send_whatsapp_reaction(state_fake, env).await;
        assert_eq!(res.kind, MessageKind::Error as i32);
        let err = res.error.unwrap();
        // Mensagem canônica do MessagingProviderError::Unsupported (LSP)
        assert!(
            err.message.contains("não suportada pelo provedor")
                && err.message.contains("reactions")
        );

        pg_handle_fake.abort();
        pg_handle.abort();
    }

    /// C4 (08/12): recusa antes do download por `file_length` do pedido ou pelo
    /// `fileLength` da mensagem; número, string, ausente e limite exato.
    #[test]
    fn excede_limite_declarado_recusa_antes_do_download() {
        fn recusa(p: &serde_json::Value, m: &serde_json::Value) -> Option<u64> {
            excede_limite_declarado(p, m, 1000)
        }
        let msg_sem = serde_json::json!({ "videoMessage": { "mimetype": "video/mp4" } });
        let msg_grande = serde_json::json!({ "videoMessage": { "fileLength": "1001" } });
        // `file_length` do pedido, como número e como string.
        let pedido_num = serde_json::json!({ "id": 1, "file_length": 1001 });
        let pedido_str = serde_json::json!({ "id": 1, "file_length": "1001" });
        assert_eq!(recusa(&pedido_num, &msg_sem), Some(1001));
        assert_eq!(recusa(&pedido_str, &msg_sem), Some(1001));
        // Limite exato passa.
        let exato = serde_json::json!({ "id": 1, "file_length": 1000 });
        assert_eq!(recusa(&exato, &msg_grande), None);
        // Pedido antigo (sem o campo) ou `null`: vale o `fileLength` da mensagem.
        let antigo = serde_json::json!({ "id": 1 });
        let nulo = serde_json::json!({ "id": 1, "file_length": null });
        assert_eq!(recusa(&antigo, &msg_grande), Some(1001));
        assert_eq!(recusa(&nulo, &msg_grande), Some(1001));
        // Nada declarado: segue para o download (checagem pós-download vale).
        assert_eq!(recusa(&antigo, &msg_sem), None);
    }

    #[test]
    fn bytes_estimados_base64_aproxima_tres_quartos() {
        // 100 chars base64 ≈ 75 bytes decodificados.
        assert_eq!(bytes_estimados_base64(100), 75);
        assert_eq!(bytes_estimados_base64(0), 0);
        // Comprimento gigante não estoura (saturating_mul).
        assert!(bytes_estimados_base64(usize::MAX) > 0);
    }

    #[test]
    fn limite_midia_bytes_usa_default_e_override() {
        std::env::remove_var("SMARTCORE_MEDIA_MAX_BYTES");
        assert_eq!(limite_midia_bytes(), 20 * 1024 * 1024);

        std::env::set_var("SMARTCORE_MEDIA_MAX_BYTES", "1048576");
        assert_eq!(limite_midia_bytes(), 1_048_576);

        // Valor inválido cai no default.
        std::env::set_var("SMARTCORE_MEDIA_MAX_BYTES", "nao-numero");
        assert_eq!(limite_midia_bytes(), 20 * 1024 * 1024);
        std::env::remove_var("SMARTCORE_MEDIA_MAX_BYTES");
    }

    // ------------------------------------------------- canais e roteamento

    fn pedido(metodo: &str, corpo: serde_json::Value) -> Envelope {
        Envelope {
            kind: MessageKind::Request as i32,
            method: metodo.to_string(),
            tenant_id: "00000000-0000-0000-0000-000000000001".to_string(),
            payload: serde_json::to_vec(&corpo).unwrap(),
            ..Default::default()
        }
    }

    #[test]
    fn habilitados_ausente_e_so_a_evolution() {
        assert_eq!(lista_de_habilitados(None), vec!["evolution"]);
        assert_eq!(lista_de_habilitados(Some("  ")), vec!["evolution"]);
        assert_eq!(
            lista_de_habilitados(Some("Evolution, meta_cloud ,")),
            vec!["evolution", "meta_cloud"]
        );
    }

    #[tokio::test]
    async fn catalogo_lista_provedores_com_descritor_e_habilitacao() {
        let (_server, state, pg_handle) = setup_test_env().await;
        std::env::remove_var("SMARTCORE_CANAIS_HABILITADOS");

        let res = handler_list_channel_providers(
            state,
            pedido("ListChannelProviders", serde_json::json!({})),
        )
        .await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let corpo: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        let provedores = corpo["provedores"].as_array().unwrap();
        let achar = |id: &str| {
            provedores
                .iter()
                .find(|p| p["provider"] == id)
                .unwrap_or_else(|| panic!("{id} fora do catálogo"))
                .clone()
        };

        let evo = achar("evolution");
        assert_eq!(evo["habilitado"], true);
        assert_eq!(evo["connection_mode"], "qr_pairing");

        // Experimental e fora da lista do ambiente: aparece, mas desabilitado.
        let meta = achar("meta_cloud");
        assert_eq!(meta["habilitado"], false);
        assert_eq!(meta["connection_mode"], "token");
        assert!(meta["config_schema"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["chave"] == "access_token" && c["tipo"] == "segredo"));

        // Planejado: sem adaptador, nunca habilitado.
        let web = achar("webchat");
        assert_eq!(web["habilitado"], false);
        assert_eq!(web["estagio"], "planejado");

        pg_handle.abort();
    }

    /// Roteamento do ENVIO pelo provedor gravado na conexão: a instância 77 é
    /// da Cloud API, então o texto sai pelo Graph (`/{phone_number_id}/messages`
    /// com o token dela) e nunca pela Evolution.
    #[tokio::test]
    async fn envio_segue_o_provedor_da_conexao() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("POST"))
            .and(path("/555000/messages"))
            .and(wiremock::matchers::header(
                "authorization",
                "Bearer meta-token",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "messages": [{ "id": "wamid.ROTA" }]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/send/text"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;

        let res = handler_send_whatsapp_message(
            state,
            pedido(
                "SendWhatsappMessage",
                serde_json::json!({ "id": 77, "to_number": "5588999990000", "text": "oi" }),
            ),
        )
        .await;
        assert_eq!(res.kind, MessageKind::Reply as i32, "{:?}", res.error);
        let corpo: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(corpo["message_id"], "wamid.ROTA");

        pg_handle.abort();
    }

    /// Conexão sem QR: o status confere a saúde e NÃO entra no ciclo de
    /// pareamento (nenhum `/instance/connect` nem `/instance/qr`).
    /// B1 (plano 44) — a agenda chega filtrada (B-D2) e a Cloud API recusa.
    #[tokio::test]
    async fn agenda_da_conexao_filtrada_e_contada() {
        let (server, state, pg_handle) = setup_test_env().await;
        Mock::given(method("GET"))
            .and(path("/user/contacts"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [
                    { "Jid": "5500000000001@s.whatsapp.net", "FullName": "Ana", "PushName": "A" },
                    { "Jid": "5500000000002@s.whatsapp.net", "FullName": "", "PushName": "Perfil" },
                    { "Jid": "100000000000001@lid", "FirstName": "Bia" },
                    { "Jid": "120363000000000001@g.us", "FullName": "Grupo" }
                ]
            })))
            .mount(&server)
            .await;

        let lista = handler_listar_agenda_da_conexao(
            state.clone(),
            pedido("ListarAgendaDaConexao", serde_json::json!({ "id": 42 })),
        )
        .await;
        assert_eq!(lista.kind, MessageKind::Reply as i32);
        let corpo: serde_json::Value = serde_json::from_slice(&lista.payload).unwrap();
        assert_eq!(
            corpo["itens"],
            serde_json::json!([{ "telefone": "5500000000001", "nome": "Ana" }])
        );
        assert_eq!(corpo["descartados"]["so_nome_de_perfil"], 1);
        assert_eq!(corpo["descartados"]["sem_telefone"], 1);
        assert_eq!(corpo["descartados"]["grupos_e_outros"], 1);

        let contagem = handler_contar_agenda_da_conexao(
            state.clone(),
            pedido("ContarAgendaDaConexao", serde_json::json!({ "id": 42 })),
        )
        .await;
        let corpo: serde_json::Value = serde_json::from_slice(&contagem.payload).unwrap();
        assert_eq!(corpo["com_nome_da_agenda"], 1);
        assert_eq!(corpo["total"], 4);
        assert!(corpo.get("itens").is_none());

        // Conexão da Cloud API (id 77): sem agenda.
        let meta = handler_contar_agenda_da_conexao(
            state,
            pedido("ContarAgendaDaConexao", serde_json::json!({ "id": 77 })),
        )
        .await;
        assert_eq!(meta.kind, MessageKind::Error as i32);

        pg_handle.abort();
    }

    #[tokio::test]
    async fn status_de_conexao_por_token_nao_pede_qr() {
        let (server, state, pg_handle) = setup_test_env().await;

        Mock::given(method("GET"))
            .and(path("/555000"))
            .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({})))
            .mount(&server)
            .await;
        for rota in ["/instance/connect", "/instance/qr"] {
            Mock::given(path(rota))
                .respond_with(ResponseTemplate::new(200))
                .expect(0)
                .mount(&server)
                .await;
        }

        let res = handler_get_whatsapp_instance_status(
            state,
            pedido("GetWhatsappInstanceStatus", serde_json::json!({ "id": 77 })),
        )
        .await;
        assert_eq!(res.kind, MessageKind::Reply as i32);
        let corpo: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(corpo["connection_state"], "disconnected");
        assert!(corpo["qr_code"].is_null());

        pg_handle.abort();
    }

    #[tokio::test]
    async fn fluxo_de_qr_recusa_provedor_sem_qr() {
        let (server, state, pg_handle) = setup_test_env().await;
        std::env::set_var("SMARTCORE_CANAIS_HABILITADOS", "evolution,meta_cloud");
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;

        let res = handler_create_whatsapp_instance(
            state,
            pedido(
                "CreateWhatsappInstance",
                serde_json::json!({ "instance_name": "x", "provider": "meta_cloud" }),
            ),
        )
        .await;
        std::env::remove_var("SMARTCORE_CANAIS_HABILITADOS");
        assert_eq!(res.kind, MessageKind::Error as i32);
        assert!(res.error.unwrap().message.contains("QR"));

        pg_handle.abort();
    }

    #[tokio::test]
    async fn conectar_por_credenciais_recusa_provedor_desabilitado() {
        let (server, state, pg_handle) = setup_test_env().await;
        std::env::remove_var("SMARTCORE_CANAIS_HABILITADOS");
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;

        let res = handler_connect_channel(
            state,
            pedido(
                "ConnectChannel",
                serde_json::json!({
                    "provider": "meta_cloud",
                    "instance_name": "atendimento",
                    "campos": [
                        { "chave": "phone_number_id", "valor": "555000" },
                        { "chave": "access_token", "valor": "tok" }
                    ]
                }),
            ),
        )
        .await;
        assert_eq!(res.kind, MessageKind::Error as i32);

        pg_handle.abort();
    }

    #[tokio::test]
    async fn conectar_por_credenciais_valida_e_grava_o_id_externo() {
        let (server, state, pg_handle) = setup_test_env().await;
        std::env::set_var("SMARTCORE_CANAIS_HABILITADOS", "evolution,meta_cloud");

        Mock::given(method("GET"))
            .and(path("/555000"))
            .and(wiremock::matchers::header("authorization", "Bearer tok"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "display_phone_number": "+55 88 98106-1874",
                "verified_name": "Loja"
            })))
            .expect(1)
            .mount(&server)
            .await;

        let res = handler_connect_channel(
            state,
            pedido(
                "ConnectChannel",
                serde_json::json!({
                    "provider": "meta_cloud",
                    "instance_name": "atendimento",
                    "campos": [
                        { "chave": "phone_number_id", "valor": "555000" },
                        { "chave": "access_token", "valor": "tok" },
                        // Chave fora do formulário declarado: descartada.
                        { "chave": "inventada", "valor": "x" }
                    ]
                }),
            ),
        )
        .await;
        std::env::remove_var("SMARTCORE_CANAIS_HABILITADOS");
        assert_eq!(res.kind, MessageKind::Reply as i32, "{:?}", res.error);
        let corpo: serde_json::Value = serde_json::from_slice(&res.payload).unwrap();
        assert_eq!(corpo["id"], 42);
        assert_eq!(corpo["provider"], "meta_cloud");
        assert_eq!(corpo["phone_number"], "5588981061874");
        assert_eq!(corpo["connection_state"], "connected");

        pg_handle.abort();
    }

    /// Sessão da Cloud API não existe: religar e desconectar respondem erro
    /// claro, sem chamar provedor nenhum.
    #[tokio::test]
    async fn religar_e_desconectar_conexao_sem_sessao_dao_erro_claro() {
        let (server, state, pg_handle) = setup_test_env().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;

        let res = handler_reconnect_whatsapp_instance(
            state.clone(),
            pedido("ReconnectWhatsappInstance", serde_json::json!({ "id": 77 })),
        )
        .await;
        assert_eq!(res.kind, MessageKind::Error as i32);
        assert!(res.error.unwrap().message.contains("religar"));

        let res = handler_disconnect_whatsapp_instance(
            state,
            pedido(
                "DisconnectWhatsappInstance",
                serde_json::json!({ "id": 77 }),
            ),
        )
        .await;
        assert_eq!(res.kind, MessageKind::Error as i32);

        pg_handle.abort();
    }
}
