//! Publicação do `RuntimeConfig` consolidado no Redis, para consumo do `ia_engine`.
//!
//! Contrato definido em `doc_dev/modelagem_dados/gerenciamento_configuracoes_ia.md`
//! (seção 3.1): o Rust é o único que lê o Postgres e resolve a cascata
//! `TenantConfig > CoreSettings`; o resultado vai para `tenant:config:<uuid>` em
//! JSON, e uma notificação em `tenant:config:invalidate` manda o Python descartar
//! a cópia em RAM. Assim o payload gRPC por mensagem de WhatsApp carrega só o
//! `tenant_id` — nem chave de API nem prompt trafegam a cada interação.

use std::collections::HashMap;

use infrastructure_postgres::RuntimeConfig;
use redis::aio::ConnectionManager;
use secrecy::ExposeSecret;
use serde::Serialize;
use uuid::Uuid;

/// Espelho serializável do `RuntimeConfig`.
///
/// Existe separado de propósito: o `RuntimeConfig` guarda as chaves em
/// `SecretString` justamente para NÃO ser serializado por acidente (`Debug` sai
/// como `[REDACTED]`). Aqui a exposição é explícita, num tipo cujo único uso é
/// esta publicação — quem ler o código vê onde o segredo sai do cofre.
///
/// Os nomes dos campos são contrato com o `RuntimeConfig` pydantic do
/// `ia_engine`; renomear qualquer um quebra o cliente Python.
#[derive(Serialize)]
pub struct RuntimeConfigDto {
    pub tenant_id: String,
    // Prompts de IA
    pub dados_empresa: String,
    pub persona_bot: String,
    pub bot_agent_name: String,
    // Mensagens automáticas
    pub msg_fallback: String,
    pub msg_sem_info: String,
    pub msg_transferencia: String,
    /// N8.5/E3. O `ia_engine` não usa este campo (a pesquisa é decisão do
    /// servidor), mas ele viaja no mesmo JSON porque é o **worker** quem lê a
    /// chave `tenant:config:<uuid>` para montar o texto do pedido de avaliação.
    pub msg_pesquisa_satisfacao: String,
    pub pesquisa_satisfacao_ativa: bool,
    // LLM
    pub llm_class: String,
    pub model: String,
    pub llm_temperature: f64,
    // Transcrição de áudio
    pub transcription_provider: String,
    pub transcription_model: String,
    pub transcription_enabled: bool,
    /// B9 (N10 E1) — lidos pelo **worker**, que decide chamar o `Analyse`.
    pub analise_previa_habilitada: bool,
    pub entity_types: Vec<String>,
    // Visão computacional
    pub vision_provider: String,
    pub vision_model: String,
    // Embeddings e RAG
    pub embeddings_class: String,
    pub embeddings_model: String,
    pub chunk_size: i32,
    pub chunk_overlap: i32,
    // Thresholds
    pub similarity_threshold: f64,
    pub vector_distance_threshold: f64,
    /// B4 — lido pelo `ia_engine` (veto). `null` = desligado.
    pub confianca_minima_transferencia: Option<f64>,
    /// B4 — lido pelo **worker**, para registrar a decisão de cada resposta.
    pub confianca_minima_automatica: f64,
    // Chaves de API já decifradas (ver nota de segurança no módulo)
    pub openai_api_key: String,
    pub groq_api_key: String,
    pub google_api_key: String,
    /// Reserva da transcrição (vazia = desligada). Lida pelos motores de IA.
    pub openai_fallback_api_key: String,
    /// Chave da plataforma na Maritaca (vazia = provedor inativo).
    pub maritaca_api_key: String,
    /// Reserva do texto (vazias = sem reserva). Lidas pelos motores de IA.
    pub llm_reserva_class: String,
    pub llm_reserva_model: String,
    pub vision_reserva_provider: String,
    pub vision_reserva_model: String,
    pub transcricao_reserva_provider: String,
    pub transcricao_reserva_model: String,
    /// Prompts de sistema resolvidos pela mesma cascata (tenant > global).
    /// Chave ausente => o `ia_engine` usa o default versionado no código dele.
    pub prompts: HashMap<String, String>,
    // --- Motor Jev (plano ia-engine-jev) ---
    /// Chave da plataforma (CoreSetting `TYPESAFE_API_KEY`), decifrada.
    pub typesafe_api_key: String,
    pub jev_modelo: String,
    /// Lido pelo **worker**, que escolhe o motor de cada mensagem.
    pub motor_analise: String,
    pub entity_descricoes: HashMap<String, String>,
    pub jev_config: serde_json::Value,
    pub transferencia_sinais: serde_json::Value,
    pub transferencia_fluxo_padrao_id: Option<i32>,
    pub regras_transferencia: Vec<serde_json::Value>,
    // --- Sugestão de escrita (plano 46): provedor e modelo já resolvidos ---
    pub sugestao_escrita_modo: String,
    pub sugestao_escrita_llm_class: String,
    pub sugestao_escrita_model: String,
}

impl From<&RuntimeConfig> for RuntimeConfigDto {
    fn from(cfg: &RuntimeConfig) -> Self {
        Self {
            tenant_id: cfg.tenant_id.to_string(),
            dados_empresa: cfg.dados_empresa.clone(),
            persona_bot: cfg.persona_bot.clone(),
            bot_agent_name: cfg.bot_agent_name.clone(),
            msg_fallback: cfg.msg_fallback.clone(),
            msg_sem_info: cfg.msg_sem_info.clone(),
            msg_transferencia: cfg.msg_transferencia.clone(),
            msg_pesquisa_satisfacao: cfg.msg_pesquisa_satisfacao.clone(),
            pesquisa_satisfacao_ativa: cfg.pesquisa_satisfacao_ativa,
            llm_class: cfg.llm_class.clone(),
            model: cfg.model.clone(),
            llm_temperature: cfg.llm_temperature,
            transcription_provider: cfg.transcription_provider.clone(),
            transcription_model: cfg.transcription_model.clone(),
            transcription_enabled: cfg.transcription_enabled,
            analise_previa_habilitada: cfg.analise_previa_habilitada,
            entity_types: cfg.entity_types.clone(),
            vision_provider: cfg.vision_provider.clone(),
            vision_model: cfg.vision_model.clone(),
            embeddings_class: cfg.embeddings_class.clone(),
            embeddings_model: cfg.embeddings_model.clone(),
            chunk_size: cfg.chunk_size,
            chunk_overlap: cfg.chunk_overlap,
            similarity_threshold: cfg.similarity_threshold,
            vector_distance_threshold: cfg.vector_distance_threshold,
            confianca_minima_transferencia: cfg.confianca_minima_transferencia,
            confianca_minima_automatica: cfg.confianca_minima_automatica,
            openai_api_key: cfg.openai_api_key.expose_secret().to_string(),
            groq_api_key: cfg.groq_api_key.expose_secret().to_string(),
            google_api_key: cfg.google_api_key.expose_secret().to_string(),
            openai_fallback_api_key: cfg.openai_fallback_api_key.expose_secret().to_string(),
            maritaca_api_key: cfg.maritaca_api_key.expose_secret().to_string(),
            llm_reserva_class: cfg.llm_reserva_class.clone(),
            llm_reserva_model: cfg.llm_reserva_model.clone(),
            vision_reserva_provider: cfg.vision_reserva_provider.clone(),
            vision_reserva_model: cfg.vision_reserva_model.clone(),
            transcricao_reserva_provider: cfg.transcricao_reserva_provider.clone(),
            transcricao_reserva_model: cfg.transcricao_reserva_model.clone(),
            prompts: cfg.prompts.clone(),
            typesafe_api_key: cfg.typesafe_api_key.expose_secret().to_string(),
            jev_modelo: cfg.jev_modelo.clone(),
            motor_analise: cfg.motor_analise.clone(),
            entity_descricoes: cfg.entity_descricoes.clone(),
            jev_config: cfg.jev_config.clone(),
            transferencia_sinais: cfg.transferencia_sinais.clone(),
            transferencia_fluxo_padrao_id: cfg.transferencia_fluxo_padrao_id,
            regras_transferencia: cfg.regras_transferencia.clone(),
            sugestao_escrita_modo: cfg.sugestao_escrita.modo.as_str().to_string(),
            sugestao_escrita_llm_class: cfg.sugestao_escrita.llm_class.clone(),
            sugestao_escrita_model: cfg.sugestao_escrita.model.clone(),
        }
    }
}

/// Grava a config do tenant no Redis e avisa o `ia_engine`.
///
/// Melhor-esforço, igual ao `publicar_invalidacao_cache`: uma falha do Redis não
/// pode derrubar a escrita de config que já foi commitada no Postgres. O
/// `ia_engine` degrada com erro explícito quando não encontra a chave, e o
/// pre-warm do próximo boot reconcilia.
pub async fn publicar_config_tenant(conn: &ConnectionManager, cfg: &RuntimeConfig) {
    let dto = RuntimeConfigDto::from(cfg);
    let json = match serde_json::to_string(&dto) {
        Ok(j) => j,
        Err(e) => {
            // Sem `{:?}` do dto: ele carrega as chaves de API decifradas.
            tracing::error!(
                tenant_id = %cfg.tenant_id,
                "Falha ao serializar RuntimeConfig para o Redis: {e}"
            );
            return;
        }
    };

    let mut conn = conn.clone();
    let chave = infrastructure_redis::chave_config_tenant(cfg.tenant_id);
    // Sem TTL: a config só muda com uma escrita (que republica), e um tenant sem
    // alteração não pode perder a config depois de um dia.
    let set: Result<(), redis::RedisError> =
        redis::AsyncCommands::set(&mut conn, &chave, json).await;
    if let Err(e) = set {
        tracing::warn!(tenant_id = %cfg.tenant_id, "Falha ao gravar config no Redis: {e}");
        return;
    }

    // Só notifica depois de gravar: o Python descarta a cópia em RAM e relê a
    // chave — na ordem inversa ele releria o valor velho e voltaria ao estado
    // anterior até a próxima invalidação.
    let publish: Result<(), redis::RedisError> = redis::AsyncCommands::publish(
        &mut conn,
        infrastructure_redis::CANAL_CONFIG_INVALIDATE,
        cfg.tenant_id.to_string(),
    )
    .await;
    if let Err(e) = publish {
        tracing::warn!(tenant_id = %cfg.tenant_id, "Falha ao notificar invalidação de config: {e}");
    }
}

/// Resolve e publica a config de todos os tenants ativos (pre-warm do boot,
/// seção 3.4 do documento): sem isto, a primeira mensagem de cada tenant depois
/// de um deploy encontra o Redis vazio e falha até alguém salvar config no painel.
///
/// **Exige o `admin_pool`.** Listar todos os tenants é uma consulta
/// *cross-tenant*, e `tenants_tenant` tem RLS com `FORCE`: no pool de runtime
/// (`NOBYPASSRLS`, sem `app.current_tenant` definido) a política fail-closed
/// devolve ZERO linhas — sem erro. O pre-warm pareceria funcionar e nunca
/// publicaria nada. Sem `DATABASE_ADMIN_URL` configurada, avisa alto em vez de
/// reportar sucesso vazio.
pub async fn prewarm_configs(
    admin_pool: Option<&sqlx::PgPool>,
    cache: &infrastructure_postgres::TenantConfigCache,
    conn: &ConnectionManager,
) -> anyhow::Result<usize> {
    let Some(pool) = admin_pool else {
        tracing::error!(
            "Pre-warm de config ignorado: sem DATABASE_ADMIN_URL (o pool de runtime \
             não enxerga a lista de tenants por causa do RLS). A config de cada tenant \
             só será publicada quando alguém salvar algo no painel."
        );
        return Ok(0);
    };

    let ids: Vec<Uuid> = sqlx::query_scalar!("SELECT id FROM tenants_tenant WHERE active = TRUE")
        .fetch_all(pool)
        .await?;

    let mut publicados = 0usize;
    for tenant_id in ids {
        match cache.get_config(tenant_id).await {
            Ok(cfg) => {
                publicar_config_tenant(conn, &cfg).await;
                publicados += 1;
            }
            // Um tenant com config irrecuperável (ex.: chave que não decifra) não
            // pode impedir o pre-warm dos demais.
            Err(e) => tracing::warn!(
                tenant_id = %tenant_id,
                "Pre-warm ignorou tenant com config irresolvível: {e}"
            ),
        }
    }
    Ok(publicados)
}
