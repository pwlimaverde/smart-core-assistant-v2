use rust_decimal::prelude::ToPrimitive;
use secrecy::SecretString;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    config_cache::RuntimeConfig, crypto::CipherManager, errors::DbError, tenants::settings,
};

/// Linha bruta do banco para tenants_tenantconfig (todos os campos nullable).
#[derive(Debug, sqlx::FromRow)]
struct TenantConfigRow {
    dados_empresa: Option<String>,
    persona_bot: Option<String>,
    bot_agent_name: Option<String>,
    msg_fallback: Option<String>,
    msg_sem_info: Option<String>,
    msg_transferencia: Option<String>,
    msg_pesquisa_satisfacao: Option<String>,
    pesquisa_satisfacao_ativa: Option<bool>,
    llm_class: Option<String>,
    model: Option<String>,
    llm_temperature: Option<rust_decimal::Decimal>,
    transcription_provider: Option<String>,
    transcription_model: Option<String>,
    transcription_enabled: Option<bool>,
    vision_provider: Option<String>,
    vision_model: Option<String>,
    embeddings_class: Option<String>,
    embeddings_model: Option<String>,
    chunk_size: Option<i32>,
    chunk_overlap: Option<i32>,
    similarity_threshold: Option<rust_decimal::Decimal>,
    vector_distance_threshold: Option<rust_decimal::Decimal>,
    api_keys: serde_json::Value,
    prompts: serde_json::Value,
}

/// Confiança a partir da qual a IA responde sem revisão, quando nem o tenant
/// nem o CoreSetting dizem outra coisa. É o mesmo 0.8 que o C1 usava fixo.
pub const CONFIANCA_MINIMA_AUTOMATICA_PADRAO: f64 = 0.8;

/// Prefixo das CoreSettings que carregam prompt de sistema. Só estas entram no
/// `RuntimeConfig.prompts` — o resto das settings globais não tem por que
/// trafegar até o `ia_engine`.
const PREFIXO_PROMPT: &str = "PROMPT_";

/// Resolve os prompts pela cascata: global (`PROMPT_*` do CoreSettings) por
/// baixo, override do tenant (`tenants_tenantconfig.prompts`) por cima.
///
/// Valor vazio dos dois lados é OMITIDO em vez de virar string vazia: as linhas
/// são semeadas vazias pela migration 0026 (o texto canônico dos prompts é o do
/// código), e mandar `""` ao `ia_engine` apagaria o prompt em vez de deixá-lo
/// cair no default.
fn resolver_prompts(
    core: &std::collections::HashMap<String, String>,
    prompts_tenant: &serde_json::Value,
) -> std::collections::HashMap<String, String> {
    let mut resolvidos: std::collections::HashMap<String, String> = core
        .iter()
        .filter(|(k, v)| k.starts_with(PREFIXO_PROMPT) && !v.trim().is_empty())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    if let Some(obj) = prompts_tenant.as_object() {
        for (chave, valor) in obj {
            // Só string: um JSON com número/objeto aqui é config malformada e
            // não deve sobrescrever silenciosamente o global com lixo.
            if let Some(texto) = valor.as_str() {
                if !texto.trim().is_empty() {
                    resolvidos.insert(chave.to_uppercase(), texto.to_string());
                }
            }
        }
    }
    resolvidos
}

/// Resolve o RuntimeConfig aplicando a cascata Tenant > CoreSettings.
/// Chamado por TenantConfigCache em cache miss.
#[tracing::instrument(skip(pool, cipher), fields(tenant_id = %tenant_id), err)]
pub async fn resolve_runtime_config(
    pool: &PgPool,
    cipher: &CipherManager,
    tenant_id: Uuid,
) -> Result<RuntimeConfig, DbError> {
    // 1. Carrega todas as CoreSettings globais (tabela sem RLS — leitura direta no pool)
    let core = settings::load_all_settings(pool, cipher).await?;

    // 2. Carrega o TenantConfig sob contexto RLS do tenant.
    // tenants_tenantconfig tem RLS: sem configurar app.current_tenant, a política
    // fail-closed bloqueia a leitura (a role de runtime é NOBYPASSRLS). Por isso a
    // consulta roda numa transação que define o tenant via set_config.
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('app.current_tenant', $1, true)")
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await?;

    let tc = sqlx::query_as!(
        TenantConfigRow,
        r#"SELECT dados_empresa, persona_bot, bot_agent_name,
                  msg_fallback, msg_sem_info, msg_transferencia,
                  msg_pesquisa_satisfacao, pesquisa_satisfacao_ativa,
                  llm_class, model, llm_temperature,
                  transcription_provider, transcription_model, transcription_enabled,
                  vision_provider, vision_model,
                  embeddings_class, embeddings_model,
                  chunk_size, chunk_overlap,
                  similarity_threshold, vector_distance_threshold,
                  api_keys, prompts
           FROM tenants_tenantconfig
           WHERE tenant_id = $1"#,
        tenant_id
    )
    .fetch_optional(&mut *tx)
    .await?;

    // B4 — lidas à parte, com query de tempo de execução: o SELECT acima é
    // `query_as!`, e acrescentar colunas nele exigiria regenerar o cache
    // offline do sqlx por duas colunas.
    // B9 (N10 E1) — pelo mesmo motivo das colunas do B4: query de tempo de
    // execução, sem regenerar o cache offline do sqlx.
    let analise: Option<(Option<bool>, serde_json::Value)> = sqlx::query_as(
        "SELECT analise_previa_habilitada, entity_types \
         FROM tenants_tenantconfig WHERE tenant_id = $1",
    )
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await?;

    let confianca: Option<(Option<rust_decimal::Decimal>, Option<rust_decimal::Decimal>)> =
        sqlx::query_as(
            "SELECT confianca_minima_transferencia, confianca_minima_automatica \
             FROM tenants_tenantconfig WHERE tenant_id = $1",
        )
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await?;

    // Plano ia-engine-jev — colunas do motor Jev e as regras ativas de
    // transferência. Query de tempo de execução pelo mesmo motivo do B4.
    let jev: Option<JevTenantRow> = sqlx::query_as(
        "SELECT motor_analise, jev_modelo, jev_config, transferencia_sinais, \
                transferencia_fluxo_padrao_id \
         FROM tenants_tenantconfig WHERE tenant_id = $1",
    )
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await?;
    let regras_transferencia = regras_ativas(&mut tx, tenant_id).await?;

    // Plano 46 — query de tempo de execução pelo mesmo motivo do B4.
    let sugestao_modo: Option<String> = sqlx::query_scalar::<_, Option<String>>(
        "SELECT sugestao_escrita_modo FROM tenants_tenantconfig WHERE tenant_id = $1",
    )
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await?
    .flatten();

    tx.commit().await?;

    // Helper: usa campo do tenant se não nulo/vazio; senão usa o global
    let fallback = |tenant_val: Option<String>, core_key: &str| -> String {
        tenant_val
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| core.get(core_key).cloned().unwrap_or_default())
    };

    // B4 — os dois limiares de confiança, com a mesma cascata mas sem cair em
    // zero quando falta tudo (ver o comentário no preenchimento, abaixo).
    let (confianca_transferencia_tenant, confianca_automatica_tenant) =
        confianca.unwrap_or((None, None));
    let global_f64 = |core_key: &str| -> Option<f64> {
        core.get(core_key)
            .and_then(|s| s.trim().parse::<f64>().ok())
    };

    let fallback_dec = |tenant_val: Option<rust_decimal::Decimal>, core_key: &str| -> f64 {
        tenant_val.and_then(|d| d.to_f64()).unwrap_or_else(|| {
            core.get(core_key)
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0)
        })
    };

    let fallback_i32 = |tenant_val: Option<i32>, core_key: &str| -> i32 {
        tenant_val.unwrap_or_else(|| {
            core.get(core_key)
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(0)
        })
    };

    // Kill-switch booleano: NULL no tenant cai no CoreSetting; CoreSetting ausente
    // ou com valor não reconhecido = desligado (postura conservadora — a feature
    // custa dinheiro/latência por áudio recebido).
    let fallback_bool = |tenant_val: Option<bool>, core_key: &str| -> bool {
        tenant_val.unwrap_or_else(|| {
            core.get(core_key)
                .map(|s| s.eq_ignore_ascii_case("true"))
                .unwrap_or(false)
        })
    };

    // 3. Resolve chaves de API (local do tenant tem prioridade; fallback para global)
    let api_keys = tc
        .as_ref()
        .map(|r| r.api_keys.clone())
        .unwrap_or_else(|| serde_json::Value::Object(Default::default()));

    let resolve_api_key = |key_name: &str, core_key: &str| -> Result<SecretString, DbError> {
        let local = cipher.decrypt_from_jsonb(&api_keys, key_name)?;
        if !local.is_empty() {
            return Ok(SecretString::from(local));
        }
        Ok(SecretString::from(
            core.get(core_key).cloned().unwrap_or_default(),
        ))
    };

    let prompts = resolver_prompts(
        &core,
        &tc.as_ref()
            .map(|r| r.prompts.clone())
            .unwrap_or(serde_json::Value::Null),
    );

    let tc = tc.unwrap_or_else(|| TenantConfigRow {
        dados_empresa: None,
        persona_bot: None,
        bot_agent_name: None,
        msg_fallback: None,
        msg_sem_info: None,
        msg_transferencia: None,
        msg_pesquisa_satisfacao: None,
        pesquisa_satisfacao_ativa: None,
        llm_class: None,
        model: None,
        llm_temperature: None,
        transcription_provider: None,
        transcription_model: None,
        transcription_enabled: None,
        vision_provider: None,
        vision_model: None,
        embeddings_class: None,
        embeddings_model: None,
        chunk_size: None,
        chunk_overlap: None,
        similarity_threshold: None,
        vector_distance_threshold: None,
        api_keys: serde_json::Value::Object(Default::default()),
        prompts: serde_json::Value::Object(Default::default()),
    });

    let (llm_class, model) =
        par_provedor_modelo(&core, tc.llm_class, tc.model, "LLM_CLASS", "MODEL");
    let (transcription_provider, transcription_model) = par_provedor_modelo(
        &core,
        tc.transcription_provider,
        tc.transcription_model,
        "TRANSCRIPTION_PROVIDER",
        "TRANSCRIPTION_MODEL",
    );
    let (vision_provider, vision_model) = par_provedor_modelo(
        &core,
        tc.vision_provider,
        tc.vision_model,
        "VISION_PROVIDER",
        "VISION_MODEL",
    );
    let (embeddings_class, embeddings_model) = par_provedor_modelo(
        &core,
        tc.embeddings_class,
        tc.embeddings_model,
        "EMBEDDINGS_CLASS",
        "EMBEDDINGS_MODEL",
    );
    let (llm_reserva_class, llm_reserva_model) = reserva_do_texto(&core, &llm_class);
    let sugestao_escrita = super::sugestao_escrita::ConfigSugestaoEscrita::resolver(
        sugestao_modo.as_deref(),
        &llm_class,
        &model,
        &core,
    );

    Ok(RuntimeConfig {
        tenant_id,
        dados_empresa: tc.dados_empresa.unwrap_or_default(),
        persona_bot: tc.persona_bot.unwrap_or_default(),
        bot_agent_name: tc.bot_agent_name.unwrap_or_default(),
        msg_fallback: fallback(tc.msg_fallback, "MSG_FALLBACK"),
        msg_sem_info: fallback(tc.msg_sem_info, "MSG_SEM_INFO"),
        msg_transferencia: fallback(tc.msg_transferencia, "MSG_TRANSFERENCIA"),
        msg_pesquisa_satisfacao: fallback(tc.msg_pesquisa_satisfacao, "MSG_PESQUISA_SATISFACAO"),
        // Diferente do kill-switch de transcrição, aqui o default do CoreSetting é
        // `true` (migration 0028): pedir avaliação é o comportamento da v1, e
        // desligá-lo por omissão apagaria a métrica de satisfação na migração.
        pesquisa_satisfacao_ativa: fallback_bool(
            tc.pesquisa_satisfacao_ativa,
            "PESQUISA_SATISFACAO_ATIVA",
        ),
        llm_class,
        model,
        llm_temperature: fallback_dec(tc.llm_temperature, "LLM_TEMPERATURE"),
        transcription_provider,
        transcription_model,
        transcription_enabled: fallback_bool(tc.transcription_enabled, "TRANSCRIPTION_ENABLED"),
        analise_previa_habilitada: fallback_bool(
            analise.as_ref().and_then(|a| a.0),
            "ANALISE_PREVIA_HABILITADA",
        ),
        entity_types: tipos_de_entidade(analise.as_ref().map(|a| &a.1)),
        vision_provider,
        vision_model,
        embeddings_class,
        embeddings_model,
        // Parâmetros do RAG: zero no tenant é "não configurado", e cai no
        // global. A tela e a migração gravavam 0 no campo deixado em branco, e
        // o 0 valia literalmente: distância máxima 0 recusava toda intenção e
        // todo trecho, e chunk 0 não fatiava o treinamento.
        chunk_size: fallback_i32(configurado(tc.chunk_size), "CHUNK_SIZE"),
        chunk_overlap: fallback_i32(configurado(tc.chunk_overlap), "CHUNK_OVERLAP"),
        similarity_threshold: fallback_dec(
            configurado(tc.similarity_threshold),
            "SIMILARITY_THRESHOLD",
        ),
        vector_distance_threshold: fallback_dec(
            configurado(tc.vector_distance_threshold),
            "VECTOR_DISTANCE_THRESHOLD",
        ),
        // B4. Sem o `fallback_dec`, de propósito: ele cai em 0.0 quando falta a
        // setting, e 0.0 aqui teria sentidos opostos nos dois campos — veto
        // desligado (certo) e piso zero, aceitando qualquer palpite (errado).
        confianca_minima_transferencia: confianca_transferencia_tenant
            .and_then(|d| d.to_f64())
            .or_else(|| global_f64("CONFIANCA_MINIMA_TRANSFERENCIA"))
            .map(|v| v.clamp(0.0, 1.0)),
        confianca_minima_automatica: confianca_automatica_tenant
            .and_then(|d| d.to_f64())
            .or_else(|| global_f64("CONFIANCA_MINIMA_AUTOMATICA"))
            .unwrap_or(CONFIANCA_MINIMA_AUTOMATICA_PADRAO)
            .clamp(0.0, 1.0),
        openai_api_key: resolve_api_key("openai_api_key", "OPENAI_API_KEY")?,
        groq_api_key: resolve_api_key("groq_api_key", "GROQ_API_KEY")?,
        google_api_key: resolve_api_key("google_api_key", "GOOGLE_API_KEY")?,
        openai_fallback_api_key: SecretString::from(
            core.get("TRANSCRICAO_OPENAI_RESERVA_API_KEY")
                .map(|v| v.trim().to_string())
                .unwrap_or_default(),
        ),
        maritaca_api_key: SecretString::from(
            core.get("MARITACA_API_KEY")
                .map(|v| v.trim().to_string())
                .unwrap_or_default(),
        ),
        llm_reserva_class,
        llm_reserva_model,
        vision_reserva_provider: core
            .get("VISION_RESERVA_PROVIDER")
            .cloned()
            .unwrap_or_default(),
        vision_reserva_model: core
            .get("VISION_RESERVA_MODEL")
            .cloned()
            .unwrap_or_default(),
        transcricao_reserva_provider: core
            .get("TRANSCRICAO_RESERVA_PROVIDER")
            .cloned()
            .unwrap_or_default(),
        transcricao_reserva_model: core
            .get("TRANSCRICAO_RESERVA_MODEL")
            .cloned()
            .unwrap_or_default(),
        prompts,
        // Só o global: a chave do Jev é da plataforma. Ler o JSONB do tenant
        // aqui deixaria um tenant usar outra conta TypeSafe.
        typesafe_api_key: SecretString::from(
            core.get("TYPESAFE_API_KEY").cloned().unwrap_or_default(),
        ),
        jev_modelo: fallback(
            jev.as_ref().and_then(|j| j.jev_modelo.clone()),
            "JEV_MODELO",
        )
        .if_empty(MODELO_JEV_PADRAO),
        motor_analise: motor_valido(&fallback(
            jev.as_ref().and_then(|j| j.motor_analise.clone()),
            "MOTOR_ANALISE",
        )),
        entity_descricoes: descricoes_de_entidade(analise.as_ref().map(|a| &a.1)),
        jev_config: jev
            .as_ref()
            .map(|j| j.jev_config.clone())
            .unwrap_or_else(|| serde_json::json!({})),
        transferencia_sinais: jev
            .as_ref()
            .map(|j| j.transferencia_sinais.clone())
            .unwrap_or_else(|| serde_json::json!({})),
        transferencia_fluxo_padrao_id: jev.as_ref().and_then(|j| j.transferencia_fluxo_padrao_id),
        regras_transferencia,
        sugestao_escrita,
    })
}

/// Slug do provedor a partir do nome de classe ou do próprio slug.
///
/// `None` para vazio ou desconhecido: adivinhar um provedor mandaria o texto, e
/// a chave de outro, para quem ninguém escolheu. Mesma tabela de
/// `config/models.py` dos dois motores.
pub fn slug_do_provedor(classe: &str) -> Option<&'static str> {
    let classe = classe.to_lowercase();
    [
        ("groq", "groq"),
        ("google", "google_genai"),
        ("gemini", "google_genai"),
        ("maritaca", "maritaca"),
        ("openai", "openai"),
    ]
    .into_iter()
    .find_map(|(trecho, slug)| classe.contains(trecho).then_some(slug))
}

type Globais = std::collections::HashMap<String, String>;

/// Provedor e modelo, herdados sempre juntos.
///
/// A empresa que preencheu só um dos dois fica com o par global: completar com o
/// outro mandaria o modelo de um provedor para outro, que o recusa.
fn par_provedor_modelo(
    core: &Globais,
    provedor: Option<String>,
    modelo: Option<String>,
    chave_provedor: &str,
    chave_modelo: &str,
) -> (String, String) {
    let preenchido = |v: Option<String>| v.filter(|s| !s.trim().is_empty());
    match (preenchido(provedor), preenchido(modelo)) {
        (Some(provedor), Some(modelo)) => return (provedor, modelo),
        (None, None) => {}
        _ => tracing::warn!(
            campo = chave_modelo,
            "empresa com provedor ou modelo pela metade; usando o par global"
        ),
    }
    let global = |chave: &str| core.get(chave).cloned().unwrap_or_default();
    (global(chave_provedor), global(chave_modelo))
}

/// Reserva do texto para uma empresa cujo principal é `llm_class`.
///
/// A reserva global não serve a quem já usa o mesmo provedor: os dois cairiam
/// juntos. Nesse caso o par global do texto assume, se for de outro provedor.
fn reserva_do_texto(core: &Globais, llm_class: &str) -> (String, String) {
    let principal = slug_do_provedor(llm_class);
    [
        ("LLM_RESERVA_CLASS", "LLM_RESERVA_MODEL"),
        ("LLM_CLASS", "MODEL"),
    ]
    .into_iter()
    .map(|(classe, modelo)| {
        let global = |chave: &str| core.get(chave).cloned().unwrap_or_default();
        (global(classe), global(modelo))
    })
    // Sem reserva cadastrada, o dono desligou a função: o par global não a liga.
    .take_while(|(classe, modelo)| !classe.trim().is_empty() && !modelo.trim().is_empty())
    .find(|(classe, _)| {
        let slug = slug_do_provedor(classe);
        slug.is_some() && slug != principal
    })
    .unwrap_or_default()
}

/// Versão do Jev quando nem o tenant nem a configuração geral dizem nada.
pub const MODELO_JEV_PADRAO: &str = "jev-1.13.0";

#[derive(sqlx::FromRow)]
struct JevTenantRow {
    motor_analise: Option<String>,
    jev_modelo: Option<String>,
    jev_config: serde_json::Value,
    transferencia_sinais: serde_json::Value,
    transferencia_fluxo_padrao_id: Option<i32>,
}

trait SeVazio {
    fn if_empty(self, padrao: &str) -> String;
}

impl SeVazio for String {
    fn if_empty(self, padrao: &str) -> String {
        if self.trim().is_empty() {
            padrao.to_string()
        } else {
            self
        }
    }
}

/// `llm`, `sombra` ou `jev`; qualquer outra coisa cai em `llm`, com aviso —
/// um valor torto não pode ligar um motor sem querer.
pub fn motor_valido(valor: &str) -> String {
    match valor.trim().to_lowercase().as_str() {
        "sombra" => "sombra".into(),
        "jev" => "jev".into(),
        "llm" | "" => "llm".into(),
        outro => {
            tracing::warn!(motor = outro, "motor_analise desconhecido; usando llm");
            "llm".into()
        }
    }
}

/// Tipo → descrição, a partir de `entity_types` (lista de nomes ou objeto).
pub fn descricoes_de_entidade(
    valor: Option<&serde_json::Value>,
) -> std::collections::HashMap<String, String> {
    let valor = match valor {
        Some(serde_json::Value::Object(m)) if m.len() == 1 && m.contains_key("entity_types") => {
            m.get("entity_types")
        }
        outro => outro,
    };
    let mut mapa = std::collections::HashMap::new();
    match valor {
        Some(serde_json::Value::Object(itens)) => {
            for (tipo, desc) in itens {
                let tipo = tipo.trim();
                if !tipo.is_empty() {
                    mapa.insert(
                        tipo.to_string(),
                        desc.as_str().unwrap_or_default().to_string(),
                    );
                }
            }
        }
        Some(serde_json::Value::Array(itens)) => {
            for tipo in itens.iter().filter_map(|v| v.as_str()) {
                if !tipo.trim().is_empty() {
                    mapa.insert(tipo.trim().to_string(), String::new());
                }
            }
        }
        _ => {}
    }
    mapa
}

/// Regras ativas de transferência, no formato do `RegraTransferencia` do
/// `ia_engine_jev` (os nomes dos campos são contrato com o Python).
async fn regras_ativas(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: Uuid,
) -> Result<Vec<serde_json::Value>, DbError> {
    let linhas: Vec<(serde_json::Value,)> = sqlx::query_as(
        "SELECT jsonb_build_object( \
            'id', id, 'nome', nome, 'gatilho_tipo', gatilho_tipo, \
            'condicao', condicao, 'intencao_tag', intencao_tag, \
            'exemplos_sim', exemplos_sim, 'exemplos_nao', exemplos_nao, \
            'momento', momento, 'campos_coleta', campos_coleta, \
            'destino_tipo', destino_tipo, 'destino_fluxo_id', destino_fluxo_id, \
            'mensagem', mensagem, 'sensibilidade', sensibilidade) \
         FROM oraculo_regra_transferencia \
         WHERE tenant_id = $1 AND ativa \
         ORDER BY id",
    )
    .bind(tenant_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(linhas.into_iter().map(|(v,)| v).collect())
}

/// Um parâmetro numérico do tenant só vale quando é positivo; zero (ou menos)
/// é "não configurado" e deixa o global decidir.
///
/// Vale para os parâmetros do RAG, em que 0 não tem uso real: distância máxima
/// 0 não aceita nada, similaridade mínima 0 aceita tudo, e chunk de tamanho 0
/// não fatia.
fn configurado<T: PartialOrd + Default>(valor: Option<T>) -> Option<T> {
    valor.filter(|v| *v > T::default())
}

/// B9 (N10 E1) — os tipos de entidade configurados, como lista.
///
/// A coluna nasceu `JSONB DEFAULT '{}'` sem tela que a escrevesse, então aceita
/// as duas formas razoáveis: lista de nomes, ou objeto cujas chaves são os tipos
/// (com a descrição como valor). Qualquer outra coisa vale "sem tipos".
pub fn tipos_de_entidade(valor: Option<&serde_json::Value>) -> Vec<String> {
    // Formato do backup da v1: `{"entity_types": {...}}`.
    let valor = match valor {
        Some(serde_json::Value::Object(m)) if m.len() == 1 && m.contains_key("entity_types") => {
            m.get("entity_types")
        }
        outro => outro,
    };
    let nomes: Vec<String> = match valor {
        Some(serde_json::Value::Array(itens)) => itens
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(serde_json::Value::Object(mapa)) => mapa.keys().cloned().collect(),
        _ => Vec::new(),
    };
    nomes
        .into_iter()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

#[cfg(test)]
mod tests_par_provedor_modelo {
    use super::*;

    fn core() -> Globais {
        [
            ("LLM_CLASS", "ChatMaritaca"),
            ("MODEL", "S5-br-sp"),
            ("LLM_RESERVA_CLASS", "ChatGoogleGenerativeAI"),
            ("LLM_RESERVA_MODEL", "gemini-3.5-flash-lite"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    #[test]
    fn provedor_e_modelo_sao_herdados_juntos() {
        let global = ("ChatMaritaca", "S5-br-sp");
        for (provedor, modelo, esperado) in [
            (None, None, global),
            (Some(""), Some(" "), global),
            (Some("ChatGroq"), None, global),
            (None, Some("gpt-4o-mini"), global),
            (Some("ChatGroq"), Some("m1"), ("ChatGroq", "m1")),
        ] {
            let (p, m) = par_provedor_modelo(
                &core(),
                provedor.map(str::to_string),
                modelo.map(str::to_string),
                "LLM_CLASS",
                "MODEL",
            );
            assert_eq!((p.as_str(), m.as_str()), esperado);
        }
    }

    #[test]
    fn a_reserva_e_sempre_de_outro_provedor() {
        let reserva = |core: &Globais, principal: &str| reserva_do_texto(core, principal).0;
        assert_eq!(reserva(&core(), "ChatMaritaca"), "ChatGoogleGenerativeAI");
        assert_eq!(reserva(&core(), "ChatOpenAI"), "ChatGoogleGenerativeAI");
        // Principal no Google: o par global assume.
        assert_eq!(reserva(&core(), "ChatGoogleGenerativeAI"), "ChatMaritaca");

        // Tudo no mesmo provedor, ou reserva desligada: sem reserva.
        let mut so_google = core();
        so_google.insert("LLM_CLASS".into(), "ChatGoogleGenerativeAI".into());
        assert_eq!(reserva(&so_google, "ChatGoogleGenerativeAI"), "");
        let mut desligada = core();
        desligada.insert("LLM_RESERVA_CLASS".into(), String::new());
        assert_eq!(reserva(&desligada, "ChatGoogleGenerativeAI"), "");
    }

    #[test]
    fn provedor_vazio_ou_desconhecido_nao_vira_openai() {
        assert_eq!(slug_do_provedor("ChatOpenAI"), Some("openai"));
        assert_eq!(slug_do_provedor("OpenAIEmbeddings"), Some("openai"));
        assert_eq!(slug_do_provedor("google"), Some("google_genai"));
        assert_eq!(slug_do_provedor(""), None);
        assert_eq!(slug_do_provedor("ChatAnthropic"), None);
    }
}

#[cfg(test)]
mod tests_configurado {
    use super::configurado;
    use rust_decimal::Decimal;

    #[test]
    fn zero_no_tenant_deixa_o_global_decidir() {
        assert_eq!(configurado(Some(Decimal::ZERO)), None);
        assert_eq!(configurado(Some(0)), None);
        assert_eq!(configurado(Some(-1)), None);
        assert_eq!(configurado::<i32>(None), None);
        let meio = Decimal::new(5, 1);
        assert_eq!(configurado(Some(meio)), Some(meio));
        assert_eq!(configurado(Some(800)), Some(800));
    }
}

#[cfg(test)]
mod tests_tipos_de_entidade {
    use super::tipos_de_entidade;

    #[test]
    fn aceita_lista_ou_objeto_e_ignora_o_resto() {
        let lista = serde_json::json!(["cpf", " cidade ", ""]);
        assert_eq!(tipos_de_entidade(Some(&lista)), vec!["cpf", "cidade"]);

        let objeto = serde_json::json!({ "email": "e-mail do contato" });
        assert_eq!(tipos_de_entidade(Some(&objeto)), vec!["email"]);

        assert!(tipos_de_entidade(Some(&serde_json::json!({}))).is_empty());
        assert!(tipos_de_entidade(Some(&serde_json::json!(42))).is_empty());
        assert!(tipos_de_entidade(None).is_empty());

        // Formato da v1, embrulhado.
        let v1 = serde_json::json!({ "entity_types": { "produto_grafico": {} } });
        assert_eq!(tipos_de_entidade(Some(&v1)), vec!["produto_grafico"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn core_com(pares: &[(&str, &str)]) -> HashMap<String, String> {
        pares
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn resolves_only_prompt_prefixed_settings_ignoring_other_globals() {
        let core = core_com(&[
            ("PROMPT_REGRAS_RESPOSTA", "regras globais"),
            ("MODEL", "gemini-2.5-flash-lite"),
            ("OPENAI_API_KEY", "nao-deve-vazar-para-prompts"),
        ]);

        let prompts = resolver_prompts(&core, &serde_json::Value::Null);

        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts["PROMPT_REGRAS_RESPOSTA"], "regras globais");
    }

    #[test]
    fn tenant_override_wins_over_global() {
        let core = core_com(&[("PROMPT_REGRAS_RESPOSTA", "global")]);
        let tenant = serde_json::json!({ "PROMPT_REGRAS_RESPOSTA": "do tenant" });

        let prompts = resolver_prompts(&core, &tenant);

        assert_eq!(prompts["PROMPT_REGRAS_RESPOSTA"], "do tenant");
    }

    #[test]
    fn empty_values_are_omitted_so_the_engine_falls_back_to_its_default() {
        // A migration 0026 semeia as chaves VAZIAS de proposito (o texto canonico
        // e' o do codigo). Emitir "" apagaria o prompt no ia_engine em vez de
        // deixa-lo cair no default.
        let core = core_com(&[
            ("PROMPT_REGRAS_RESPOSTA", ""),
            ("PROMPT_INTENT_SYSTEM", "   "),
        ]);
        let tenant = serde_json::json!({ "PROMPT_SENTIMENTO_SYSTEM": "" });

        let prompts = resolver_prompts(&core, &tenant);

        assert!(
            prompts.is_empty(),
            "esperado nenhum override, veio {prompts:?}"
        );
    }

    #[test]
    fn tenant_key_is_normalized_to_uppercase() {
        // O JSONB e' escrito pelo painel; aceitar so' o case exato faria um
        // override valido ser ignorado sem aviso.
        let tenant = serde_json::json!({ "prompt_regras_resposta": "minusculo" });

        let prompts = resolver_prompts(&HashMap::new(), &tenant);

        assert_eq!(prompts["PROMPT_REGRAS_RESPOSTA"], "minusculo");
    }

    #[test]
    fn non_string_tenant_values_do_not_override_the_global() {
        let core = core_com(&[("PROMPT_REGRAS_RESPOSTA", "global valido")]);
        let tenant = serde_json::json!({ "PROMPT_REGRAS_RESPOSTA": { "texto": "objeto" } });

        let prompts = resolver_prompts(&core, &tenant);

        assert_eq!(prompts["PROMPT_REGRAS_RESPOSTA"], "global valido");
    }
}
