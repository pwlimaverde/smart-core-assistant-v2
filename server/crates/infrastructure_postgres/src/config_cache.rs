use std::collections::hash_map::RandomState;
use std::future::Future;
use std::hash::BuildHasher;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use error_core::ErrorCode;
use moka::future::Cache;
use moka::Expiry;
use secrecy::SecretString;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{crypto::CipherManager, errors::DbError};

/// Configuração resolvida de um tenant com todos os fallbacks (Tenant > CoreSettings) aplicados.
/// Chaves de API são protegidas por SecretString — nunca aparecem em logs.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub tenant_id: Uuid,
    // Prompts de IA
    pub dados_empresa: String,
    pub persona_bot: String,
    pub bot_agent_name: String,
    // Mensagens automáticas
    pub msg_fallback: String,
    pub msg_sem_info: String,
    pub msg_transferencia: String,
    /// N8.5/E3 — pedido de avaliação enviado ao encerrar o atendimento. A v1
    /// tinha esse texto fixo no código, com o nome de uma empresa dentro.
    pub msg_pesquisa_satisfacao: String,
    /// Liga a pesquisa de satisfação para o tenant (default global `true`).
    pub pesquisa_satisfacao_ativa: bool,
    // LLM
    pub llm_class: String,
    pub model: String,
    pub llm_temperature: f64,
    // Transcrição de áudio
    pub transcription_provider: String,
    pub transcription_model: String,
    /// Kill-switch de transcrição por tenant (N6.4): quando `false`, o pipeline de
    /// mídia grava o áudio no R2 e persiste o ponteiro, mas não pede transcrição à
    /// IA. Resolvido pela cascata `tenants_tenantconfig` > CoreSetting
    /// `TRANSCRIPTION_ENABLED` (default global `false` — custo/latência por áudio).
    pub transcription_enabled: bool,
    /// B9 (N10 E1) — kill-switch da análise prévia (intenções e entidades) por
    /// tenant. Default global `true`: a v1 sempre analisava.
    pub analise_previa_habilitada: bool,
    /// B9 — tipos de entidade que a análise procura
    /// (`tenants_tenantconfig.entity_types`). Vazio = sem restrição de tipo.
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
    /// B4 — abaixo disto a resposta da IA vira transferência, mesmo com o
    /// modelo dizendo que sabe responder. `None` ou 0 = veto desligado, que é
    /// o padrão: ligar sem histórico é calibrar no escuro.
    pub confianca_minima_transferencia: Option<f64>,
    /// B4 — a partir disto a IA responde sem revisão, e é também o piso para um
    /// valor extraído entrar na ficha (C1). Padrão 0.8.
    pub confianca_minima_automatica: f64,
    // Chaves de API descriptografadas (SecretString: Debug = [REDACTED], zeroize no Drop)
    pub openai_api_key: SecretString,
    pub groq_api_key: SecretString,
    pub google_api_key: SecretString,
    /// Reserva da transcrição (CoreSetting `TRANSCRICAO_OPENAI_RESERVA_API_KEY`).
    /// Só global e vazia por padrão: usá-la gera cobrança na OpenAI.
    pub openai_fallback_api_key: SecretString,
    /// Chave da PLATAFORMA na Maritaca (CoreSetting `MARITACA_API_KEY`). Só
    /// global e vazia por padrão: sem ela o provedor fica inativo.
    pub maritaca_api_key: SecretString,
    /// Provedor de reserva do texto (CoreSettings `LLM_RESERVA_CLASS` e
    /// `LLM_RESERVA_MODEL`): assume quando o da empresa falha. Vazios = sem.
    pub llm_reserva_class: String,
    pub llm_reserva_model: String,
    /// Reserva da visão (CoreSettings `VISION_RESERVA_*`) e da transcrição
    /// (`TRANSCRICAO_RESERVA_*`). Vazios = sem reserva.
    pub vision_reserva_provider: String,
    pub vision_reserva_model: String,
    pub transcricao_reserva_provider: String,
    pub transcricao_reserva_model: String,
    /// Overrides de prompt de sistema resolvidos pela mesma cascata
    /// (`tenants_tenantconfig.prompts` > CoreSetting `PROMPT_*`).
    ///
    /// Contém APENAS as chaves com override de verdade — valor vazio é omitido.
    /// Chave ausente significa "use o default", que vive versionado no código do
    /// `ia_engine`: assim uma chave não semeada nunca deixa a IA sem prompt.
    pub prompts: std::collections::HashMap<String, String>,

    // --- Motor Jev (plano ia-engine-jev) ---------------------------------
    /// Chave da PLATAFORMA na TypeSafe (CoreSetting `TYPESAFE_API_KEY`, na
    /// configuração geral). Sem override por tenant: uma conta para todos.
    pub typesafe_api_key: SecretString,
    /// Versão fixa do Jev (tenant > CoreSetting `JEV_MODELO`).
    pub jev_modelo: String,
    /// llm | sombra | jev (tenant > CoreSetting `MOTOR_ANALISE`). Lido pelo
    /// worker, que escolhe o motor de cada mensagem.
    pub motor_analise: String,
    /// Tipo de entidade → descrição (`entity_types` do tenant). O motor Jev
    /// usa a descrição na pergunta de presença; o atual só lia os nomes.
    pub entity_descricoes: std::collections::HashMap<String, String>,
    /// Pisos calibrados na avaliação e estratégia por tipo de entidade.
    pub jev_config: serde_json::Value,
    /// Sinais automáticos da transferência (liga/desliga e sensibilidade).
    pub transferencia_sinais: serde_json::Value,
    pub transferencia_fluxo_padrao_id: Option<i32>,
    /// Regras ATIVAS do cadastro "Transferência para atendente", já no
    /// formato que o `ia_engine_jev` lê.
    pub regras_transferencia: Vec<serde_json::Value>,
    /// Plano 46 — sugestão de escrita: modo, modelo próprio e limites.
    pub sugestao_escrita: crate::tenants::sugestao_escrita::ConfigSugestaoEscrita,
}

/// Chave do cache: (tenant, época global, geração do tenant).
///
/// A versão na chave fecha a corrida da invalidação: `invalidate_entries_if`
/// só alcança entradas gravadas antes dele, e uma carga que estava em voo grava
/// depois. Como a invalidação avança a geração (ou a época), quem lê depois dela
/// monta a chave nova e nunca recebe o valor velho; a entrada velha fica órfã
/// até expirar.
type ChaveConfig = (Uuid, u64, u64);

/// TTL-base da config resolvida. Antes não havia TTL (só a invalidação por
/// Pub/Sub): uma mensagem de invalidação perdida deixava a config velha para
/// sempre no processo.
const TTL_BASE: Duration = Duration::from_secs(600);
/// Jitter máximo somado ao TTL-base, para os tenants aquecidos juntos (pre-warm)
/// não expirarem juntos.
const JITTER_MAX_S: u64 = 120;
/// Teto de entradas do cache.
const CAPACIDADE: u64 = 10_000;

/// Futuro de carga de uma config (objeto de trait: o cache guarda o carregador
/// como `Arc<dyn CarregadorConfig>`).
pub(crate) type FuturoConfig<'a> =
    Pin<Box<dyn Future<Output = Result<RuntimeConfig, DbError>> + Send + 'a>>;

/// Quem resolve a config de um tenant no cache miss. Em produção é o banco
/// (`CarregadorPg`); nos testes, um dublê com contador e atraso.
pub(crate) trait CarregadorConfig: Send + Sync {
    fn carregar(&self, tenant_id: Uuid) -> FuturoConfig<'_>;
}

/// Carregador de produção: cascata Tenant > CoreSettings no Postgres.
struct CarregadorPg {
    pool: PgPool,
    cipher: Arc<CipherManager>,
}

impl CarregadorConfig for CarregadorPg {
    fn carregar(&self, tenant_id: Uuid) -> FuturoConfig<'_> {
        Box::pin(crate::tenants::config::resolve_runtime_config(
            &self.pool,
            &self.cipher,
            tenant_id,
        ))
    }
}

/// Expiração por entrada: TTL-base + jitter derivado da chave.
struct ExpiracaoComJitter {
    semente: RandomState,
}

impl Expiry<ChaveConfig, Arc<RuntimeConfig>> for ExpiracaoComJitter {
    fn expire_after_create(
        &self,
        chave: &ChaveConfig,
        _valor: &Arc<RuntimeConfig>,
        _criado_em: Instant,
    ) -> Option<Duration> {
        let extra = self.semente.hash_one(chave) % (JITTER_MAX_S + 1);
        Some(TTL_BASE + Duration::from_secs(extra))
    }
}

/// Cache concorrente de RuntimeConfig por tenant (plano 43, entrega E2).
/// Guarda configurações resolvidas — NÃO pools de conexão (pool global único via RLS).
///
/// Sobre `moka::future::Cache`: no cache frio, N requisições simultâneas do
/// mesmo tenant disparam UMA resolução no banco (antes, com `DashMap`, eram N);
/// erro de carga não é gravado e volta, com a mesma classificação, para todas
/// as requisições que esperavam aquela carga.
pub struct TenantConfigCache {
    carregador: Arc<dyn CarregadorConfig>,
    cache: Cache<ChaveConfig, Arc<RuntimeConfig>>,
    /// Avança em `invalidate_all`.
    epoca: AtomicU64,
    /// Avança por tenant em `invalidate`. Só tem entrada tenant já invalidado.
    geracoes: DashMap<Uuid, u64>,
}

impl std::fmt::Debug for TenantConfigCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TenantConfigCache")
            .field("cached_tenants", &self.cache.entry_count())
            .finish()
    }
}

impl TenantConfigCache {
    pub fn new(pool: PgPool, cipher: Arc<CipherManager>) -> Self {
        Self::com_carregador(Arc::new(CarregadorPg { pool, cipher }))
    }

    /// Monta o cache sobre um carregador qualquer (produção usa `new`).
    pub(crate) fn com_carregador(carregador: Arc<dyn CarregadorConfig>) -> Self {
        Self {
            carregador,
            cache: Cache::builder()
                .max_capacity(CAPACIDADE)
                .expire_after(ExpiracaoComJitter {
                    semente: RandomState::new(),
                })
                .support_invalidation_closures()
                .build(),
            epoca: AtomicU64::new(0),
            geracoes: DashMap::new(),
        }
    }

    /// Obtém a config resolvida para o tenant, com uma única carga em voo por
    /// tenant. O guard do `DashMap` de gerações é solto antes de qualquer await.
    #[tracing::instrument(skip(self), fields(tenant_id = %tenant_id), err)]
    pub async fn get_config(&self, tenant_id: Uuid) -> Result<Arc<RuntimeConfig>, DbError> {
        let chave = self.chave_atual(tenant_id);
        let carregador = Arc::clone(&self.carregador);
        self.cache
            .try_get_with(chave, async move {
                tracing::debug!("cache miss de RuntimeConfig — resolvendo do banco");
                carregador.carregar(tenant_id).await.map(Arc::new)
            })
            .await
            .map_err(|erro| replicar_erro(&erro))
    }

    /// Remove a entrada do cache local. Chamado pelo `data_postgres` ao receber
    /// o evento de invalidação do canal Redis Pub/Sub.
    pub fn invalidate(&self, tenant_id: &Uuid) {
        // Primeiro a geração: a partir daqui ninguém monta a chave antiga.
        *self.geracoes.entry(*tenant_id).or_insert(0) += 1;
        let alvo = *tenant_id;
        // Depois a limpeza das entradas antigas (só memória; a correção já
        // está garantida pela geração nova).
        if let Err(erro) = self
            .cache
            .invalidate_entries_if(move |chave, _| chave.0 == alvo)
        {
            tracing::warn!(tenant_id = %alvo, erro = ?erro, "falha ao registrar a limpeza do cache de RuntimeConfig");
        }
        tracing::debug!(tenant_id = %tenant_id, "cache de RuntimeConfig invalidado");
    }

    /// Invalida todos os tenants (CoreSettings globais mudaram ou cold-start).
    pub fn invalidate_all(&self) {
        self.epoca.fetch_add(1, Ordering::AcqRel);
        self.cache.invalidate_all();
    }

    fn chave_atual(&self, tenant_id: Uuid) -> ChaveConfig {
        let epoca = self.epoca.load(Ordering::Acquire);
        let geracao = self.geracoes.get(&tenant_id).map_or(0, |g| *g);
        (tenant_id, epoca, geracao)
    }
}

/// Recria um `DbError` a partir da referência compartilhada que o moka devolve
/// (`Arc<DbError>`; `DbError` não é `Clone`), preservando `DbError::code()` —
/// é ele que decide retry, métrica e o código que chega ao cliente.
fn replicar_erro(erro: &DbError) -> DbError {
    match erro {
        DbError::SqlxError(e) => match e {
            sqlx::Error::RowNotFound => DbError::SqlxError(sqlx::Error::RowNotFound),
            sqlx::Error::PoolTimedOut => DbError::SqlxError(sqlx::Error::PoolTimedOut),
            sqlx::Error::PoolClosed => DbError::SqlxError(sqlx::Error::PoolClosed),
            sqlx::Error::Io(io) => DbError::SqlxError(sqlx::Error::Io(std::io::Error::new(
                io.kind(),
                io.to_string(),
            ))),
            outro => match erro.code() {
                ErrorCode::DbConstraintViolation => DbError::UniqueViolation(outro.to_string()),
                _ => DbError::SqlxError(sqlx::Error::Protocol(outro.to_string())),
            },
        },
        // `MigrateError` também não é `Clone`; `Protocol` mantém `DbQueryFailed`.
        DbError::MigrateError(e) => DbError::SqlxError(sqlx::Error::Protocol(e.to_string())),
        DbError::PermissionDenied => DbError::PermissionDenied,
        DbError::NotFound => DbError::NotFound,
        DbError::UniqueViolation(m) => DbError::UniqueViolation(m.clone()),
        DbError::CryptoError(m) => DbError::CryptoError(m.clone()),
        DbError::ConfigError(m) => DbError::ConfigError(m.clone()),
        DbError::TelefoneInvalido(e) => DbError::TelefoneInvalido(*e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use tokio::sync::{Barrier, Notify};

    /// Config mínima com um marcador em `dados_empresa`.
    fn config_teste(tenant_id: Uuid, marcador: &str) -> RuntimeConfig {
        RuntimeConfig {
            tenant_id,
            dados_empresa: marcador.to_string(),
            persona_bot: String::new(),
            bot_agent_name: String::new(),
            msg_fallback: String::new(),
            msg_sem_info: String::new(),
            msg_transferencia: String::new(),
            msg_pesquisa_satisfacao: String::new(),
            pesquisa_satisfacao_ativa: false,
            llm_class: String::new(),
            model: String::new(),
            llm_temperature: 0.0,
            transcription_provider: String::new(),
            transcription_model: String::new(),
            transcription_enabled: false,
            analise_previa_habilitada: false,
            entity_types: Vec::new(),
            vision_provider: String::new(),
            vision_model: String::new(),
            embeddings_class: String::new(),
            embeddings_model: String::new(),
            chunk_size: 0,
            chunk_overlap: 0,
            similarity_threshold: 0.0,
            vector_distance_threshold: 0.0,
            confianca_minima_transferencia: None,
            confianca_minima_automatica: 0.8,
            openai_api_key: SecretString::from(String::new()),
            groq_api_key: SecretString::from(String::new()),
            google_api_key: SecretString::from(String::new()),
            prompts: std::collections::HashMap::new(),
            openai_fallback_api_key: SecretString::from(String::new()),
            maritaca_api_key: SecretString::from(String::new()),
            llm_reserva_class: String::new(),
            llm_reserva_model: String::new(),
            vision_reserva_provider: String::new(),
            vision_reserva_model: String::new(),
            transcricao_reserva_provider: String::new(),
            transcricao_reserva_model: String::new(),
            typesafe_api_key: SecretString::from(String::new()),
            jev_modelo: "jev-1.13.0".to_string(),
            motor_analise: "llm".to_string(),
            entity_descricoes: std::collections::HashMap::new(),
            jev_config: serde_json::json!({}),
            transferencia_sinais: serde_json::json!({}),
            transferencia_fluxo_padrao_id: None,
            regras_transferencia: Vec::new(),
            sugestao_escrita: Default::default(),
        }
    }

    /// Dublê do carregador: conta as chamadas, devolve `v<n>` no marcador,
    /// pode falhar com `PoolTimedOut` e pode segurar a primeira carga num portão.
    #[derive(Default)]
    struct CarregadorFalso {
        chamadas: AtomicUsize,
        atraso: Duration,
        falhar: AtomicBool,
        /// Avisado quando uma carga começa.
        entrou: Notify,
        /// Se presente, a 1ª carga só termina depois de `notify_one` aqui.
        portao: Option<Notify>,
    }

    impl CarregadorConfig for CarregadorFalso {
        fn carregar(&self, tenant_id: Uuid) -> FuturoConfig<'_> {
            Box::pin(async move {
                let n = self.chamadas.fetch_add(1, Ordering::SeqCst) + 1;
                self.entrou.notify_one();
                if let (Some(portao), 1) = (&self.portao, n) {
                    portao.notified().await;
                }
                if !self.atraso.is_zero() {
                    tokio::time::sleep(self.atraso).await;
                }
                if self.falhar.load(Ordering::SeqCst) {
                    return Err(DbError::SqlxError(sqlx::Error::PoolTimedOut));
                }
                Ok(config_teste(tenant_id, &format!("v{n}")))
            })
        }
    }

    fn cache_com(carregador: &Arc<CarregadorFalso>) -> Arc<TenantConfigCache> {
        Arc::new(TenantConfigCache::com_carregador(carregador.clone()))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn cem_requisicoes_com_cache_frio_carregam_uma_vez() {
        const N: usize = 100;
        let carregador = Arc::new(CarregadorFalso {
            atraso: Duration::from_millis(100),
            ..Default::default()
        });
        let cache = cache_com(&carregador);
        let barreira = Arc::new(Barrier::new(N));
        let tenant = Uuid::new_v4();

        let mut tarefas = tokio::task::JoinSet::new();
        for _ in 0..N {
            let (cache, barreira) = (cache.clone(), barreira.clone());
            tarefas.spawn(async move {
                barreira.wait().await;
                cache.get_config(tenant).await
            });
        }
        let mut configs = Vec::with_capacity(N);
        while let Some(resultado) = tarefas.join_next().await {
            configs.push(
                resultado
                    .expect("tarefa do teste")
                    .expect("config carregada"),
            );
        }
        assert_eq!(configs.len(), N);
        assert_eq!(carregador.chamadas.load(Ordering::SeqCst), 1);
        assert!(configs.iter().all(|c| Arc::ptr_eq(c, &configs[0])));
        assert_eq!(configs[0].dados_empresa, "v1");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn falha_coalescida_preserva_classificacao_e_nao_envenena() {
        const N: usize = 20;
        let carregador = Arc::new(CarregadorFalso {
            atraso: Duration::from_millis(100),
            falhar: AtomicBool::new(true),
            ..Default::default()
        });
        let cache = cache_com(&carregador);
        let barreira = Arc::new(Barrier::new(N));
        let tenant = Uuid::new_v4();

        let mut tarefas = tokio::task::JoinSet::new();
        for _ in 0..N {
            let (cache, barreira) = (cache.clone(), barreira.clone());
            tarefas.spawn(async move {
                barreira.wait().await;
                cache.get_config(tenant).await
            });
        }
        while let Some(resultado) = tarefas.join_next().await {
            let erro = resultado
                .expect("tarefa do teste")
                .expect_err("a carga falhou");
            assert_eq!(erro.code(), ErrorCode::DbConnectionFailed);
        }
        assert_eq!(carregador.chamadas.load(Ordering::SeqCst), 1);

        // A falha não ficou no cache: com o banco de volta, a próxima carrega.
        carregador.falhar.store(false, Ordering::SeqCst);
        let config = cache.get_config(tenant).await.expect("banco voltou");
        assert_eq!(config.dados_empresa, "v2");
        assert_eq!(carregador.chamadas.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn invalidacao_durante_carga_em_voo_nao_reaproveita_o_valor_velho() {
        let carregador = Arc::new(CarregadorFalso {
            portao: Some(Notify::new()),
            ..Default::default()
        });
        let cache = cache_com(&carregador);
        let tenant = Uuid::new_v4();

        let primeira = {
            let cache = cache.clone();
            tokio::spawn(async move { cache.get_config(tenant).await })
        };
        // A carga 1 está em voo (segura no portão) quando a invalidação chega.
        carregador.entrou.notified().await;
        cache.invalidate(&tenant);
        if let Some(portao) = &carregador.portao {
            portao.notify_one();
        }
        let velha = primeira.await.expect("tarefa do teste").expect("carga 1");
        assert_eq!(velha.dados_empresa, "v1");

        // Quem lê depois da invalidação recebe o valor novo, não o da carga 1.
        let nova = cache.get_config(tenant).await.expect("carga 2");
        assert_eq!(nova.dados_empresa, "v2");
        assert_eq!(carregador.chamadas.load(Ordering::SeqCst), 2);
        // E o valor novo fica no cache.
        let de_novo = cache.get_config(tenant).await.expect("hit");
        assert!(Arc::ptr_eq(&nova, &de_novo));
        assert_eq!(carregador.chamadas.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn invalidate_e_invalidate_all_forcam_recarga_so_do_alvo() {
        let carregador = Arc::new(CarregadorFalso::default());
        let cache = cache_com(&carregador);
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());

        cache.get_config(a).await.expect("a");
        cache.get_config(b).await.expect("b");
        assert_eq!(carregador.chamadas.load(Ordering::SeqCst), 2);

        // Invalidar `a` não recarrega `b`.
        cache.invalidate(&a);
        cache.get_config(a).await.expect("a de novo");
        cache.get_config(b).await.expect("b do cache");
        assert_eq!(carregador.chamadas.load(Ordering::SeqCst), 3);

        // `invalidate_all` recarrega os dois.
        cache.invalidate_all();
        cache.get_config(a).await.expect("a após all");
        cache.get_config(b).await.expect("b após all");
        assert_eq!(carregador.chamadas.load(Ordering::SeqCst), 5);
    }

    #[test]
    fn expiracao_fica_entre_o_ttl_base_e_o_jitter_maximo() {
        let expiracao = ExpiracaoComJitter {
            semente: RandomState::new(),
        };
        let valor = Arc::new(config_teste(Uuid::nil(), ""));
        for g in 0..200u64 {
            let ttl = expiracao
                .expire_after_create(&(Uuid::new_v4(), 0, g), &valor, Instant::now())
                .expect("sempre expira");
            assert!((TTL_BASE..=TTL_BASE + Duration::from_secs(JITTER_MAX_S)).contains(&ttl));
        }
    }

    #[test]
    fn replicar_erro_preserva_a_classificacao() {
        let casos = vec![
            DbError::SqlxError(sqlx::Error::RowNotFound),
            DbError::SqlxError(sqlx::Error::PoolTimedOut),
            DbError::SqlxError(sqlx::Error::PoolClosed),
            DbError::SqlxError(sqlx::Error::Io(std::io::Error::other("rede caiu"))),
            DbError::SqlxError(sqlx::Error::Protocol("x".into())),
            DbError::MigrateError(sqlx::migrate::MigrateError::VersionMissing(7)),
            DbError::PermissionDenied,
            DbError::NotFound,
            DbError::UniqueViolation("dup".into()),
            DbError::CryptoError("c".into()),
            DbError::ConfigError("k".into()),
        ];
        for original in &casos {
            let copia = replicar_erro(original);
            assert_eq!(copia.code(), original.code(), "variante: {original:?}");
        }
        assert_eq!(
            replicar_erro(&DbError::SqlxError(sqlx::Error::PoolTimedOut)).code(),
            ErrorCode::DbConnectionFailed
        );
    }

    /// Plano ia-engine-jev (J0.1, c): a chave da plataforma na TypeSafe nunca
    /// aparece no `Debug` da config — um `?cfg` num log não pode vazá-la.
    #[test]
    fn debug_da_config_nao_mostra_as_chaves_da_plataforma() {
        let chave = "ts-chave-sentinela-da-plataforma";
        let mut cfg = config_teste(Uuid::nil(), "");
        cfg.typesafe_api_key = SecretString::from(chave.to_string());
        cfg.openai_fallback_api_key = SecretString::from(chave.to_string());
        cfg.maritaca_api_key = SecretString::from(chave.to_string());
        let depurado = format!("{cfg:?}");
        assert!(depurado.contains("typesafe_api_key"));
        assert!(depurado.contains("openai_fallback_api_key"));
        assert!(depurado.contains("maritaca_api_key"));
        assert!(!depurado.contains(chave));
    }
}
