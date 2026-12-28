//! Serviço worker: Consumidor em background que consome do barramento e orquestra processos de domínio.

use contracts::{Envelope, MessageKind};
use redis::aio::ConnectionManager;
use sha2::{Digest, Sha256};
use std::time::Duration;
use uuid::Uuid;

use std::sync::Arc;

/// Valor de `remetente`/`sender_id` das mensagens do assistente virtual. Espelha
/// `infrastructure_postgres::atendimentos::mensagens::REMETENTE_BOT` (o worker
/// fala com o banco só por RPC, então não importa a crate de infra): é o que faz
/// o `data_postgres` derivar `gerado_por_ia = true` ao persistir, e o que mantém
/// `processar_mensagem_persistida` ignorando a resposta do bot no fluxo outbound.
const REMETENTE_BOT: &str = "bot";
/// Valor de `remetente` das mensagens enviadas por um atendente humano — o único
/// que `processar_mensagem_persistida` trata como envio outbound pendente.
const REMETENTE_ATENDENTE: &str = "atendente";

/// Um fluxo do tenant já formatado para o Responder: `chave` = "Setor - descrição"
/// (convenção da v1, casada pelo ia_engine) e `fluxo_id` (para mapear a decisão de
/// transferência de volta ao fluxo real).
#[derive(Clone)]
struct FluxoItem {
    chave: String,
    fluxo_id: i32,
}

/// Cache in-memory por tenant de um catálogo lido do `data_postgres` (plano 43,
/// entrega E3). Serve aos fluxos disponíveis (N6.3) e ao catálogo de intenções
/// (motor Jev), com TTL curto para não bater no banco a cada mensagem.
///
/// Sobre `moka::future::Cache`: no miss, N mensagens simultâneas do mesmo tenant
/// fazem UMA RPC (antes, com `Mutex<HashMap>`, eram N); falha da carga não é
/// gravada, então a próxima mensagem tenta de novo.
struct CachePorTenant<T> {
    inner: moka::future::Cache<Uuid, Arc<T>>,
}

// Manual: o `derive` exigiria `T: Clone`, e o que se clona aqui é só o handle.
impl<T> Clone for CachePorTenant<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T: Send + Sync + 'static> CachePorTenant<T> {
    /// TTL de `SMARTCORE_FLUXOS_CACHE_TTL_SEGUNDOS` (padrão 30 s).
    fn novo() -> Self {
        let ttl_secs = std::env::var("SMARTCORE_FLUXOS_CACHE_TTL_SEGUNDOS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30);
        Self::com_ttl(Duration::from_secs(ttl_secs))
    }

    fn com_ttl(ttl: Duration) -> Self {
        Self {
            inner: moka::future::Cache::builder()
                .max_capacity(10_000)
                .time_to_live(ttl)
                .build(),
        }
    }

    /// Valor do tenant no cache ou, no miss, o resultado de `carregar` — uma
    /// única carga em voo por tenant. `Err` não é gravado.
    async fn obter_ou_carregar<F, E>(&self, tenant: Uuid, carregar: F) -> Result<Arc<T>, Arc<E>>
    where
        F: std::future::Future<Output = Result<Arc<T>, E>>,
        E: Send + Sync + 'static,
    {
        self.inner.try_get_with(tenant, carregar).await
    }

    /// Descarta o valor do tenant, forçando a próxima leitura a ir ao
    /// `data_postgres`. Usado quando a chave da IA não casa: o cache de fluxos
    /// pode estar velho logo após a criação ou renomeação de um fluxo.
    async fn invalidar(&self, tenant: Uuid) {
        self.inner.invalidate(&tenant).await;
    }

    #[cfg(test)]
    async fn obter(&self, tenant: Uuid) -> Option<Arc<T>> {
        self.inner.get(&tenant).await
    }

    #[cfg(test)]
    async fn gravar(&self, tenant: Uuid, valor: Arc<T>) {
        self.inner.insert(tenant, valor).await;
    }
}

/// Fluxos disponíveis do tenant (N6.3).
type FluxosCache = CachePorTenant<Vec<FluxoItem>>;

/// Plano ia-engine-jev — o catálogo de intenções do tenant, completo (tag,
/// grupo, descrição, exemplo e comportamento), com o mesmo TTL do cache de
/// fluxos. O motor Jev precisa da descrição e do exemplo de cada opção para
/// separar intenções parecidas; o motor atual recebe só as tags.
type IntentsCache = CachePorTenant<Vec<ia_engine::client::IntentDefInput>>;

// O cliente de IA virou crate quando ganhou um segundo consumidor (a tela
// de testar pergunta, no runtime_api). O apelido preserva os caminhos
// `ia_engine::...` que o pipeline inteiro já usa.
use ia_client as ia_engine;
mod buffer_mensagens;
mod config_tenant;
mod mascara;
mod reanalise_midia;
mod scheduler;
mod transferencia_ia;

/// Escopos de um ator de SISTEMA (worker). O worker é um serviço interno confiável
/// que reage a eventos do barramento (não a um usuário final); as operações de
/// persistência/orquestração que ele dispara exigem escopos de escrita no
/// `data_postgres`. Usa-se o coringa `"*"` (acesso pleno intra-tenant) para não
/// acoplar o worker ao catálogo de escopos — o RLS do Postgres continua isolando
/// por `tenant_id` em todas as queries.
fn escopos_sistema() -> Vec<String> {
    vec!["*".to_string()]
}

/// Mascara um telefone para auditoria/log, preservando apenas os 4 últimos dígitos.
/// Evita expor PII completa na trilha de auditoria.
fn mascarar_telefone(phone: &str) -> String {
    let digitos: Vec<char> = phone.chars().collect();
    if digitos.len() <= 4 {
        return "*".repeat(digitos.len());
    }
    let visiveis: String = digitos[digitos.len() - 4..].iter().collect();
    format!("{}{}", "*".repeat(digitos.len() - 4), visiveis)
}

/// Prazo padrão das RPCs do worker. `SMARTCORE_WORKER_RPC_TIMEOUT_MS` (default 5000).
///
/// Subir este valor alonga o pior caso de um handler (várias RPCs em sequência), e o
/// pior caso precisa continuar abaixo de `transport::bus::MIN_IDLE_REPROCESSAMENTO_MS`
/// (120s) — senão o reprocessador da PEL reclama um evento ainda em voo e o bot
/// responde duas vezes.
fn prazo_rpc_padrao() -> Duration {
    static PRAZO: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *PRAZO.get_or_init(|| {
        let ms = std::env::var("SMARTCORE_WORKER_RPC_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|v| (500..=30_000).contains(v))
            .unwrap_or(5_000);
        Duration::from_millis(ms)
    })
}

/// Chama uma RPC síncrona (`method`) em `client`, propagando `traceparent`/`causation_id`
/// e os escopos de sistema do worker. Retorna o payload desserializado da resposta ou
/// um erro (inclui o corpo de erro do serviço remoto na mensagem).
pub(crate) async fn chamar_rpc(
    client: &transport::MuxClient,
    tenant_id: &str,
    method: &str,
    payload: serde_json::Value,
    causation_id: &str,
    traceparent: &str,
) -> anyhow::Result<serde_json::Value> {
    chamar_rpc_com_prazo(
        client,
        tenant_id,
        method,
        payload,
        causation_id,
        traceparent,
        prazo_rpc_padrao(),
    )
    .await
}

/// [`chamar_rpc`] com prazo explícito — para RPC que faz I/O externo além do
/// banco (ex.: P6, `BaixarFotoDoContato` consulta o provedor e baixa do CDN).
pub(crate) async fn chamar_rpc_com_prazo(
    client: &transport::MuxClient,
    tenant_id: &str,
    method: &str,
    payload: serde_json::Value,
    causation_id: &str,
    traceparent: &str,
    prazo: Duration,
) -> anyhow::Result<serde_json::Value> {
    chamar_rpc_bytes(
        client,
        tenant_id,
        method,
        serde_json::to_vec(&payload).unwrap_or_default(),
        causation_id,
        traceparent,
        prazo,
    )
    .await
}

/// Núcleo de [`chamar_rpc_com_prazo`] com o payload já serializado — permite
/// repetir uma chamada sem reserializar um payload grande (mídia em base64).
async fn chamar_rpc_bytes(
    client: &transport::MuxClient,
    tenant_id: &str,
    method: &str,
    payload: Vec<u8>,
    causation_id: &str,
    traceparent: &str,
    prazo: Duration,
) -> anyhow::Result<serde_json::Value> {
    let envelope = Envelope {
        tenant_id: tenant_id.to_string(),
        schema_version: 1,
        message_id: Uuid::now_v7().to_string(),
        causation_id: causation_id.to_string(),
        traceparent: traceparent.to_string(),
        occurred_at: chrono::Utc::now().timestamp_millis(),
        kind: MessageKind::Request as i32,
        method: method.to_string(),
        payload,
        error: None,
        auth_user_id: 0,
        auth_scopes: escopos_sistema(),
        auth_is_superuser: false,
        flow_permissions: vec![],
        user_agent: String::new(),
    };

    let resp = client.call(envelope, prazo).await?;
    if resp.kind == MessageKind::Error as i32 {
        let (mensagem, retryable) = resp
            .error
            .as_ref()
            .map(|e| (e.message.clone(), e.retryable))
            .unwrap_or_else(|| ("Erro desconhecido".to_string(), false));
        return Err(ErroRpc {
            metodo: method.to_string(),
            mensagem,
            retryable,
        }
        .into());
    }
    Ok(serde_json::from_slice(&resp.payload)?)
}

/// Erro devolvido pelo serviço chamado (envelope `Error`). O texto é o mesmo de
/// sempre ("RPC X falhou: …"); o tipo existe para quem chama saber, por
/// `downcast_ref`, se o serviço marcou o erro como transitório (`retryable`).
#[derive(Debug)]
pub(crate) struct ErroRpc {
    metodo: String,
    mensagem: String,
    retryable: bool,
}

impl std::fmt::Display for ErroRpc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RPC {} falhou: {}", self.metodo, self.mensagem)
    }
}

impl std::error::Error for ErroRpc {}

/// Se vale repetir a chamada: prazo expirado, ou erro que o próprio serviço
/// marcou como `retryable` (ex.: `AppError::Storage`, falha do R2). Conexão
/// caída e E/S ficam de fora: o `MuxClient` já reconecta e reenvia sozinho
/// (com backoff), e repetir por cima multiplicaria as esperas. Validação, quota
/// e erro de codec não mudam na repetição.
fn erro_transitorio(e: &anyhow::Error) -> bool {
    if let Some(t) = e.downcast_ref::<transport::error::TransportError>() {
        return matches!(t, transport::error::TransportError::Timeout);
    }
    e.downcast_ref::<ErroRpc>().is_some_and(|r| r.retryable)
}

/// Prazo da próxima tentativa: depois de prazo expirado, o dobro (teto de
/// 240 s) — a lentidão que cresce com o tamanho repetiria o mesmo estouro.
/// Depois de outro erro transitório, o mesmo prazo.
fn prazo_da_repeticao(prazo: Duration, e: &anyhow::Error) -> Duration {
    let expirou = matches!(
        e.downcast_ref::<transport::error::TransportError>(),
        Some(transport::error::TransportError::Timeout)
    );
    if expirou {
        (prazo * 2).min(Duration::from_secs(240))
    } else {
        prazo
    }
}

/// Esperas entre as tentativas do `PutFile` de mídia: duas repetições, curtas.
/// A chave do objeto é o hash do conteúdo, então repetir sobrescreve o mesmo
/// objeto no R2 — não duplica arquivo.
const BACKOFF_PUT_FILE_MIDIA: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(2)];

/// [`chamar_rpc_com_prazo`] com repetição em erro transitório
/// ([`erro_transitorio`]): uma tentativa inicial e uma repetição para cada
/// espera de `backoffs`; após prazo expirado o prazo dobra
/// ([`prazo_da_repeticao`]). Só para RPC idempotente — no `PutFile` o
/// data_storage põe em fila as chamadas da mesma chave, então a repetição não
/// sobe em paralelo com a anterior nem conta o uso duas vezes. O payload é
/// serializado uma vez; cada tentativa leva uma cópia dos bytes.
#[allow(clippy::too_many_arguments)]
async fn chamar_rpc_com_retentativa(
    client: &transport::MuxClient,
    tenant_id: &str,
    method: &str,
    payload: serde_json::Value,
    causation_id: &str,
    traceparent: &str,
    prazo: Duration,
    backoffs: &[Duration],
) -> anyhow::Result<serde_json::Value> {
    let corpo = serde_json::to_vec(&payload).unwrap_or_default();
    drop(payload);
    let mut prazo = prazo;
    let mut tentativa = 0usize;
    loop {
        let resultado = chamar_rpc_bytes(
            client,
            tenant_id,
            method,
            corpo.clone(),
            causation_id,
            traceparent,
            prazo,
        )
        .await;
        match resultado {
            Err(e) if tentativa < backoffs.len() && erro_transitorio(&e) => {
                let espera = backoffs[tentativa];
                tentativa += 1;
                let proximo_prazo = prazo_da_repeticao(prazo, &e);
                tracing::warn!(
                    metodo = method,
                    tentativa,
                    espera_ms = espera.as_millis() as u64,
                    prazo_ms = prazo.as_millis() as u64,
                    proximo_prazo_ms = proximo_prazo.as_millis() as u64,
                    erro = %e,
                    "RPC falhou com erro transitório; repetindo"
                );
                prazo = proximo_prazo;
                tokio::time::sleep(espera).await;
            }
            outro => return outro,
        }
    }
}

#[derive(Clone)]
struct AppState {
    /// Redis de CACHE (`REDIS_URL`). Só para estado efêmero do próprio worker —
    /// hoje, o lock de debounce. **Não** serve para publicar nada: quem escuta
    /// as publicações do worker (runtime_api, data_postgres) está no barramento.
    #[allow(dead_code)]
    redis_conn: Option<ConnectionManager>,
    /// Redis de BARRAMENTO (`REDIS_BUS_URL`). É por onde saem os eventos de
    /// realtime (`tenant:<id>:events`), que o `RealtimeManager` do runtime_api
    /// assina — ele conecta em `REDIS_BUS_URL` (grpc_web.rs, `serve`). Publicar
    /// no Redis de cache entregava a mensagem a um canal sem nenhum ouvinte.
    #[allow(dead_code)]
    bus_conn: Option<ConnectionManager>,
    audit_logger: observability::AuditLogger,
    pg_client: Arc<transport::MuxClient>,
    whatsapp_client: Arc<transport::MuxClient>,
    storage_client: Arc<transport::MuxClient>,
    ia_client: Arc<dyn ia_engine::IaEngineClient>,
    fluxos_cache: FluxosCache,
    /// Plano ia-engine-jev — o motor Jev (`SMARTCORE_IA_ENGINE_JEV_ENDPOINT`).
    /// `None` quando não configurado: todo tenant fica no motor atual.
    ia_client_jev: Option<Arc<dyn ia_engine::IaEngineClient>>,
    intents_cache: IntentsCache,
}

/// Os motores de IA de uma chamada: o que decide e, na sombra, o que só é
/// registrado para comparar.
struct MotoresIa {
    motor: config_tenant::Motor,
    decide: Arc<dyn ia_engine::IaEngineClient>,
    /// `llm` ou `jev`: quem de fato decidiu.
    decide_nome: &'static str,
    sombra: Option<Arc<dyn ia_engine::IaEngineClient>>,
}

/// Escolhe o motor do tenant (`motor_analise` na config publicada). Pedido de
/// Jev sem o serviço configurado cai no motor atual, com aviso: o bot não pode
/// parar por causa de uma variável de ambiente faltando.
async fn motores_do_tenant(state: &AppState, tenant: Uuid) -> MotoresIa {
    use config_tenant::Motor;
    let motor = config_tenant::motor(state.redis_conn.as_ref(), tenant).await;
    let atual = MotoresIa {
        motor,
        decide: state.ia_client.clone(),
        decide_nome: "llm",
        sombra: None,
    };
    match (motor, state.ia_client_jev.clone()) {
        (Motor::Llm, _) => atual,
        (Motor::Jev, Some(jev)) => MotoresIa {
            motor,
            decide: jev,
            decide_nome: "jev",
            sombra: None,
        },
        (Motor::Sombra, Some(jev)) => MotoresIa {
            sombra: Some(jev),
            ..atual
        },
        (_, None) => {
            tracing::warn!(
                motor = motor.nome(),
                "motor Jev pedido sem SMARTCORE_IA_ENGINE_JEV_ENDPOINT; usando o motor atual"
            );
            atual
        }
    }
}

/// Catálogo de intenções do tenant (`ListIntents`), com cache. Best-effort:
/// falha = catálogo vazio, e a análise segue sem intenções.
async fn carregar_intents(
    state: &AppState,
    tenant_uuid: Uuid,
    causation_id: &str,
    traceparent: &str,
) -> Arc<Vec<ia_engine::client::IntentDefInput>> {
    let carga = async {
        chamar_rpc(
            &state.pg_client,
            &tenant_uuid.to_string(),
            "ListIntents",
            serde_json::json!({}),
            causation_id,
            traceparent,
        )
        .await
        .map(|resp| Arc::new(intents_do_catalogo(&resp)))
    };
    match state
        .intents_cache
        .obter_ou_carregar(tenant_uuid, carga)
        .await
    {
        Ok(intents) => intents,
        // A falha não é gravada: a próxima mensagem tenta de novo.
        Err(e) => {
            tracing::warn!(erro = %e, "ListIntents falhou; seguindo sem intenções");
            Arc::new(Vec::new())
        }
    }
}

/// Intenções do `ListIntentsReply`, sem as que não têm tag.
fn intents_do_catalogo(resposta: &serde_json::Value) -> Vec<ia_engine::client::IntentDefInput> {
    let texto = |i: &serde_json::Value, chave: &str| {
        i.get(chave)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    resposta
        .get("intents")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|i| ia_engine::client::IntentDefInput {
                    tag: texto(i, "tag"),
                    grupo: texto(i, "grupo"),
                    descricao: texto(i, "descricao"),
                    exemplo: texto(i, "exemplo"),
                    comportamento: texto(i, "comportamento"),
                    campos_coleta: i
                        .get("campos_coleta")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|c| c.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                    max_perguntas: i.get("max_perguntas").and_then(|v| v.as_i64()).unwrap_or(0)
                        as i32,
                    apos_coleta: texto(i, "apos_coleta"),
                })
                .filter(|i| !i.tag.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Grava uma decisão da IA em `oraculo_decisao_ia` (sem texto de mensagem).
/// Best-effort: o registro serve à calibração e à comparação da sombra, não
/// pode atrasar nem derrubar a conversa.
async fn registrar_decisao_ia(
    state: &AppState,
    tenant_str: &str,
    payload: serde_json::Value,
    causation_id: &str,
    traceparent: &str,
) {
    if let Err(e) = chamar_rpc(
        &state.pg_client,
        tenant_str,
        "RegistrarDecisaoIa",
        payload,
        causation_id,
        traceparent,
    )
    .await
    {
        tracing::warn!(erro = %e, "falha ao registrar a decisão da IA");
    }
}

/// A decisão de uma resposta, no formato de `oraculo_decisao_ia`. Só ids,
/// números e nomes de sinal — nada do texto da conversa.
fn registro_da_resposta(
    atendimento_id: i32,
    motor: &str,
    vale: bool,
    r: &ia_engine::client::ResponderOutput,
    fluxo_id: Option<i32>,
) -> serde_json::Value {
    let motor = if r.motor.is_empty() {
        motor
    } else {
        r.motor.as_str()
    };
    serde_json::json!({
        "atendimento_id": atendimento_id,
        "etapa": "resposta",
        "motor": motor,
        "vale": vale,
        "modelo": r.modelo,
        "intencao": r.intencao_principal,
        "confianca_intencao": r.confianca_intencao,
        "decisao": r.decisao,
        "transferiu": r.transferir_atendimento,
        "motivo": r.motivo_transferencia,
        "regra_id": (r.regra_id > 0).then_some(r.regra_id),
        "fluxo_id": fluxo_id,
        "sinais": sinais_json(&r.sinais),
        "trechos_aprovados": r.trechos.iter().filter(|t| t.aprovado).map(|t| t.id.clone()).collect::<Vec<_>>(),
        "trechos_descartados": r.trechos.iter().filter(|t| !t.aprovado).map(|t| t.id.clone()).collect::<Vec<_>>(),
        "confiabilidade": r.confiabilidade,
        "tokens_entrada": r.uso.tokens_entrada,
        "requisicoes": r.uso.requisicoes,
        "duracao_ms": r.uso.duracao_ms,
        "ato": r.ato,
        "escalada": r.escalada,
        "problemas": r.problemas,
        "modelo_llm": r.modelo_llm,
        "etapas": etapas_json(&r.etapas),
        "campos_perguntados": r.campos_perguntados,
    })
}

/// As etapas do motor Jev como objeto `etapa → ms` (a mesma etapa repetida
/// soma: duas conferências, por exemplo).
fn etapas_json(etapas: &[ia_engine::client::EtapaOutput]) -> serde_json::Value {
    let mut mapa = serde_json::Map::new();
    for e in etapas {
        let atual = mapa.get(&e.etapa).and_then(|v| v.as_i64()).unwrap_or(0);
        mapa.insert(e.etapa.clone(), serde_json::json!(atual + e.ms));
    }
    serde_json::Value::Object(mapa)
}

/// O texto que vira vetor na busca da base. Mensagem curta ("e em lona?",
/// "500") não tem assunto sozinha: vai junto a última fala do atendente,
/// que é a pergunta que ela responde.
fn texto_para_busca(mensagem: &str, historico: &[ia_engine::ChatTurnInput]) -> String {
    if mensagem.split_whitespace().count() > 4 {
        return mensagem.to_string();
    }
    match historico.iter().rev().find(|t| t.role == "ai") {
        Some(t) => {
            let contexto: String = t.conteudo.chars().take(300).collect();
            format!("{contexto}\n{mensagem}")
        }
        None => mensagem.to_string(),
    }
}

/// A decisão de uma análise, no formato de `oraculo_decisao_ia`.
fn registro_da_analise(
    atendimento_id: i32,
    motor: &str,
    vale: bool,
    a: &ia_engine::client::AnalyseOutput,
) -> serde_json::Value {
    let motor = if a.motor.is_empty() {
        motor
    } else {
        a.motor.as_str()
    };
    let (intencao, confianca) = if a.intent_principal.is_empty() {
        a.intents
            .first()
            .map(|i| (i.tipo.clone(), i.confianca))
            .unwrap_or_default()
    } else {
        (a.intent_principal.clone(), a.confianca_principal)
    };
    let mut sinais: Vec<serde_json::Value> = a
        .intents
        .iter()
        .map(
            |i| serde_json::json!({ "nome": format!("intencao:{}", i.tipo), "valor": i.confianca }),
        )
        .collect();
    sinais.extend(
        a.intents_a_revisar
            .iter()
            .map(|t| serde_json::json!({ "nome": format!("a_revisar:{t}") })),
    );
    serde_json::json!({
        "atendimento_id": atendimento_id,
        "etapa": "analise",
        "motor": motor,
        "vale": vale,
        "modelo": a.modelo,
        "intencao": intencao,
        "confianca_intencao": confianca,
        "decisao": if a.intents_a_revisar.is_empty() { "automatica" } else { "a_revisar" },
        "sinais": sinais,
        "tokens_entrada": a.uso.tokens_entrada,
        "requisicoes": a.uso.requisicoes,
        "duracao_ms": a.uso.duracao_ms,
    })
}

fn sinais_json(sinais: &[ia_engine::client::SinalOutput]) -> Vec<serde_json::Value> {
    sinais
        .iter()
        .map(|s| serde_json::json!({ "nome": s.nome, "valor": s.valor, "limiar": s.limiar }))
        .collect()
}

/// Carrega os fluxos disponíveis do tenant (via `ListarFluxosDoTenant` no
/// data_postgres), com cache TTL curto por tenant. Best-effort: se a RPC falhar ou o
/// tenant não tiver fluxos, devolve lista vazia — o bot segue sem transferência (N6.3).
async fn carregar_fluxos_disponiveis(
    state: &AppState,
    tenant_uuid: Uuid,
    causation_id: &str,
    traceparent: &str,
) -> Arc<Vec<FluxoItem>> {
    let carga = async {
        chamar_rpc(
            &state.pg_client,
            &tenant_uuid.to_string(),
            "ListarFluxosDoTenant",
            serde_json::json!({}),
            causation_id,
            traceparent,
        )
        .await
        .map(|resp| Arc::new(fluxos_da_resposta(&resp)))
    };
    match state
        .fluxos_cache
        .obter_ou_carregar(tenant_uuid, carga)
        .await
    {
        Ok(fluxos) => fluxos,
        // A falha não é gravada: a próxima mensagem tenta de novo.
        Err(e) => {
            tracing::warn!(erro = %e, "ListarFluxosDoTenant falhou; seguindo sem fluxos");
            Arc::new(Vec::new())
        }
    }
}

/// Fluxos do `ListarFluxosDoTenantReply` no formato do Responder.
fn fluxos_da_resposta(resp: &serde_json::Value) -> Vec<FluxoItem> {
    let mut itens = Vec::new();
    if let Some(arr) = resp.get("fluxos").and_then(|v| v.as_array()) {
        for f in arr {
            let Some(fluxo_id) = f.get("id").and_then(|v| v.as_i64()) else {
                continue;
            };
            let setor = f.get("setor").and_then(|v| v.as_str()).unwrap_or_default();
            // Descrição do fluxo compõe a chave "Setor - descrição"; na falta dela,
            // usa o nome do fluxo para o setor não ficar sem qualificador.
            let descricao = f
                .get("descricao")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| f.get("nome").and_then(|v| v.as_str()))
                .unwrap_or_default();
            itens.push(FluxoItem {
                chave: format!("{setor} - {descricao}"),
                fluxo_id: fluxo_id as i32,
            });
        }
    }
    itens
}

/// Aplica a transferência de fluxo decidida pela IA (N6.3): mapeia a chave devolvida em
/// `fluxo_transferencia` de volta ao `fluxo_id` e chama `TransferirAtendimentoParaFluxo`
/// no data_postgres. Best-effort: qualquer falha só significa "sem transferência", nunca
/// trava o atendimento. Audita `atendimento.transferido_por_ia` quando efetiva.
///
/// P4 (correcoes-app-windows-flutter): o casamento ignora caixa, espaços e acentos
/// (`transferencia_ia::buscar_fluxo`); chave que não casa invalida o cache de fluxos
/// do tenant e tenta UMA vez com a lista recarregada. Todo desfecho fica no span
/// `ia.transferencia` e em `smartcore_transferencia_ia_total{resultado,motor}`. A
/// chave crua da IA nunca vai para o log: pode ecoar texto do contato.
#[allow(clippy::too_many_arguments)]
#[tracing::instrument(
    skip_all,
    name = "ia.transferencia",
    fields(
        tenant_id = %tenant_uuid,
        atendimento_id = atendimento_id,
        trace_id = %trace_id_de(traceparent),
        motor = tracing::field::Empty,
        resultado = tracing::field::Empty,
        motivo = tracing::field::Empty,
        fluxos_disponiveis = fluxos.len(),
    )
)]
async fn aplicar_transferencia_ia(
    state: &AppState,
    tenant_uuid: Uuid,
    atendimento_id: i32,
    fluxos: &[FluxoItem],
    fluxo_transferencia: &str,
    detalhes: serde_json::Value,
    causation_id: &str,
    traceparent: &str,
) {
    use transferencia_ia::{buscar_fluxo, registrar_resultado, ResultadoTransferencia};

    let span = tracing::Span::current();
    let motor = transferencia_ia::motor_rotulo(
        detalhes
            .get("motor")
            .and_then(|v| v.as_str())
            .unwrap_or_default(),
    );
    span.record("motor", motor);
    // `motivo` é nome de regra ou de sinal (motor Jev); no motor atual vem vazio.
    if let Some(motivo) = detalhes
        .get("motivo")
        .and_then(|v| v.as_str())
        .filter(|m| !m.is_empty())
    {
        span.record("motivo", motivo);
    }

    // Casa com a lista usada na resposta; se não casar, o cache pode estar velho
    // (fluxo criado/renomeado há pouco): descarta e tenta uma vez com a lista nova.
    let recarregados;
    let item = match buscar_fluxo(fluxos, fluxo_transferencia) {
        Some(item) => item,
        None => {
            state.fluxos_cache.invalidar(tenant_uuid).await;
            recarregados =
                carregar_fluxos_disponiveis(state, tenant_uuid, causation_id, traceparent).await;
            span.record("fluxos_disponiveis", recarregados.len());
            match buscar_fluxo(&recarregados, fluxo_transferencia) {
                Some(item) => item,
                None => {
                    registrar_resultado(ResultadoTransferencia::FluxoDesconhecido, motor);
                    tracing::warn!(
                        atendimento_id,
                        resultado = ResultadoTransferencia::FluxoDesconhecido.as_str(),
                        fluxos_disponiveis = recarregados.len(),
                        "IA indicou transferência para fluxo desconhecido ou ambíguo; sem transferência"
                    );
                    return;
                }
            }
        }
    };

    let resp = match chamar_rpc(
        &state.pg_client,
        &tenant_uuid.to_string(),
        "TransferirAtendimentoParaFluxo",
        serde_json::json!({ "atendimento_id": atendimento_id, "fluxo_id": item.fluxo_id }),
        causation_id,
        traceparent,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            registrar_resultado(ResultadoTransferencia::RpcFalhou, motor);
            tracing::warn!(
                atendimento_id,
                resultado = ResultadoTransferencia::RpcFalhou.as_str(),
                fluxo_id = item.fluxo_id,
                erro = %e,
                "TransferirAtendimentoParaFluxo falhou; atendimento segue no fluxo atual"
            );
            return;
        }
    };

    if !resp
        .get("transferido")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        registrar_resultado(ResultadoTransferencia::NaoEfetivada, motor);
        tracing::warn!(
            atendimento_id,
            resultado = ResultadoTransferencia::NaoEfetivada.as_str(),
            fluxo_id = item.fluxo_id,
            recusa = resp
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("desconhecido"),
            "transferência por IA não efetivada"
        );
        return;
    }
    registrar_resultado(ResultadoTransferencia::Aplicada, motor);

    // Auditoria: SEM conteúdo da conversa — só ids/fluxo destino.
    //
    // `atendente_id` entra porque a transferência agora atribui (D2), e "para
    // quem foi" é a pergunta que se faz quando uma conversa some da vista de
    // quem esperava por ela. Nulo significa fila sem ninguém disponível.
    //
    // Plano ia-engine-jev: com o motor Jev, a trilha diz também POR QUE —
    // o motivo (nome da regra do tenant ou do sinal), os sinais medidos com o
    // limiar comparado, o motor e o modelo. No motor atual esses campos vêm
    // vazios: ele não sabe dizer por que transferiu.
    let mut contexto = serde_json::json!({
        "atendimento_id": atendimento_id,
        "fluxo_id": item.fluxo_id,
        "etapa_id": resp.get("etapa_id"),
        "atendente_id": resp.get("atendente_id"),
    });
    if let (Some(base), serde_json::Value::Object(extra)) = (contexto.as_object_mut(), detalhes) {
        base.extend(extra);
    }
    state.audit_logger.info(
        tenant_uuid,
        "atendimento.transferido_por_ia",
        "Atendimento transferido automaticamente pela IA para outro fluxo",
        contexto,
        None,
        None,
        Some(causation_id.to_string()),
    );

    // Realtime: notifica o tenant sobre a movimentação no Kanban (mesmo padrão da
    // política automática de ticket/Kanban).
    if let Some(ref bus_conn) = state.bus_conn {
        let channel = format!("tenant:{tenant_uuid}:events");
        let event_payload = serde_json::json!({
            "event_type": "kanban.movido",
            "tenant_id": tenant_uuid.to_string(),
            "payload": {
                "atendimento_id": atendimento_id,
                "fluxo_id": item.fluxo_id,
                "etapa_id": resp.get("etapa_id"),
                "etapa_nome": resp.get("etapa_nome"),
                "atendente_id": resp.get("atendente_id"),
                "atendente_nome": resp.get("atendente_nome"),
            }
        });
        let mut conn = bus_conn.clone();
        let payload_str = event_payload.to_string();
        let _: Result<u32, _> = redis::cmd("PUBLISH")
            .arg(&channel)
            .arg(&payload_str)
            .query_async(&mut conn)
            .await;
    }

    // B5 (D6) — e avisa quem recebeu. Sem isso a atribuição do rodízio era
    // silenciosa: a conversa mudava de dono e o dono novo só descobria olhando
    // o quadro.
    if let Some(payload) = payload_da_atribuicao(atendimento_id, &resp) {
        publicar_realtime(state, tenant_uuid, "atendimento.atribuido", payload).await;
    }
}

/// B5 (D6) — o aviso de "esta conversa agora é sua".
///
/// Vai no canal do tenant, e não num canal por atendente: o cartão do quadro já
/// mostra a quem cada conversa está atribuída para todo mundo que vê o quadro,
/// então quem recebeu não é segredo entre colegas — e um canal por atendente
/// mudaria o `RealtimeManager` inteiro para proteger o que já é público. O
/// cliente filtra pelo `usuario_id`.
///
/// `None` quando não houve atribuição, ou quando o atendente não tem login: sem
/// sessão, não há quem avisar. Sem auditoria, de propósito — o evento auditável
/// é a atribuição, já registrada em `atendimento.transferido_por_ia`. Sem
/// conteúdo da conversa.
fn payload_da_atribuicao(
    atendimento_id: i32,
    resp: &serde_json::Value,
) -> Option<serde_json::Value> {
    let atendente_id = resp.get("atendente_id").and_then(|v| v.as_i64())?;
    let usuario_id = resp.get("atendente_usuario_id").and_then(|v| v.as_i64())?;
    tracing::info!(
        atendimento_id,
        atendente_id,
        "avisando o atendente da atribuição"
    );
    Some(serde_json::json!({
        "atendimento_id": atendimento_id,
        "atendente_id": atendente_id,
        "usuario_id": usuario_id,
        "fluxo_nome": resp.get("fluxo_nome"),
    }))
}

/// O que a IA devolveu, com o número que decide.
///
/// Antes desta struct a função devolvia só o texto, e a `confiabilidade` que o
/// `ia_engine` calcula era descartada na mesma linha — `oraculo_mensagem.
/// confianca_resposta` ficava sempre nulo em produção. Sem histórico não há como
/// calibrar limiar nenhum, então **gravar vem antes de decidir**: este passo só
/// mede; o veto por faixa é o passo seguinte, com dado real na mão.
struct RespostaIa {
    texto: String,
    /// 0..1. O `ia_engine` sempre a devolve; guardamos como veio.
    confianca: f64,
    /// B4 — a resposta terminou em transferência (pedida pelo LLM ou pelo
    /// veto do tenant).
    transferida: bool,
    /// Plano ia-engine-jev — quem decidiu (`llm` | `jev`) e com qual versão.
    motor: String,
    modelo: String,
    /// Como o motor Jev decidiu (automatica | transferida | sem_info |
    /// a_revisar | barrada | reserva); vazio no motor atual.
    decisao_motor: String,
    /// Motor Jev: o ato decidido e se a redação subiu para o modelo maior.
    ato: String,
    escalada: bool,
}

/// B4 (D1, passo 2) — como a resposta do bot foi decidida.
///
/// Não muda o que o contato recebe: é o registro que falta para calibrar os
/// limiares com dado real. `degradada` é o texto de fallback, que não veio da
/// IA; `revisao` é a faixa entre o veto e a confiança automática — a resposta
/// saiu, mas vale alguém olhar.
fn decisao_da_resposta(
    confianca: Option<f64>,
    transferida: bool,
    minima_automatica: f64,
) -> &'static str {
    match confianca {
        None => "degradada",
        Some(_) if transferida => "transferida",
        Some(c) if c < minima_automatica => "revisao",
        Some(_) => "automatica",
    }
}

/// Vetor do texto de busca, ou vazio quando o provedor de embeddings falha.
///
/// Sem a base a resposta ainda é útil: o cliente é atendido com o histórico e os
/// dados da empresa, e o motor já sabe dizer que não encontrou. A falha fica no
/// aviso e em `smartcore_ia_sem_base_total`.
async fn embedding_da_busca(
    state: &AppState,
    tenant_id: &str,
    texto: String,
    traceparent: &str,
) -> Vec<f32> {
    let pedido = ia_engine::EmbedInput {
        tenant_id: tenant_id.to_string(),
        textos: vec![texto],
    };
    match state.ia_client.embed(pedido, traceparent).await {
        Ok(saida) => saida.embeddings.into_iter().next().unwrap_or_default(),
        Err(e) => {
            tracing::warn!(erro = %e, "embedding da busca falhou; respondendo sem a base");
            observability::usage_metrics::registrar_resposta_sem_base();
            Vec::new()
        }
    }
}

/// Orquestra a resposta via IA (fase N2.5): resolve a config do tenant, embeda a
/// mensagem, compõe o contexto de RAG (`data_postgres.QueryCompose`) e chama
/// `ia_engine.Responder`. Passos de RAG/histórico são best-effort — só falham a
/// chamada inteira se a config ou o responder falharem; a barreira de bot
/// (`processar_mensagem_recebida`) decide o fallback textual em caso de erro.
///
/// `skip_all` + `fields` explícitos: a mensagem do usuário é PII e nunca entra no
/// span; só ids de correlação (`tenant_id`/`atendimento_id`) e a confiança, que é
/// número e não revela conteúdo.
#[allow(clippy::too_many_arguments)]
#[tracing::instrument(
    skip_all,
    name = "ia.responder",
    fields(
        tenant_id = %tenant_uuid,
        atendimento_id = atendimento_id,
        fluxos_count = tracing::field::Empty,
        campos_pendentes_count = tracing::field::Empty,
        confianca = tracing::field::Empty,
        motor = tracing::field::Empty,
        modelo = tracing::field::Empty,
        transferida = tracing::field::Empty,
        motivo = tracing::field::Empty,
        llm_chamada = tracing::field::Empty,
        ato = tracing::field::Empty,
        escalada = tracing::field::Empty,
        requisicoes = tracing::field::Empty,
        trechos_count = tracing::field::Empty,
        rodadas_coleta = tracing::field::Empty,
    )
)]
async fn responder_via_ia(
    state: &AppState,
    tenant_uuid: Uuid,
    atendimento_id: i32,
    mensagem_id: Option<i32>,
    mensagens_origem_ids: &[i32],
    mensagem_texto: &str,
    causation_id: &str,
    traceparent: &str,
) -> anyhow::Result<RespostaIa> {
    let tenant_id_str = tenant_uuid.to_string();

    // 1. Config de IA do tenant (LLM + embeddings provider/api_key), resolvida
    // pelo data_postgres (TenantConfigCache, api_key descriptografada).
    let config_resp = chamar_rpc(
        &state.pg_client,
        &tenant_id_str,
        "ResolverConfigIa",
        serde_json::json!({}),
        causation_id,
        traceparent,
    )
    .await?;
    // O que o ia_engine precisa (provedor, modelo, api_key, prompts, persona,
    // thresholds) ele lê direto do Redis, publicado pelo data_postgres — não
    // trafega mais no request (ver gerenciamento_configuracoes_ia.md). Aqui fica
    // só o que é decisão DO WORKER: o limiar de distância do RAG, usado no
    // QueryCompose logo abaixo.
    let vector_distance_threshold = config_resp
        .get("vector_distance_threshold")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.3);

    // Motor do tenant antes da busca: o Jev julga cada trecho, então recebe
    // mais candidatos (10) e reordena; a LLM do motor atual segue com 3.
    let motores = motores_do_tenant(state, tenant_uuid).await;
    let usa_jev = motores.motor != config_tenant::Motor::Llm;
    let chunk_top_k: usize = if usa_jev { 10 } else { 3 };

    // 2. Histórico recente — best-effort (uma falha só significa responder sem
    // histórico, não aborta a resposta). Vem antes do embedding: mensagem
    // curta é buscada junto com a última fala do atendente.
    let mut historico = Vec::new();
    if let Ok(thread_resp) = chamar_rpc(
        &state.pg_client,
        &tenant_id_str,
        "GetThread",
        serde_json::json!({ "atendimento_id": atendimento_id, "limit": 10 }),
        causation_id,
        traceparent,
    )
    .await
    {
        if let Some(mensagens) = thread_resp.get("mensagens").and_then(|v| v.as_array()) {
            for m in mensagens {
                let remetente = m.get("remetente").and_then(|v| v.as_str()).unwrap_or("");
                let conteudo = m.get("conteudo").and_then(|v| v.as_str()).unwrap_or("");
                if conteudo.is_empty() {
                    continue;
                }
                let role = if remetente == REMETENTE_ATENDENTE || remetente == REMETENTE_BOT {
                    "ai"
                } else {
                    "human"
                };
                historico.push(ia_engine::ChatTurnInput {
                    role: role.to_string(),
                    conteudo: conteudo.to_string(),
                });
            }
        }
    }

    // 3. Embedding do texto de busca (necessário para o RAG).
    let query_embedding = embedding_da_busca(
        state,
        &tenant_id_str,
        mascara::mascarar_para_busca(&texto_para_busca(mensagem_texto, &historico)),
        traceparent,
    )
    .await;

    // 4. RAG via data_postgres.QueryCompose — best-effort: uma falha aqui não
    // aborta a resposta, só segue sem contexto de treinamento.
    let mut dados_treinamento = String::new();
    // Plano ia-engine-jev: o motor Jev julga cada trecho sozinho, então eles
    // viajam também separados (com id), e o comportamento à parte. O texto
    // colado da LLM do motor atual continua com os 3 mais próximos, mesmo
    // na sombra (que recebe os 10 separados).
    let mut trechos: Vec<ia_engine::client::TrechoInput> = Vec::new();
    let mut comportamento = String::new();
    if !query_embedding.is_empty() {
        let qc_payload = serde_json::json!({
            "query_embedding": query_embedding,
            "distance_threshold": vector_distance_threshold,
            "chunk_top_k": chunk_top_k,
        });
        match chamar_rpc(
            &state.pg_client,
            &tenant_id_str,
            "QueryCompose",
            qc_payload,
            causation_id,
            traceparent,
        )
        .await
        {
            Ok(resp) => {
                let mut partes: Vec<String> = Vec::new();
                if let Some(c) = resp.get("comportamento").and_then(|v| v.as_str()) {
                    partes.push(c.to_string());
                    comportamento = c.to_string();
                }
                if let Some(docs) = resp.get("documentos").and_then(|v| v.as_array()) {
                    for d in docs {
                        if let Some(c) = d.get("conteudo").and_then(|v| v.as_str()) {
                            if trechos.len() < 3 {
                                partes.push(c.to_string());
                            }
                            trechos.push(ia_engine::client::TrechoInput {
                                id: d
                                    .get("id")
                                    .and_then(|v| v.as_i64())
                                    .unwrap_or(0)
                                    .to_string(),
                                conteudo: c.to_string(),
                                distancia: d
                                    .get("distancia")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0),
                            });
                        }
                    }
                }
                dados_treinamento = partes.join("\n\n");
            }
            Err(e) => tracing::warn!("QueryCompose falhou (seguindo sem RAG): {:?}", e),
        }
    }

    // 4a. Rodadas de coleta já feitas no atendimento (motor Jev): a regra
    // "uma rodada só" é contada aqui. Best-effort: falha = 0.
    let rodadas_coleta = if usa_jev {
        chamar_rpc(
            &state.pg_client,
            &tenant_id_str,
            "ObterRodadasColeta",
            serde_json::json!({ "atendimento_id": atendimento_id }),
            causation_id,
            traceparent,
        )
        .await
        .ok()
        .and_then(|v| v.get("rodadas").and_then(|r| r.as_i64()))
        .unwrap_or(0) as i32
    } else {
        0
    };

    // 4b. Fluxos disponíveis do tenant (N6.3): dá ao Responder o catálogo para
    // decidir transferência. Best-effort/cacheado; lista vazia = sem transferência.
    let fluxos = carregar_fluxos_disponiveis(state, tenant_uuid, causation_id, traceparent).await;
    let fluxos_kv: Vec<(String, String)> = fluxos
        .iter()
        .map(|f| (f.chave.clone(), f.fluxo_id.to_string()))
        .collect();

    // 4c. Campos personalizados do atendimento (N6.3). Já foi input-only,
    // porque o `ResponderResponse` não tinha por onde devolver o extraído — a
    // IA perguntava, o cliente respondia, e o valor sumia. O write-back existe
    // desde o C1 e acontece depois da resposta, mais abaixo.
    //
    // Best-effort na leitura também: falhar aqui é seguir sem campos, não
    // deixar o cliente sem resposta.
    let (campos_coletados, campos_pendentes) = match chamar_rpc(
        &state.pg_client,
        &tenant_id_str,
        "ResolverCamposAtendimento",
        serde_json::json!({ "atendimento_id": atendimento_id }),
        causation_id,
        traceparent,
    )
    .await
    {
        Ok(resp) => {
            let coletados = resp
                .get("coletados")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|c| {
                            Some(ia_engine::client::CampoColetadoInput {
                                slug: c.get("slug")?.as_str()?.to_string(),
                                nome: c.get("nome")?.as_str()?.to_string(),
                                valor: c.get("valor")?.as_str()?.to_string(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let pendentes = resp
                .get("pendentes")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|c| {
                            Some(ia_engine::client::CampoPendenteInput {
                                slug: c.get("slug")?.as_str()?.to_string(),
                                nome: c.get("nome")?.as_str()?.to_string(),
                                descricao: c.get("descricao")?.as_str()?.to_string(),
                                hint: c.get("hint")?.as_str()?.to_string(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            (coletados, pendentes)
        }
        Err(e) => {
            tracing::warn!(erro = %e, "ResolverCamposAtendimento falhou; seguindo sem campos");
            (Vec::new(), Vec::new())
        }
    };

    let span = tracing::Span::current();
    span.record("fluxos_count", fluxos.len());
    span.record("campos_pendentes_count", campos_pendentes.len());
    span.record("trechos_count", trechos.len());
    span.record("rodadas_coleta", rodadas_coleta);

    // 5. Gera a resposta. Motor atual: structured output + score triádico +
    // safety-net dentro do ia_engine. Motor Jev: leitura única, ato decidido em
    // código, LLM só redige e o Jev confere — tudo dentro do ia_engine_jev.
    let intents = if motores.motor == config_tenant::Motor::Llm {
        Vec::new()
    } else {
        carregar_intents(state, tenant_uuid, causation_id, traceparent)
            .await
            .as_ref()
            .clone()
    };
    let entrada = ia_engine::ResponderInput {
        tenant_id: tenant_id_str.clone(),
        atendimento_id: atendimento_id.to_string(),
        mensagem: mensagem_texto.to_string(),
        historico,
        fluxos_disponiveis: fluxos_kv,
        dados_treinamento,
        campos_coletados,
        campos_pendentes,
        intents,
        trechos,
        comportamento,
        somente_decisao: false,
        rodadas_coleta,
    };

    // Sombra: o Jev decide ao lado — só leitura, ato e trechos, sem LLM e com
    // prioridade baixa na vazão da conta — e fica o registro da decisão dele,
    // para comparar com a do motor atual.
    if let Some(sombra) = motores.sombra.clone() {
        let st = state.clone();
        let entrada_sombra = ia_engine::ResponderInput {
            somente_decisao: true,
            ..entrada.clone()
        };
        let tp = traceparent.to_string();
        let causa = causation_id.to_string();
        let tenant = tenant_id_str.clone();
        let fluxos_sombra = fluxos.clone();
        tokio::spawn(async move {
            match sombra.responder(entrada_sombra, &tp).await {
                Ok(r) => {
                    let fluxo_id =
                        transferencia_ia::buscar_fluxo(&fluxos_sombra, &r.fluxo_transferencia)
                            .map(|f| f.fluxo_id);
                    let registro = registro_da_resposta(atendimento_id, "jev", false, &r, fluxo_id);
                    registrar_decisao_ia(&st, &tenant, registro, &causa, &tp).await;
                }
                Err(e) => tracing::warn!(erro = %e, "motor Jev (sombra) falhou na resposta"),
            }
        });
    }

    let resposta = motores
        .decide
        .responder(entrada, traceparent)
        .await
        .map_err(|e| anyhow::anyhow!("ia_engine.Responder falhou: {e}"))?;

    let fluxo_destino =
        transferencia_ia::buscar_fluxo(&fluxos, &resposta.fluxo_transferencia).map(|f| f.fluxo_id);
    if motores.motor != config_tenant::Motor::Llm {
        let registro = registro_da_resposta(
            atendimento_id,
            motores.decide_nome,
            true,
            &resposta,
            fluxo_destino,
        );
        registrar_decisao_ia(state, &tenant_id_str, registro, causation_id, traceparent).await;
    }

    // N6.3: quando a IA decide transferir e devolve um fluxo válido, move o atendimento
    // para o fluxo/etapa certos. Best-effort — nunca falha a resposta ao usuário.
    // P4: a decisão de transferir sem fluxo (lista de fluxos vazia) também entra, para
    // sair como `fluxo_desconhecido` no span/métrica em vez de sumir sem rastro.
    if resposta.transferir_atendimento {
        let detalhes = serde_json::json!({
            "motivo": resposta.motivo_transferencia,
            "regra_id": (resposta.regra_id > 0).then_some(resposta.regra_id),
            "sinais": sinais_json(&resposta.sinais),
            "motor": if resposta.motor.is_empty() { motores.decide_nome } else { resposta.motor.as_str() },
            "modelo": resposta.modelo,
        });
        aplicar_transferencia_ia(
            state,
            tenant_uuid,
            atendimento_id,
            &fluxos,
            &resposta.fluxo_transferencia,
            detalhes,
            causation_id,
            traceparent,
        )
        .await;
    }

    // A conferência reprovou a primeira redação e ela subiu para o modelo de
    // escalada. É o que mostra onde o prompt ou o modelo pequeno falham. Sem
    // conteúdo: só os nomes dos problemas e o desfecho.
    if resposta.escalada {
        state.audit_logger.info(
            tenant_uuid,
            "bot.resposta_escalada",
            "A conferência reprovou a resposta; ela foi refeita no modelo de escalada",
            serde_json::json!({
                "atendimento_id": atendimento_id,
                "decisao": resposta.decisao,
                "problemas": resposta.problemas,
                "modelo_llm": resposta.modelo_llm,
            }),
            None,
            None,
            Some(causation_id.to_string()),
        );
    }

    // Motor Jev valendo (não a reserva): a rodada de coleta e a análise da
    // mesma leitura. Em background: a resposta ao cliente não espera o banco.
    if resposta.motor == "jev" && resposta.decisao != "reserva" {
        if !resposta.campos_perguntados.is_empty() {
            let st = state.clone();
            let tenant = tenant_id_str.clone();
            let campos = resposta.campos_perguntados.clone();
            let (causa, tp) = (causation_id.to_string(), traceparent.to_string());
            tokio::spawn(async move {
                if let Err(e) = chamar_rpc(
                    &st.pg_client,
                    &tenant,
                    "RegistrarRodadaColeta",
                    serde_json::json!({ "atendimento_id": atendimento_id, "campos": campos }),
                    &causa,
                    &tp,
                )
                .await
                {
                    tracing::warn!(erro = %e, "falha ao registrar a rodada de coleta");
                }
            });
        }
        match (resposta.analise.clone(), mensagem_id) {
            (Some(analise), Some(mensagem_id)) => {
                let st = state.clone();
                let tenant = tenant_id_str.clone();
                let (causa, tp) = (causation_id.to_string(), traceparent.to_string());
                tokio::spawn(async move {
                    // O kill-switch da análise prévia do tenant vale aqui
                    // também: desligada, só o tom é gravado.
                    let (anexar, _) =
                        config_tenant::analise_previa(st.redis_conn.as_ref(), tenant_uuid)
                            .await
                            .unwrap_or((true, Vec::new()));
                    gravar_analise(
                        &st,
                        tenant_uuid,
                        &tenant,
                        atendimento_id,
                        mensagem_id,
                        &analise,
                        "jev",
                        anexar,
                        &causa,
                        &tp,
                    )
                    .await;
                });
            }
            (Some(_), None) => {
                tracing::debug!("análise do motor Jev sem mensagem para anexar");
            }
            _ => {}
        }
    }

    // C1 — fecha o laço: o que a IA extraiu vira valor na ficha.
    //
    // Depois de responder, e best-effort: se a gravação falhar, o cliente já
    // recebeu a resposta e o campo volta a ser perguntado adiante. Derrubar a
    // conversa por causa da ficha inverteria as prioridades.
    //
    // As guardas (slug do catálogo, tipo, piso de confiança, humano no
    // caminho) estão no `data_postgres`: aqui só se repassa o que o modelo
    // devolveu, sem filtrar — filtrar em dois lugares faria os contadores do
    // log mentirem sobre o que a IA de fato mandou.
    if !resposta.campos_extraidos.is_empty() {
        let campos: Vec<serde_json::Value> = resposta
            .campos_extraidos
            .iter()
            .map(|c| {
                serde_json::json!({
                    "slug": c.slug,
                    "valor_json": c.valor_json,
                    "confianca": c.confianca,
                    "frase_origem": c.frase_origem,
                })
            })
            .collect();
        match chamar_rpc(
            &state.pg_client,
            &tenant_id_str,
            "GravarCamposExtraidos",
            serde_json::json!({
                "atendimento_id": atendimento_id,
                "campos": campos,
                // A última segue por compatibilidade com `data_postgres`
                // antigo; a rajada inteira é o que a IA leu (V3).
                "mensagem_origem_id": mensagem_id,
                "mensagens_origem_ids": mensagens_origem_ids,
            }),
            causation_id,
            traceparent,
        )
        .await
        {
            // P10 — a v1 publicava `custom_field.updated` quando a extração
            // gravava algo, e a ficha aberta se atualizava sozinha. A v2 gravava
            // em silêncio: o atendente só via o campo preenchido reabrindo o
            // cartão. Só publica quando houve gravação — o caso comum (nada
            // novo) não pode acordar todas as telas do tenant.
            Ok(resumo) => {
                let gravados = resumo.get("gravados").and_then(|v| v.as_u64()).unwrap_or(0);
                if gravados > 0 {
                    publicar_realtime(
                        state,
                        tenant_uuid,
                        "atendimento.campos_atualizados",
                        serde_json::json!({
                            "atendimento_id": atendimento_id,
                            "gravados": gravados,
                        }),
                    )
                    .await;
                }
            }
            Err(e) => {
                tracing::warn!(erro = %e, "GravarCamposExtraidos falhou; a ficha segue sem o valor");
            }
        }
    }

    // A confiança entra no span: é número, não revela conteúdo, e é o que
    // permitirá calibrar os limiares antes de ligar o veto.
    span.record("smartcore_ia_response_confidence", resposta.confiabilidade);
    // Reserva do motor Jev: quem escreveu e decidiu foi a LLM com schema, e a
    // confiança está na escala dela (cosseno). Marcar "jev" na mensagem e na
    // `resposta_apoiada` misturaria as escalas que o `motor` existe para
    // separar; o fato de ter caído na reserva segue em `decisao_motor`.
    let motor = if resposta.decisao == "reserva" {
        "llm".to_string()
    } else if resposta.motor.is_empty() {
        motores.decide_nome.to_string()
    } else {
        resposta.motor.clone()
    };
    span.record("motor", motor.as_str());
    span.record("modelo", resposta.modelo.as_str());
    span.record("transferida", resposta.transferir_atendimento);
    // Tipo do sinal ou "regra" — o nome da regra é do tenant e fica na trilha.
    let motivo_curto = resposta
        .motivo_transferencia
        .split(':')
        .find(|p| *p != "duvida")
        .unwrap_or_default();
    span.record("motivo", motivo_curto);
    // No motor Jev, a LLM só entra quando o ato pede redação.
    let llm_chamada =
        motor != "jev" || resposta.decisao == "reserva" || !resposta.modelo_llm.is_empty();
    span.record("llm_chamada", llm_chamada);
    span.record("ato", resposta.ato.as_str());
    span.record("escalada", resposta.escalada);
    span.record("smartcore_openai_requests_total", resposta.uso.requisicoes);
    if motor == "jev" {
        // O resumo da decisão num evento só, para os testes com a chave: o
        // ato, por que, quanto custou e onde o tempo foi. Sem texto nenhum.
        tracing::info!(
            ato = resposta.ato.as_str(),
            decisao = resposta.decisao.as_str(),
            motivo = motivo_curto,
            intencao = resposta.intencao_principal.as_str(),
            confianca_intencao = resposta.confianca_intencao,
            campos_perguntados = resposta.campos_perguntados.len(),
            escalada = resposta.escalada,
            problemas = ?resposta.problemas,
            requisicoes = resposta.uso.requisicoes,
            tokens_entrada = resposta.uso.tokens_entrada,
            duracao_ms = resposta.uso.duracao_ms,
            modelo_llm = resposta.modelo_llm.as_str(),
            etapas = %etapas_json(&resposta.etapas),
            "decisão do motor Jev"
        );
    }

    Ok(RespostaIa {
        texto: resposta.resposta_texto,
        confianca: resposta.confiabilidade,
        transferida: resposta.transferir_atendimento,
        motor,
        modelo: resposta.modelo,
        decisao_motor: resposta.decisao,
        ato: resposta.ato,
        escalada: resposta.escalada,
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 1. Inicializa observabilidade
    observability::init_telemetry("worker", "production")
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    // Panic em task de background mata so a task: o processo segue vivo e a
    // funcionalidade some sem deixar rastro. O hook garante o registro estruturado.
    observability::instalar_hook_de_panic("worker");
    tracing::info!("Iniciando serviço worker...");

    // 2. Conecta às DUAS instâncias de Redis, que têm papéis distintos.
    //
    // O worker era o único serviço da stack que fazia tudo por `REDIS_URL` —
    // control_plane, data_whatsapp, webhook_ingress, runtime_api e data_postgres
    // já usavam `REDIS_BUS_URL` para o barramento. Como dev e prod sobem duas
    // instâncias separadas (`redis` e `redis-bus`), o worker consumia
    // `events:stream` de um Redis onde ninguém publica, e publicava auditoria e
    // realtime num Redis que ninguém lê. O fallback para `REDIS_URL` mantém
    // funcionando quem só tem uma instância (ambientes de teste).
    let redis_url =
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string());
    let bus_url = std::env::var("REDIS_BUS_URL").unwrap_or_else(|_| redis_url.clone());

    // Cache: estado efêmero do próprio worker (buffer de agregação) e leitura da
    // config publicada do tenant (`tenant:config:<uuid>`).
    let redis_client = redis::Client::open(redis_url)?;
    let redis_conn = ConnectionManager::new(redis_client.clone()).await?;

    // N8.5/E4: mantém a cópia em RAM da config do tenant coerente com o painel.
    // Sem isto, alterar `msg_fallback` só teria efeito quando o TTL expirasse.
    config_tenant::iniciar_escuta_invalidacao(redis_client.clone());

    // Barramento: consumo de `events:stream`, auditoria e realtime.
    let bus_client = redis::Client::open(bus_url)?;
    let bus_conn = ConnectionManager::new(bus_client.clone()).await?;
    tracing::info!("Conexões com Redis (cache e barramento) estabelecidas.");

    // Conecta ao microserviço data_postgres (cliente gRPC persistente)
    // Disjuntor do data_postgres (incidente 2026-11-16): o cliente alimenta o
    // disjuntor e o consumidor do bus para de ler enquanto ele estiver aberto, em vez
    // de queimar as 5 entregas de cada evento a caminho da DLQ.
    let disjuntor_pg = Arc::new(transport::Disjuntor::novo(
        "data_postgres",
        transport::ConfigDisjuntor::from_env("SMARTCORE_WORKER_DISJUNTOR"),
    ));
    let pg_client = Arc::new(
        transport::conectar_cliente("data_postgres")
            .await?
            .com_disjuntor(disjuntor_pg.clone()),
    );
    tracing::info!(
        prazo_rpc_ms = prazo_rpc_padrao().as_millis() as u64,
        "Cliente RPC data_postgres estabelecido."
    );

    // Conecta ao microserviço data_whatsapp (cliente gRPC persistente)
    let whatsapp_client = Arc::new(transport::conectar_cliente("data_whatsapp").await?);
    tracing::info!("Cliente RPC data_whatsapp estabelecido.");

    // Conecta ao microserviço data_storage (cliente gRPC persistente) — usado pelo
    // pipeline de mídia (N6.1) para gravar o binário baixado no R2.
    let storage_client = Arc::new(transport::conectar_cliente("data_storage").await?);
    tracing::info!("Cliente RPC data_storage estabelecido.");

    // Conecta ao ia_engine (gRPC real, HTTP/2 — não o protocolo interno transport::
    // MuxClient) com resiliência (timeout+retry). `connect_lazy` não bloqueia o
    // boot do worker: falhas de conectividade só aparecem na primeira chamada real
    // e degradam graciosamente para o texto fixo (ver `responder_via_ia`).
    let ia_engine_endpoint = std::env::var("SMARTCORE_IA_ENGINE_ENDPOINT")
        .unwrap_or_else(|_| "http://127.0.0.1:50060".to_string());
    let ia_client: Arc<dyn ia_engine::IaEngineClient> =
        Arc::new(ia_engine::ResilientIaEngine::new(
            ia_engine::TonicIaEngineClient::connect_lazy(&ia_engine_endpoint)?,
        ));
    tracing::info!(endpoint = %ia_engine_endpoint, "Cliente gRPC ia_engine estabelecido (lazy).");

    // Plano ia-engine-jev — o motor Jev, opcional. Sem a variável, todo tenant
    // fica no motor atual, qualquer que seja o `motor_analise` configurado.
    let ia_client_jev: Option<Arc<dyn ia_engine::IaEngineClient>> = match std::env::var(
        "SMARTCORE_IA_ENGINE_JEV_ENDPOINT",
    ) {
        Ok(endpoint) if !endpoint.trim().is_empty() => {
            let cliente = ia_engine::TonicIaEngineClient::connect_lazy(endpoint.trim())?;
            tracing::info!(endpoint = %endpoint, "Cliente gRPC ia_engine_jev estabelecido (lazy).");
            Some(Arc::new(ia_engine::ResilientIaEngine::new(cliente)))
        }
        _ => None,
    };

    // A auditoria vai para o barramento: é de lá que o consumidor do
    // `data_postgres` lê o `security:stream` para consolidar em `audit_log`.
    let audit_logger = observability::AuditLogger::new_with_redis(bus_conn.clone(), "worker");
    let state = AppState {
        redis_conn: Some(redis_conn),
        bus_conn: Some(bus_conn),
        audit_logger,
        pg_client,
        whatsapp_client,
        storage_client,
        ia_client,
        fluxos_cache: FluxosCache::novo(),
        ia_client_jev,
        intents_cache: IntentsCache::novo(),
    };

    // 3. Inicia o consumidor do barramento (events:stream)
    // Nome do consumidor: default histórico (`worker_consumer_1`), sobrescrevível
    // por réplica via `SMARTCORE_CONSUMER_NAME` — ver `bus::nome_consumidor`.
    let consumidor = transport::bus::nome_consumidor("worker_consumer");
    let consumer = transport::bus::Consumer::new(
        transport::bus::STREAM_EVENTOS,
        "worker_group",
        consumidor.clone(),
        bus_client.clone(),
    )
    .com_disjuntor(disjuntor_pg.clone());

    tracing::info!("Consumidor do worker ativado e escutando eventos.");

    // 3b. Scheduler temporal (F4.3b): timeout de feedback + disparo de purga de mídia.
    // Roda em tokio::spawn paralelo ao loop de consumo do bus abaixo.
    scheduler::iniciar(state.clone());

    // 3c. Reprocessamento periódico da PEL + varredura de DLQ.
    //
    // `Consumer::run` relê a PEL uma única vez, no boot: um evento cujo handler
    // falhou durante o loop ativo ficava pendente até o próximo restart do worker
    // — mensagem do cliente sem resposta por tempo indeterminado — e nunca era
    // movido para a dead-letter. Este tick fecha as duas pontas (o data_postgres
    // já fazia o mesmo com o stream de auditoria).
    //
    // O tick roda em paralelo ao loop de consumo, e a PEL não distingue "handler
    // morreu" de "handler está rodando agora": por isso o reprocessamento só toca
    // em eventos parados há mais de `MIN_IDLE_REPROCESSAMENTO_MS`. Sem esse piso, o
    // tick pegaria a mensagem que o loop está processando neste instante e o bot
    // responderia duas vezes ao cliente (a persistência é idempotente pelo
    // stanzaId, mas o envio ao WhatsApp não é).
    {
        let state_retry = state.clone();
        let bus_client_retry = bus_client.clone();
        let consumidor_retry = consumidor.clone();
        let disjuntor_retry = disjuntor_pg.clone();
        let intervalo = std::env::var("SMARTCORE_WORKER_PEL_RETRY_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(60u64);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(intervalo));
            loop {
                tick.tick().await;
                // Com o data_postgres fora, reentregar só soma entregas até a DLQ.
                if !disjuntor_retry.permite() {
                    tracing::warn!(
                        "reprocessamento da PEL adiado: disjuntor do data_postgres aberto"
                    );
                    continue;
                }
                let state_tick = state_retry.clone();
                let handler = move |evt| {
                    let state = state_tick.clone();
                    async move { despachar_evento(&state, evt).await }
                };
                if let Err(e) = transport::bus::reprocessar_pendentes_uma_vez(
                    &bus_client_retry,
                    transport::bus::STREAM_EVENTOS,
                    "worker_group",
                    &consumidor_retry,
                    transport::bus::MIN_IDLE_REPROCESSAMENTO_MS,
                    handler,
                )
                .await
                {
                    tracing::warn!("Falha no reprocessamento periódico da PEL: {:?}", e);
                }
            }
        });
    }

    // Loop de consumo
    let state_clone = state.clone();
    tokio::select! {
        res = consumer.run(move |evt| {
            let state = state_clone.clone();
            async move { despachar_evento(&state, evt).await }
        }) => {
            if let Err(e) = res {
                tracing::error!("Consumidor do worker parou com erro crítico: {:?}", e);
            }
        }
        // Ver a nota em `data_redis`: sem tratar SIGTERM, o deploy interrompe o
        // processamento de uma mensagem no meio, e o evento volta para a PEL sem
        // que ninguém registre por quê.
        _ = observability::aguardar_sinal_de_parada() => {
            tracing::info!("Encerrando o consumidor do worker a pedido do supervisor.");
        }
    }

    observability::shutdown_telemetry();
    Ok(())
}

/// Roteia um evento do barramento para o handler do seu tipo. Compartilhado pelo
/// loop de consumo e pelo reprocessador periódico da PEL — os dois têm de tratar
/// exatamente o mesmo conjunto de eventos, senão um evento reentregue seria
/// silenciosamente descartado (ou reprocessado por um caminho diferente).
async fn despachar_evento(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    match evt.event_type.as_str() {
        "whatsapp.message.received" | "message.received" => {
            processar_mensagem_recebida(state, evt).await
        }
        "whatsapp.message.status" => processar_status_mensagem(state, evt).await,
        "message.persisted" => processar_mensagem_persistida(state, evt).await,
        // N8.5/E5: o `webhook_ingress` normaliza e publica estes desde a N4, e o
        // worker roteava só os dois de cima — o resto caía no `_ => Ok(())`. Na
        // prática, `connection_state` só mudava quando alguém CONSULTAVA o status:
        // uma queda às 2h da manhã só aparecia no painel quando um humano abria a
        // tela de conexões.
        "whatsapp.connection.updated" => processar_estado_conexao(state, evt).await,
        "whatsapp.presence.updated" => processar_presenca_contato(state, evt).await,
        // P8 — o nome e a foto que o contato usa no WhatsApp. Antes o evento
        // chegava e era descartado: a ficha mostrava o número cru de quem nunca
        // se apresentou pelo nome.
        "whatsapp.contact.updated" => processar_contato_atualizado(state, evt).await,
        // A foto de perfil de alguém mudou: pede a sincronização do avatar.
        "whatsapp.contact.picture" => processar_foto_alterada(state, evt).await,
        // Histórico do aparelho (`HistorySync`), já reduzido pelo ingress.
        "whatsapp.history.sync" => processar_historico_whatsapp(state, evt).await,
        // P6 — foto do contato baixada do CDN do WhatsApp e guardada no R2. Roda
        // FORA do laço do consumidor (que é sequencial): um provedor lento no
        // avatar não pode segurar as mensagens que vêm atrás.
        EVENTO_FOTO_SINCRONIZAR => {
            agendar_foto_do_contato(state, evt);
            Ok(())
        }
        // Eventos de outros consumidores (ex.: `media.purge`, do data_storage)
        // compartilham o stream: ignorar é o comportamento correto, e o XACK do
        // Consumer evita que fiquem pendurados na PEL deste grupo.
        _ => Ok(()),
    }
}

/// Histórico do aparelho: grava o texto das conversas individuais nos
/// atendimentos dos contatos que já existem.
///
/// Não passa pelo caminho da mensagem ao vivo de propósito: mensagem antiga
/// não abre conversa, não acorda o bot, não entra na janela de agregação, não
/// baixa mídia e não conta para o SLA. O `data_postgres` grava cada conversa
/// numa transação, com idempotência pelo stanzaId — a reentrega do evento (ou
/// o mesmo histórico mandado de novo pelo WhatsApp) não duplica nada.
///
/// Os números da lista de ignorados ficam de fora, como no ao vivo. Log e
/// métrica só com contagens: telefone e texto não saem daqui.
#[tracing::instrument(skip_all, name = "whatsapp.historico", fields(tenant_id = tracing::field::Empty))]
async fn processar_historico_whatsapp(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    use observability::usage_metrics::registrar_historico_whatsapp as registrar;

    let envelope = evt.desserializar::<serde_json::Value>()?;
    tracing::Span::current().record("tenant_id", tracing::field::display(envelope.tenant_id));
    let lote: domain_whatsapp::historico::LoteDoHistorico = match envelope
        .payload
        .get("lote")
        .cloned()
        .map(serde_json::from_value)
    {
        Some(Ok(l)) => l,
        // Reentregar não conserta um payload ilegível: registra e segue.
        _ => {
            tracing::warn!("evento de histórico sem lote legível; descartado");
            return Ok(());
        }
    };

    let tenant = envelope.tenant_id.to_string();
    let causation = envelope.event_id.to_string();
    let (mut gravadas, mut duplicadas, mut sem_contato, mut sem_atendimento) =
        (0u64, 0u64, 0u64, 0u64);
    let (mut ignoradas, mut com_erro) = (0u64, 0u64);

    for conversa in lote.conversas {
        let quantidade = conversa.mensagens.len() as u64;
        let ignorar = chamar_rpc(
            &state.pg_client,
            &tenant,
            "IsPhoneWhitelisted",
            serde_json::json!({ "phone": conversa.telefone }),
            &causation,
            &envelope.traceparent,
        )
        .await
        .map(|r| {
            r.get("whitelisted")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        })
        // Na dúvida, grava: é o mesmo fail-open da ingestão ao vivo.
        .unwrap_or(false);
        if ignorar {
            ignoradas += quantidade;
            continue;
        }

        match chamar_rpc(
            &state.pg_client,
            &tenant,
            "ImportarHistoricoWhatsapp",
            serde_json::json!({
                "telefone": conversa.telefone,
                "mensagens": conversa.mensagens,
            }),
            &causation,
            &envelope.traceparent,
        )
        .await
        {
            Ok(r) => {
                let n = |k: &str| r.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
                gravadas += n("gravadas");
                duplicadas += n("duplicadas");
                sem_contato += n("sem_contato");
                sem_atendimento += n("sem_atendimento");
            }
            Err(e) => {
                com_erro += quantidade;
                tracing::warn!(erro = %e, "falha ao importar uma conversa do histórico");
            }
        }
    }

    registrar("gravada", gravadas);
    registrar("duplicada", duplicadas);
    registrar("sem_contato", sem_contato);
    registrar("sem_atendimento", sem_atendimento);
    registrar("ignorada", ignoradas);
    registrar("erro", com_erro);
    tracing::info!(
        tipo_de_sync = lote.tipo_de_sync,
        gravadas,
        duplicadas,
        sem_contato,
        sem_atendimento,
        ignoradas,
        com_erro,
        "histórico do WhatsApp importado"
    );

    // Falha em alguma conversa: a reentrega refaz o lote inteiro sem duplicar
    // (as gravadas viram `duplicadas`), e a DLQ segura o caso persistente.
    if com_erro > 0 {
        anyhow::bail!("{com_erro} mensagens do histórico não foram importadas");
    }
    Ok(())
}

/// P8 — nome de perfil e foto do contato, comunicados pelo provedor.
///
/// **Só atualiza quem já existe** (o `data_postgres` aplica a regra): o evento
/// pode trazer a agenda inteira do aparelho, e criar contato a partir dele
/// encheria a base de gente que nunca escreveu para o tenant — com todo o custo
/// de LGPD que isso implica.
///
/// Best-effort: falhar aqui não pode derrubar o consumo do stream, porque o
/// evento é informativo e a conversa funciona sem ele.
#[tracing::instrument(
    skip_all,
    fields(tenant_id = %evt.tenant_id, service = "worker", rpc = "contact.updated")
)]
async fn processar_contato_atualizado(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let payload: serde_json::Value = serde_json::from_str(&evt.payload)?;
    let dados = payload
        .get("raw_event")
        .and_then(|r| r.get("data"))
        .ok_or_else(|| anyhow::anyhow!("data ausente no evento de contato"))?;

    // O provedor manda ora um objeto, ora uma lista: a atualização de um
    // contato e a sincronia da agenda chegam pelo mesmo evento.
    let contatos: Vec<&serde_json::Value> = match dados.as_array() {
        Some(arr) => arr.iter().collect(),
        None => vec![dados],
    };

    let tenant_uuid = Uuid::parse_str(&evt.tenant_id)?;
    for contato in contatos {
        // Sincronia completa da agenda (pareamento): não diz nada sobre quem
        // fala com o tenant, e chega aos milhares.
        if contato.get("FromFullSync").and_then(|v| v.as_bool()) == Some(true) {
            continue;
        }
        // Só a parte numérica, como na ingestão de mensagem: o telefone é a
        // chave do contato, e o sufixo do JID não faz parte dele. Contato
        // endereçado por LID usa o `remoteJidAlt` quando o provedor o manda.
        let telefone = telefone_do_contato_do_evento(contato);
        if telefone.is_empty() {
            continue;
        }
        let nome = nome_de_perfil_do_evento(contato);
        if nome.is_empty() {
            continue;
        }

        let resposta = chamar_rpc(
            &state.pg_client,
            &tenant_uuid.to_string(),
            "AtualizarPerfilDoContato",
            serde_json::json!({
                "telefone": telefone,
                "nome_perfil": nome,
            }),
            &evt.event_id,
            &evt.traceparent,
        )
        .await;
        if let Err(e) = resposta {
            tracing::warn!(erro = %e, "falha ao atualizar o perfil do contato");
        }
    }

    Ok(())
}

/// O nome de perfil (o que a pessoa usa no WhatsApp) num item do evento de
/// contato: `pushName`/`name`/`notify` (formato Baileys) ou `NewPushName`
/// (`events.PushName` da evolution-go). O `fullName` da agenda (`events.Contact`)
/// fica de fora de propósito: é o rótulo que o dono do aparelho deu, não o nome
/// que a pessoa usa.
fn nome_de_perfil_do_evento(contato: &serde_json::Value) -> &str {
    contato
        .get("pushName")
        .or_else(|| contato.get("name"))
        .or_else(|| contato.get("notify"))
        .or_else(|| contato.get("NewPushName"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
}

/// P6 — o telefone do contato num item do evento `CONTACTS`: o `remoteJidAlt`
/// (`…@s.whatsapp.net`) quando o `remoteJid` é um LID, senão o próprio JID.
/// Só a parte antes do `@`. Aceita também os campos do whatsmeow (`JID`,
/// `JIDAlt`) que a evolution-go manda em `Contact` e `PushName`.
fn telefone_do_contato_do_evento(contato: &serde_json::Value) -> String {
    let jid = contato
        .get("remoteJid")
        .or_else(|| contato.get("id"))
        .or_else(|| contato.get("JID"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let alternativo = contato
        .get("remoteJidAlt")
        .or_else(|| contato.get("JIDAlt"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let escolhido = if jid.ends_with("@lid") && alternativo.ends_with("@s.whatsapp.net") {
        alternativo
    } else {
        jid
    };
    domain_whatsapp::telefone::do_jid(escolhido)
}

/// O telefone de quem trocou a foto (`events.Picture`): só JID de usuário
/// (`…@s.whatsapp.net`), só a parte numérica, sem o sufixo de aparelho
/// (`:12`). LID e grupo devolvem `None` — o contato é chaveado pelo telefone.
fn telefone_da_foto_alterada(dados: &serde_json::Value) -> Option<String> {
    let jid = dados.get("JID").and_then(|v| v.as_str())?;
    jid.strip_suffix("@s.whatsapp.net")?;
    let telefone = domain_whatsapp::telefone::do_jid(jid);
    (!telefone.is_empty() && telefone.chars().all(|c| c.is_ascii_digit())).then_some(telefone)
}

/// A foto de perfil de alguém mudou (evento `Picture` da evolution-go).
///
/// Se a pessoa é contato do tenant, pede a sincronização do avatar com
/// `forcar` (a foto mudou de fato; a trava de 10 min não vale). Quem não é
/// contato é ignorado: o `AtualizarPerfilDoContato` com nome vazio não cria nem
/// altera nada, só devolve o `contato_id` de quem já existe.
///
/// Best-effort como o evento de contato: nunca devolve `Err` (reentregar não
/// ajuda). Nem telefone nem JID entram em span ou log.
#[tracing::instrument(
    skip_all,
    name = "contato.foto.alterada",
    fields(tenant_id = %evt.tenant_id, service = "worker", contato_id = tracing::field::Empty)
)]
async fn processar_foto_alterada(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(&evt.payload) else {
        tracing::warn!("evento de foto alterada malformado; descartado");
        return Ok(());
    };
    let Some(dados) = payload.get("raw_event").and_then(|r| r.get("data")) else {
        return Ok(());
    };
    let Some(telefone) = telefone_da_foto_alterada(dados) else {
        return Ok(());
    };
    let Ok(tenant_uuid) = Uuid::parse_str(&evt.tenant_id) else {
        return Ok(());
    };

    let contato_id = match chamar_rpc(
        &state.pg_client,
        &evt.tenant_id,
        "AtualizarPerfilDoContato",
        serde_json::json!({ "telefone": telefone, "nome_perfil": "" }),
        &evt.event_id,
        &evt.traceparent,
    )
    .await
    {
        Ok(r) => r.get("contato_id").and_then(|v| v.as_i64()),
        Err(e) => {
            tracing::warn!(erro = %e, "falha ao localizar o contato da foto alterada");
            return Ok(());
        }
    };
    let Some(contato_id) = contato_id.filter(|id| *id > 0).map(|id| id as i32) else {
        return Ok(());
    };
    tracing::Span::current().record("contato_id", contato_id);

    let instance_id = payload.get("instance_id").and_then(|v| v.as_i64());
    pedir_sincronizacao_da_foto(
        state,
        tenant_uuid,
        contato_id,
        instance_id,
        true,
        &evt.traceparent,
    )
    .await;
    Ok(())
}

/// Publica `contato.foto.sincronizar` no barramento. Best-effort: sem
/// barramento, o próximo gatilho (quadro, abertura do contato) pede de novo.
async fn pedir_sincronizacao_da_foto(
    state: &AppState,
    tenant_id: Uuid,
    contato_id: i32,
    instance_id: Option<i64>,
    forcar: bool,
    traceparent: &str,
) {
    let Some(ref bus) = state.bus_conn else {
        return;
    };
    let mut conn = bus.clone();
    let evento = contracts::TenantEnvelope::novo(
        tenant_id,
        EVENTO_FOTO_SINCRONIZAR,
        serde_json::json!({
            "contato_id": contato_id,
            "instance_id": instance_id,
            "forcar": forcar,
        }),
    )
    .com_traceparent(traceparent);
    if let Err(e) = transport::bus::publicar_evento(&mut conn, &evento).await {
        tracing::warn!(erro = %e, "falha ao pedir a sincronização da foto do contato");
    }
}

/// P6 — tipo do evento que pede a sincronização da foto do contato no R2.
const EVENTO_FOTO_SINCRONIZAR: &str = "contato.foto.sincronizar";

/// P6 — janela em que um mesmo contato não é sincronizado de novo (10 min, o
/// mesmo piso do `forcar` do `runtime_api`). Segura a rajada de eventos da
/// agenda e a reentrega do consumer group.
const TRAVA_FOTO_S: u64 = 600;

/// P6 — prazo do `BaixarFotoDoContato`: os 25 s do `/user/avatar` no
/// `data_whatsapp` + até 8 s do CDN + folga. Pode ser longo porque a foto não
/// ocupa mais o consumidor do barramento (ver `agendar_foto_do_contato`).
const PRAZO_BAIXAR_FOTO: Duration = Duration::from_secs(40);

/// Sincronizações de foto rodando ao mesmo tempo. Duas bastam para o volume
/// (um pedido por contato a cada 7 dias) e limitam a carga sobre a instância
/// da Evolution, que é compartilhada com as mensagens.
const FOTOS_EM_EXECUCAO: usize = 2;

/// Sincronizações aceitas e ainda não terminadas (rodando + esperando a vez).
/// Acima disto o pedido é descartado: cada um segura até 1 MiB de foto em
/// base64 no fim, e o próximo gatilho pede de novo (a trava só é gravada
/// quando o trabalho começa).
const FOTOS_ADMITIDAS: usize = 32;

/// Pausa da sincronização de foto do tenant depois de uma falha no provedor
/// ou no CDN: um provedor travado custa no máximo `FOTOS_EM_EXECUCAO` pedidos
/// a cada 5 minutos por tenant.
const PAUSA_FOTO_S: u64 = 300;

// O prazo do worker cobre o do avatar no `data_whatsapp` (25 s) mais o CDN
// (8 s), e a admissão comporta ao menos as vagas de execução.
const _: () = assert!(PRAZO_BAIXAR_FOTO.as_secs() >= 25 + 8);
const _: () = assert!(FOTOS_EM_EXECUCAO <= FOTOS_ADMITIDAS);

fn semaforo_execucao_foto() -> &'static tokio::sync::Semaphore {
    static SEMAFORO: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    SEMAFORO.get_or_init(|| tokio::sync::Semaphore::new(FOTOS_EM_EXECUCAO))
}

fn semaforo_admissao_foto() -> &'static tokio::sync::Semaphore {
    static SEMAFORO: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    SEMAFORO.get_or_init(|| tokio::sync::Semaphore::new(FOTOS_ADMITIDAS))
}

/// Tira a sincronização da foto do laço do consumidor: pega uma vaga de
/// admissão sem esperar e roda numa tarefa própria, que espera a vez entre as
/// [`FOTOS_EM_EXECUCAO`]. Sem vaga, descarta (métrica `fila_cheia`).
///
/// O evento é confirmado (XACK) assim que a tarefa é criada: se o worker cair
/// no meio, a foto é pedida de novo pelo próximo gatilho — o evento é derivado.
fn agendar_foto_do_contato(state: &AppState, evt: transport::bus::EventoBruto) {
    use tracing::Instrument as _;

    let Some(admissao) = admitir_foto(semaforo_admissao_foto()) else {
        tracing::debug!(
            tenant_id = %evt.tenant_id,
            "fila da sincronização de foto cheia; pedido descartado"
        );
        observability::usage_metrics::registrar_contato_foto("fila_cheia");
        return;
    };
    let state = state.clone();
    tokio::spawn(
        async move {
            let _admissao = admissao;
            let Ok(_vaga) = semaforo_execucao_foto().acquire().await else {
                return;
            };
            let _ = processar_foto_do_contato(&state, evt).await;
        }
        .in_current_span(),
    );
}

/// Vaga de admissão sem esperar; `None` com a fila cheia.
fn admitir_foto(
    semaforo: &'static tokio::sync::Semaphore,
) -> Option<tokio::sync::SemaphorePermit<'static>> {
    semaforo.try_acquire().ok()
}

/// P6 — chave Redis da trava de sincronização. Só ids: nome de chave aparece
/// em `SLOWLOG`/`MONITOR`.
fn chave_trava_foto(tenant_id: Uuid, contato_id: i32) -> String {
    format!("tenant:{tenant_id}:foto:sync:{contato_id}")
}

/// Chave Redis da pausa da sincronização de foto do tenant.
fn chave_pausa_foto(tenant_id: Uuid) -> String {
    format!("tenant:{tenant_id}:foto:pausa")
}

/// O erro da sincronização pede pausa do tenant? Só falha do provedor ou do
/// CDN (`download_falhou`): erro do banco ou do storage não diz nada sobre a
/// instância da Evolution.
fn falha_pede_pausa_da_foto(error_code: &str) -> bool {
    error_code == "download_falhou"
}

/// P6 — chave do avatar no R2. O `sha8` (hash do conteúdo) muda quando a foto
/// muda: a URL assinada nova não reaproveita cache do objeto antigo.
fn chave_avatar(contato_id: i32, base64: &str) -> String {
    let hash = Sha256::digest(base64.as_bytes());
    let sha8: String = hash.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("contatos/{contato_id}/avatar-{sha8}.jpg")
}

/// P6 — desfecho da sincronização (rótulo do span e da métrica).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultadoFoto {
    Ok,
    SemFoto,
    HostRecusado,
    GrandeDemais,
    Erro,
}

impl ResultadoFoto {
    fn como_str(self) -> &'static str {
        match self {
            ResultadoFoto::Ok => "ok",
            ResultadoFoto::SemFoto => "sem_foto",
            ResultadoFoto::HostRecusado => "host_recusado",
            ResultadoFoto::GrandeDemais => "grande_demais",
            ResultadoFoto::Erro => "erro",
        }
    }
}

/// P6 — consumidor de `contato.foto.sincronizar { contato_id, instance_id? }`.
///
/// `BaixarFotoDoContato` (data_whatsapp) → `PutFile` (data_storage, com
/// `content_type`) → `RegistrarFotoDoContato` (data_postgres) →
/// `contato.foto_atualizada` no realtime quando a chave mudou. Sem foto: a
/// chave é apagada e a verificação registrada.
///
/// Idempotente: a trava `SET NX EX` por contato descarta a reentrega e a
/// rajada; a chave do R2 é pelo conteúdo, então regravar é sobrescrever o
/// mesmo objeto. Nunca devolve `Err` — o evento é derivado, e reentregar em
/// laço um provedor fora do ar não ajuda ninguém.
///
/// Nem a URL do CDN nem o telefone entram em span ou log.
#[tracing::instrument(
    skip_all,
    name = "contato.foto.sincronizar",
    fields(
        tenant_id = %evt.tenant_id,
        contato_id = tracing::field::Empty,
        resultado = tracing::field::Empty,
        error_code = tracing::field::Empty,
    )
)]
async fn processar_foto_do_contato(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let span = tracing::Span::current();
    let envelope = match evt.desserializar::<serde_json::Value>() {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(erro = %e, "evento de foto malformado; descartado");
            return Ok(());
        }
    };
    let Some(contato_id) = envelope
        .payload
        .get("contato_id")
        .and_then(|v| v.as_i64())
        .filter(|v| *v > 0)
        .map(|v| v as i32)
    else {
        tracing::warn!("evento de foto sem contato_id; descartado");
        return Ok(());
    };
    span.record("contato_id", contato_id);
    // `forcar` (evento `Picture`): a foto mudou de fato, a trava não vale.
    let forcar = envelope.payload.get("forcar").and_then(|v| v.as_bool()) == Some(true);

    if let Some(ref cache) = state.redis_conn {
        // Pausa do tenant depois de uma falha no provedor: nem a trava é
        // gravada, para o próximo gatilho depois da pausa pedir de novo.
        let mut conn = cache.clone();
        let pausada: Result<bool, _> = redis::cmd("EXISTS")
            .arg(chave_pausa_foto(envelope.tenant_id))
            .query_async(&mut conn)
            .await;
        if let Ok(true) = pausada {
            span.record("resultado", "pausada");
            tracing::debug!("sincronização de foto do tenant em pausa; descartada");
            observability::usage_metrics::registrar_contato_foto("pausada");
            return Ok(());
        }

        // Trava por contato. Redis de cache fora = segue sem trava (a foto vale
        // mais que o dedupe; a chave pelo conteúdo já torna a regravação inócua).
        let mut cmd = redis::cmd("SET");
        cmd.arg(chave_trava_foto(envelope.tenant_id, contato_id))
            .arg("1");
        if !forcar {
            cmd.arg("NX");
        }
        cmd.arg("EX").arg(TRAVA_FOTO_S);
        let novo: Result<Option<String>, _> = cmd.query_async(&mut conn).await;
        if let Ok(None) = novo {
            tracing::debug!("sincronização da foto já feita há pouco; descartada");
            return Ok(());
        }
    }

    let (resultado, error_code) = match sincronizar_foto_do_contato(
        state,
        &envelope.tenant_id.to_string(),
        contato_id,
        envelope.payload.get("instance_id").and_then(|v| v.as_i64()),
        &envelope.event_id.to_string(),
        &envelope.traceparent,
    )
    .await
    {
        Ok((resultado, alterada)) => {
            if alterada {
                publicar_realtime(
                    state,
                    envelope.tenant_id,
                    "contato.foto_atualizada",
                    serde_json::json!({ "contato_id": contato_id }),
                )
                .await;
            }
            (resultado, None)
        }
        Err(codigo) => (ResultadoFoto::Erro, Some(codigo)),
    };

    span.record("resultado", resultado.como_str());
    if let Some(codigo) = error_code {
        span.record("error_code", codigo);
        if falha_pede_pausa_da_foto(codigo) {
            if let Some(ref cache) = state.redis_conn {
                let mut conn = cache.clone();
                let _: Result<(), _> = redis::cmd("SET")
                    .arg(chave_pausa_foto(envelope.tenant_id))
                    .arg("1")
                    .arg("EX")
                    .arg(PAUSA_FOTO_S)
                    .query_async(&mut conn)
                    .await;
            }
        }
        tracing::warn!(
            error_code = codigo,
            "sincronização da foto do contato falhou"
        );
    } else {
        tracing::info!(
            resultado = resultado.como_str(),
            "foto do contato sincronizada"
        );
    }
    observability::usage_metrics::registrar_contato_foto(resultado.como_str());
    Ok(())
}

/// P6 — os passos da sincronização. `Ok((resultado, alterada))`; `Err` traz o
/// `error_code` (sem detalhe: a mensagem do serviço pode carregar a chave ou
/// o número).
async fn sincronizar_foto_do_contato(
    state: &AppState,
    tenant_str: &str,
    contato_id: i32,
    instance_do_evento: Option<i64>,
    causation_id: &str,
    traceparent: &str,
) -> Result<(ResultadoFoto, bool), &'static str> {
    // 1. Telefone (e conexão, quando o evento não trouxe) do contato.
    let destino = chamar_rpc(
        &state.pg_client,
        tenant_str,
        "DestinoDaFotoDoContato",
        serde_json::json!({ "contato_id": contato_id }),
        causation_id,
        traceparent,
    )
    .await
    .map_err(|_| "destino_falhou")?;
    let telefone = destino
        .get("telefone")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or("sem_destino")?
        .to_string();
    let instance_id = instance_do_evento
        .or_else(|| destino.get("instance_id").and_then(|v| v.as_i64()))
        .ok_or("sem_destino")?;

    // 2. Avatar baixado do CDN pelo data_whatsapp (anti-SSRF e teto lá).
    let foto = chamar_rpc_com_prazo(
        &state.whatsapp_client,
        tenant_str,
        "BaixarFotoDoContato",
        serde_json::json!({ "id": instance_id, "number": telefone }),
        causation_id,
        traceparent,
        PRAZO_BAIXAR_FOTO,
    )
    .await
    .map_err(|_| "download_falhou")?;

    if foto.get("sem_foto").and_then(|v| v.as_bool()) == Some(true) {
        let alterada = registrar_foto(
            state,
            tenant_str,
            serde_json::json!({ "contato_id": contato_id, "sem_foto": true }),
            causation_id,
            traceparent,
        )
        .await?;
        return Ok((ResultadoFoto::SemFoto, alterada));
    }
    if let Some(motivo) = foto.get("recusada").and_then(|v| v.as_str()) {
        // A foto existe mas não serviu: a chave atual fica, só a data anda.
        registrar_foto(
            state,
            tenant_str,
            serde_json::json!({ "contato_id": contato_id }),
            causation_id,
            traceparent,
        )
        .await?;
        return match motivo {
            "host_recusado" => Ok((ResultadoFoto::HostRecusado, false)),
            "grande_demais" => Ok((ResultadoFoto::GrandeDemais, false)),
            _ => Err("tipo_recusado"),
        };
    }

    let base64 = foto
        .get("base64")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or("foto_vazia")?;
    let mime = foto
        .get("mime")
        .and_then(|v| v.as_str())
        .filter(|m| m.starts_with("image/"))
        .unwrap_or("image/jpeg");

    // 3. Binário no R2, com o `Content-Type` para o navegador exibir.
    let chave = chave_avatar(contato_id, base64);
    chamar_rpc(
        &state.storage_client,
        tenant_str,
        "PutFile",
        serde_json::json!({
            "file_name": chave,
            "content_base64": base64,
            "content_type": mime,
        }),
        causation_id,
        traceparent,
    )
    .await
    .map_err(|_| "storage_falhou")?;

    // 4. Chave no contato (a URL do CDN nunca é gravada).
    let alterada = registrar_foto(
        state,
        tenant_str,
        serde_json::json!({ "contato_id": contato_id, "chave": chave }),
        causation_id,
        traceparent,
    )
    .await?;
    Ok((ResultadoFoto::Ok, alterada))
}

/// P6 — `RegistrarFotoDoContato`; devolve se a chave do contato mudou.
async fn registrar_foto(
    state: &AppState,
    tenant_str: &str,
    corpo: serde_json::Value,
    causation_id: &str,
    traceparent: &str,
) -> Result<bool, &'static str> {
    chamar_rpc(
        &state.pg_client,
        tenant_str,
        "RegistrarFotoDoContato",
        corpo,
        causation_id,
        traceparent,
    )
    .await
    .map(|r| r.get("alterada").and_then(|v| v.as_bool()).unwrap_or(false))
    .map_err(|_| "registro_falhou")
}

/// N8.5/E5 — reage à mudança de estado da conexão do WhatsApp comunicada pelo
/// provedor, em vez de esperar alguém consultar.
///
/// Persiste via `AtualizarEstadoInstancia` (que já existia, com a auditoria
/// `whatsapp_instance.state_updated` dentro) e publica no realtime do tenant para
/// o painel reagir sem refresh.
///
/// Nunca devolve `Err` por instância desconhecida: derrubar o processamento do
/// evento faria o consumidor reentregar em loop um evento que jamais vai ter
/// sucesso — o mesmo raciocínio do descarte 202 na ingestão.
#[tracing::instrument(
    skip_all,
    name = "whatsapp.conexao_mudou",
    fields(tenant_id = %evt.tenant_id, instance_id = tracing::field::Empty, estado = tracing::field::Empty)
)]
async fn processar_estado_conexao(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let envelope = evt.desserializar::<serde_json::Value>()?;
    let payload = &envelope.payload;

    let instance_id = payload
        .get("instance_id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| anyhow::anyhow!("instance_id ausente no evento de conexão"))?
        as i32;
    // `build_connection_payload` no webhook_ingress já normaliza para
    // connected/disconnected/connecting/unknown.
    let estado = payload
        .get("state")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");

    let span = tracing::Span::current();
    span.record("instance_id", instance_id);
    span.record("estado", estado);

    // `unknown` não é informação: gravá-lo apagaria o último estado conhecido e
    // faria o painel piscar "desconhecido" a cada evento malformado.
    if estado == "unknown" {
        tracing::debug!("evento de conexão sem estado reconhecível; ignorado");
        return Ok(());
    }

    let tenant_str = envelope.tenant_id.to_string();
    let resultado = chamar_rpc(
        &state.pg_client,
        &tenant_str,
        "AtualizarEstadoInstancia",
        serde_json::json!({
            "id": instance_id,
            "connection_state": estado,
            // Distingue "o provedor avisou" de "alguém consultou a tela" na
            // trilha de auditoria — é o que responde "por que paramos de receber
            // mensagem às 2h" depois do fato.
            "origem": "webhook",
        }),
        &envelope.event_id.to_string(),
        &envelope.traceparent,
    )
    .await;

    if let Err(e) = resultado {
        // Instância removida ou id desconhecido: registra e segue. O evento é
        // reentregue em loop se devolvermos erro aqui.
        tracing::warn!(erro = %e, "falha ao atualizar estado da instância; evento descartado");
        return Ok(());
    }

    tracing::info!("estado da conexão atualizado a partir do webhook");
    publicar_realtime(
        state,
        envelope.tenant_id,
        "whatsapp.conexao",
        serde_json::json!({
            "instance_id": instance_id,
            "connection_state": estado,
        }),
    )
    .await;

    Ok(())
}

/// N8.5/E5 — presença do contato ("digitando", "online").
///
/// Publica no realtime e **não persiste**: presença é efêmera por natureza e
/// gravá-la só encheria o banco de linha morta. A UI que a consome é da N9.4; até
/// lá o evento sai e ninguém escuta, ao custo de um PUBLISH.
///
/// DEBUG, não INFO: é o evento de maior volume do provedor.
async fn processar_presenca_contato(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let envelope = evt.desserializar::<serde_json::Value>()?;
    let raw = envelope.payload.get("raw_event");

    // O JID é PII: só a última parte identificável sai daqui, e mesmo essa vai
    // mascarada para o log. O realtime carrega o número porque o cliente precisa
    // casar a presença com a conversa aberta — mas nada disso vai para log.
    let contato = raw
        .and_then(|r| r.get("data"))
        .and_then(|d| {
            d.get("id")
                .or_else(|| d.get("remoteJid"))
                .or_else(|| d.get("Chat"))
        })
        .and_then(|v| v.as_str())
        .map(|jid| jid.split('@').next().unwrap_or(jid).to_string());

    let Some(contato) = contato else {
        tracing::debug!("evento de presença sem identificador de contato; ignorado");
        return Ok(());
    };

    let situacao = raw
        .and_then(|r| r.get("data"))
        .and_then(|d| d.get("presence").or_else(|| d.get("state")))
        .and_then(|v| v.as_str())
        .unwrap_or("unavailable");

    tracing::debug!(
        contato = %mascarar_telefone(&contato),
        situacao,
        "presença do contato recebida"
    );

    // P3 — o cliente precisa casar a presença com a conversa aberta, e o evento
    // da Evolution só traz o número. A busca NÃO cria nada: quem não tem
    // conversa ativa simplesmente não gera presença na tela.
    let atendimento_id = match chamar_rpc(
        &state.pg_client,
        &envelope.tenant_id.to_string(),
        "BuscarAtendimentoAtivoPorTelefone",
        serde_json::json!({ "telefone": contato }),
        &envelope.event_id.to_string(),
        &envelope.traceparent,
    )
    .await
    {
        Ok(resp) => resp.get("atendimento_id").and_then(|v| v.as_i64()),
        Err(e) => {
            tracing::debug!(erro = %e, "não deu para casar a presença com um atendimento");
            None
        }
    };

    publicar_realtime(
        state,
        envelope.tenant_id,
        "whatsapp.presenca",
        serde_json::json!({
            "contato": contato,
            "situacao": situacao,
            "atendimento_id": atendimento_id,
        }),
    )
    .await;

    Ok(())
}

/// P1.1-B — Chave Redis do dedupe realtime. Só ids e o tipo do evento: nome de
/// chave aparece em `SLOWLOG`/`MONITOR`, então nada de telefone aqui.
fn chave_dedupe_realtime(tenant_id: Uuid, tipo: &str, discriminador: &str) -> String {
    format!("tenant:{tenant_id}:rt:{tipo}:{discriminador}")
}

/// P1.1-B — Publica no realtime só a primeira ocorrência de (evento, discriminador) na janela.
/// Chave sem PII: só ids. Redis fora = publica assim mesmo (o evento vale mais que o dedupe).
///
/// Span `realtime.publicar` com `resultado = publicado|duplicado|redis_fora` e o
/// contador `smartcore_realtime_publicado_total{evento,resultado}` (plano P1.1-B §a).
///
/// # Argumentos
/// - `tipo`: tipo de evento (ex.: "mensagem.recebida")
/// - `discriminador`: chave única para dedupe (ex.: "{mensagem_id}" ou "{mensagem_id}:delivered")
#[tracing::instrument(
    skip_all,
    name = "realtime.publicar",
    fields(
        tenant_id = %tenant_id,
        evento = tipo,
        discriminador = %discriminador,
        resultado = tracing::field::Empty,
    )
)]
async fn publicar_realtime_unico(
    state: &AppState,
    tenant_id: Uuid,
    tipo: &str,
    discriminador: &str,
    payload: serde_json::Value,
) {
    let span = tracing::Span::current();
    let Some(ref bus_conn) = state.bus_conn else {
        span.record("resultado", "redis_fora");
        observability::usage_metrics::registrar_realtime_publicado(tipo, "redis_fora");
        publicar_realtime(state, tenant_id, tipo, payload).await;
        return;
    };

    let chave = chave_dedupe_realtime(tenant_id, tipo, discriminador);
    let mut conn = bus_conn.clone();

    match redis::cmd("SET")
        .arg(&chave)
        .arg("1")
        .arg("NX")
        .arg("EX")
        .arg(5)
        .query_async::<_, Option<String>>(&mut conn)
        .await
    {
        Ok(Some(_)) => {
            span.record("resultado", "publicado");
            observability::usage_metrics::registrar_realtime_publicado(tipo, "publicado");
            publicar_realtime(state, tenant_id, tipo, payload).await;
        }
        Ok(None) => {
            span.record("resultado", "duplicado");
            observability::usage_metrics::registrar_realtime_publicado(tipo, "duplicado");
            tracing::debug!(
                evento = tipo,
                "evento realtime repetido na janela; descartado"
            );
        }
        Err(e) => {
            span.record("resultado", "redis_fora");
            observability::usage_metrics::registrar_realtime_publicado(tipo, "redis_fora");
            tracing::warn!(erro = ?e, "falha ao dedupe realtime; publicando assim mesmo");
            publicar_realtime(state, tenant_id, tipo, payload).await;
        }
    }
}

/// Publica um evento no canal de realtime do tenant (`tenant:<id>:events`), que o
/// `RealtimeManager` do runtime_api assina.
///
/// Best-effort: uma falha do Redis não pode derrubar o processamento do evento que
/// já teve efeito no banco.
async fn publicar_realtime(
    state: &AppState,
    tenant_id: Uuid,
    tipo: &str,
    payload: serde_json::Value,
) {
    let Some(ref bus_conn) = state.bus_conn else {
        return;
    };
    let canal = format!("tenant:{tenant_id}:events");
    let corpo = serde_json::json!({
        "event_type": tipo,
        "tenant_id": tenant_id.to_string(),
        "payload": payload,
    })
    .to_string();

    let mut conn = bus_conn.clone();
    let publicado: Result<u32, _> = redis::cmd("PUBLISH")
        .arg(&canal)
        .arg(&corpo)
        .query_async(&mut conn)
        .await;
    if let Err(e) = publicado {
        tracing::warn!(evento = tipo, "falha ao publicar realtime: {e}");
    }
}

/// Consome o evento "message.received", orquestra e delega persistência ao data_postgres via RPC síncrono.
async fn processar_mensagem_recebida(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let envelope = evt.desserializar::<serde_json::Value>()?;

    let raw_payload = &envelope.payload;
    let raw_event = raw_payload
        .get("raw_event")
        .ok_or_else(|| anyhow::anyhow!("raw_event ausente"))?;
    let instance_id = raw_payload
        .get("instance_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;

    // Normalização via domain_whatsapp
    let msg_normalized =
        domain_whatsapp::NormalizedMessage::parse(raw_event, envelope.tenant_id, instance_id)
            .map_err(|e| anyhow::anyhow!("Erro ao normalizar mensagem: {}", e))?;

    tracing::info!(
        event_id = %envelope.event_id,
        tenant_id = %envelope.tenant_id,
        sender = %mascarar_telefone(&msg_normalized.sender),
        "Worker processando evento message.received."
    );

    let pg_client = &state.pg_client;

    // P8 — reação não é mensagem: é atributo da mensagem reagida, como no
    // WhatsApp Web. Aplicar e sair daqui é o que impede uma bolha "👍" solta no
    // meio da conversa — que foi como a v2 mostrou reação até agora.
    //
    // Sai ANTES de resolver o atendimento: uma reação não abre conversa, não
    // acorda o bot e não conta como mensagem nova para o SLA.
    if let Some(ref reacao) = msg_normalized.reacao {
        let payload = serde_json::json!({
            "message_id_whatsapp": reacao.alvo_message_id,
            "emoji": reacao.emoji,
            // Quem reagiu, do ponto de vista da conversa. O mesmo vocabulário
            // do `remetente` da mensagem, para a bolha saber de que lado
            // desenhar.
            "de": if msg_normalized.is_from_me { "atendente" } else { "contato" },
        });
        let env_reacao = Envelope {
            tenant_id: envelope.tenant_id.to_string(),
            schema_version: 1,
            message_id: Uuid::now_v7().to_string(),
            causation_id: envelope.event_id.to_string(),
            traceparent: envelope.traceparent.clone(),
            occurred_at: chrono::Utc::now().timestamp_millis(),
            kind: MessageKind::Request as i32,
            method: "AplicarReacaoMensagem".to_string(),
            payload: serde_json::to_vec(&payload).unwrap_or_default(),
            error: None,
            auth_user_id: 0,
            auth_scopes: escopos_sistema(),
            auth_is_superuser: false,
            flow_permissions: vec![],
            user_agent: String::new(),
        };
        match pg_client.call(env_reacao, Duration::from_secs(5)).await {
            Ok(resp) if resp.kind != MessageKind::Error as i32 => {
                tracing::info!(
                    alvo = %reacao.alvo_message_id,
                    "reação aplicada na mensagem"
                );
            }
            Ok(resp) => {
                tracing::warn!(
                    "falha ao aplicar reação: {:?}",
                    resp.error.map(|e| e.message)
                );
            }
            Err(e) => tracing::warn!("falha ao aplicar reação: {:?}", e),
        }
        return Ok(());
    }

    // 1. Resolve atendimento para contato
    let resolve_payload = serde_json::json!({
        "phone": msg_normalized.sender,
        // Igual ao `phone` quando o provedor não informou o telefone; junto com
        // ele, é o par que liga os dois (F3c do plano 47).
        "lid": msg_normalized.lid,
        // Mensagem que o próprio aparelho enviou traz o nome de perfil do DONO
        // do número, não o do cliente: usá-lo cadastrava o cliente com o nome
        // de quem atende.
        "push_name": if msg_normalized.is_from_me {
            ""
        } else {
            msg_normalized.push_name.as_str()
        },
        // D3 — sem o `instance_id` o `data_postgres` não tem como ler o
        // `resposta_bot` da conexão e responde "a instância responde". Resultado:
        // desligar a resposta automática no painel não calava o bot, e a única
        // saída era remover a conexão.
        "instance_id": instance_id,
    });

    let resolve_envelope = Envelope {
        tenant_id: envelope.tenant_id.to_string(),
        schema_version: 1,
        message_id: Uuid::now_v7().to_string(),
        causation_id: envelope.event_id.to_string(),
        traceparent: envelope.traceparent.clone(),
        occurred_at: chrono::Utc::now().timestamp_millis(),
        kind: MessageKind::Request as i32,
        method: "ResolveAtendimentoParaContato".to_string(),
        payload: serde_json::to_vec(&resolve_payload).unwrap_or_default(),
        error: None,
        auth_user_id: 0,
        auth_scopes: escopos_sistema(),
        auth_is_superuser: false,
        flow_permissions: vec![],
        user_agent: String::new(),
    };

    let resolve_resp = pg_client
        .call(resolve_envelope, Duration::from_secs(5))
        .await?;
    if resolve_resp.kind == MessageKind::Error as i32 {
        let err_msg = resolve_resp
            .error
            .as_ref()
            .map(|e| e.message.as_str())
            .unwrap_or("Erro desconhecido");
        anyhow::bail!("Falha ao resolver atendimento: {}", err_msg);
    }

    let resolve_body: serde_json::Value = serde_json::from_slice(&resolve_resp.payload)?;
    let atendimento_id = resolve_body
        .get("atendimento_id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| anyhow::anyhow!("atendimento_id ausente na resposta"))?
        as i32;

    // 2. Persiste a mensagem no atendimento resolvido.
    //
    // `fromMe` = a mensagem saiu do próprio WhatsApp da instância: o atendente
    // escreveu pelo celular/WhatsApp Web, ou é o eco da resposta que o bot acabou
    // de enviar. Registrar isso como se fosse fala do CONTATO faria o bot responder
    // à sua própria mensagem — e o eco dessa resposta voltaria pelo webhook, em
    // laço. Regra herdada da v1 (`protocolo_comunicacao.md` §4.2): grava como
    // ATENDENTE e não aciona o bot.
    //
    // O eco da resposta do bot não chega a ser gravado como atendente: ele traz o
    // MESMO stanzaId que o `SendWhatsappMessage` devolveu e que já foi persistido
    // junto da resposta, então a idempotência por stanzaId do `data_postgres`
    // reconhece a mensagem existente (remetente `bot`, autoria correta no chat) e
    // devolve ela. Sobra como "atendente" só o que o humano digitou de fato no
    // celular/WhatsApp Web — exatamente o caso que a regra da v1 descreve.
    let de_mim = msg_normalized.is_from_me;
    let remetente = if de_mim {
        REMETENTE_ATENDENTE
    } else {
        msg_normalized.sender.as_str()
    };
    let persist_payload = serde_json::json!({
        "atendimento_id": atendimento_id,
        "content": msg_normalized.content,
        "tipo": match msg_normalized.media_type {
            domain_whatsapp::MediaType::Text => "texto",
            domain_whatsapp::MediaType::Image => "imagem",
            domain_whatsapp::MediaType::Audio => "audio",
            domain_whatsapp::MediaType::Video => "video",
            domain_whatsapp::MediaType::Document => "documento",
            domain_whatsapp::MediaType::Location => "localizacao",
            domain_whatsapp::MediaType::Sticker => "sticker",
            domain_whatsapp::MediaType::Contact => "contato",
            // P8 — antes caíam em `Other` e chegavam ao chat vazias.
            domain_whatsapp::MediaType::Poll => "enquete",
            domain_whatsapp::MediaType::List => "lista",
            domain_whatsapp::MediaType::Buttons => "botoes",
            // Não chega aqui: a reação é aplicada na mensagem alvo antes deste
            // ponto. O braço existe para o `match` ser exaustivo.
            domain_whatsapp::MediaType::Reaction => "reacao",
            domain_whatsapp::MediaType::Other(ref o) => o,
        },
        // P8 — opções da enquete, itens da lista, rótulos dos botões, vCard.
        "metadados": msg_normalized.metadados,
        "sender_id": remetente,
        // Chave natural de idempotência: o bus é at-least-once, e sem o stanzaId
        // uma reentrega duplicaria a mensagem no chat.
        "message_id_whatsapp": msg_normalized.message_id,
        // Citação (reply) do WhatsApp: o data_postgres resolve o stanzaId citado
        // para o id interno da mensagem.
        "citando_message_id_whatsapp": msg_normalized.reply_to,
        // Mensagem `fromMe` já trafegou pelo WhatsApp; nasce `status_envio='sent'`
        // para o elo outbox->outbound NÃO reenviá-la ao contato.
        "ja_entregue": de_mim,
        // Horário original do WhatsApp (`messageTimestamp`). Sem ele a linha
        // ganhava o horário da gravação: uma reentrega tardia ia para o fim da
        // conversa, fora de ordem.
        "timestamp_ms": msg_normalized.timestamp.timestamp_millis(),
    });

    let persist_envelope = Envelope {
        tenant_id: envelope.tenant_id.to_string(),
        schema_version: 1,
        message_id: Uuid::now_v7().to_string(),
        causation_id: envelope.event_id.to_string(),
        traceparent: envelope.traceparent.clone(),
        occurred_at: chrono::Utc::now().timestamp_millis(),
        kind: MessageKind::Request as i32,
        method: "PersistMessage".to_string(),
        payload: serde_json::to_vec(&persist_payload).unwrap_or_default(),
        error: None,
        auth_user_id: 0,
        auth_scopes: escopos_sistema(),
        auth_is_superuser: false,
        flow_permissions: vec![],
        user_agent: String::new(),
    };

    let resp = pg_client
        .call(persist_envelope, Duration::from_secs(5))
        .await?;

    let tenant_uuid = envelope.tenant_id;

    if resp.kind == MessageKind::Error as i32 {
        let err_msg = resp
            .error
            .as_ref()
            .map(|e| e.message.as_str())
            .unwrap_or("Erro desconhecido");

        state.audit_logger.error(
            tenant_uuid,
            "mensagem.falha_persistencia",
            &format!(
                "Falha na persistência da mensagem via data_postgres RPC: {}",
                err_msg
            ),
            serde_json::json!({
                "error": err_msg,
                "sender_id": mascarar_telefone(&msg_normalized.sender),
            }),
            None,
            None,
            Some(envelope.event_id.to_string()),
        );

        anyhow::bail!(
            "Falha na persistência da mensagem via data_postgres RPC: {}",
            err_msg
        );
    }

    // Id da mensagem recém-persistida (necessário para anexar a análise de mídia depois).
    let mensagem_id: Option<i32> = serde_json::from_slice::<serde_json::Value>(&resp.payload)
        .ok()
        .and_then(|v| v.get("message_id").and_then(|m| m.as_i64()))
        .map(|id| id as i32);

    state.audit_logger.info(
        tenant_uuid,
        "mensagem.persistida",
        "Mensagem persistida com sucesso via worker",
        serde_json::json!({
            "atendimento_id": atendimento_id,
            "sender_id": mascarar_telefone(&msg_normalized.sender),
        }),
        None,
        None,
        Some(envelope.event_id.to_string()),
    );

    tracing::info!(
        event_id = %envelope.event_id,
        atendimento_id = atendimento_id,
        "Mensagem persistida com sucesso via RPC síncrono do data_postgres."
    );

    // P1.1-B — `mensagem.recebida` com dedupe por mensagem persistida: a
    // reentrega da PEL e o eco `fromMe` de uma mensagem que já existia (mesmo
    // stanzaId → mesmo `mensagem_id`) caem na mesma chave e não repetem o
    // evento na janela. O `fromMe` NOVO (o atendente escreveu pelo celular)
    // continua publicando: sem isso ele só aparecia na conversa aberta ao
    // reabrir. Sem `mensagem_id` na resposta, o stanzaId do provedor serve de
    // discriminador (só id; nunca telefone).
    let discriminador = mensagem_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| msg_normalized.message_id.clone());
    publicar_realtime_unico(
        state,
        tenant_uuid,
        "mensagem.recebida",
        &discriminador,
        serde_json::json!({
            "atendimento_id": atendimento_id,
            "mensagem_id": mensagem_id,
            "message": msg_normalized.clone(),
        }),
    )
    .await;

    // 2c. Pipeline de mídia (N6.1): quando a mensagem carrega mídia, dispara o
    // download+análise em background (fire-and-forget controlado). A mensagem já
    // apareceu no chat na etapa de persistência acima — a análise é assíncrona e
    // NUNCA bloqueia nem falha o handler principal (degradação graciosa interna).
    // `de_mim` entra no pipeline para gravar o binário e o ponteiro (sem eles o
    // atendente não consegue reouvir o próprio áudio), mas não é analisado:
    // transcrever o que ele mesmo enviou custa por minuto sem ganho.
    // Figurinha só precisa de arquivo: descrever uma figurinha com IA não tem valor.
    let analisar = !de_mim
        && !matches!(
            msg_normalized.media_type,
            domain_whatsapp::MediaType::Sticker
        );
    if let (Some(media_payload), Some(mensagem_id)) =
        (msg_normalized.media_payload.clone(), mensagem_id)
    {
        let state_midia = state.clone();
        let raw_event = raw_event.clone();
        let media_type = msg_normalized.media_type.clone();
        let media_mime = msg_normalized.media_mime.clone();
        let tenant_str = envelope.tenant_id.to_string();
        let causation = envelope.event_id.to_string();
        let traceparent = envelope.traceparent.clone();
        tokio::spawn(async move {
            processar_pipeline_midia(
                &state_midia,
                tenant_uuid,
                &tenant_str,
                instance_id,
                atendimento_id,
                mensagem_id,
                media_type,
                media_mime,
                media_payload,
                &raw_event,
                &causation,
                &traceparent,
                analisar,
            )
            .await;
        });
    }

    // 2d. Sentimento (N6.5): mensagens de texto avaliam o tom da conversa em
    // background, best-effort (mensagens de mídia sem legenda ficam para quando a
    // transcrição terminar — ver `processar_pipeline_midia`). Nunca bloqueia nem
    // falha o handler principal.
    //
    // `texto_para_ia` (não `content`): sentimento se mede sobre o que o CONTATO
    // escreveu. Mídia sem legenda tem `content` = URL da CDN, que não tem tom
    // nenhum a medir; e `de_mim` é fala do atendente, não do cliente.
    // Motor Jev decidindo e bot que vai responder: o tom, as intenções e as
    // entidades voltam junto com a resposta da rajada (leitura única) — chamar
    // `Sentimento` e `Analyse` aqui seria ler a mesma mensagem três vezes.
    // Com o bot calado (humano na conversa, bot desligado), a análise ainda
    // roda aqui, e já traz o tom.
    let decide_jev = motores_do_tenant(state, tenant_uuid).await.decide_nome == "jev";
    let bot_vai_responder = resolve_body
        .get("bot_pode_atender")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        && resolve_body
            .get("instancia_responde_bot")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
        && resolve_body
            .get("contato_ia_ativa")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
        && resolve_body
            .get("atendente_humano_id")
            .and_then(|v| v.as_i64())
            .is_none();
    if let (false, false, Some(texto_contato)) =
        (de_mim, decide_jev, msg_normalized.texto_para_ia())
    {
        let state_sentimento = state.clone();
        let texto = texto_contato.to_string();
        let tenant_str = envelope.tenant_id.to_string();
        let causation = envelope.event_id.to_string();
        let traceparent = envelope.traceparent.clone();
        tokio::spawn(async move {
            avaliar_sentimento_best_effort(
                &state_sentimento,
                tenant_uuid,
                &tenant_str,
                atendimento_id,
                &texto,
                &causation,
                &traceparent,
            )
            .await;
        });
    }

    // 2e. Análise prévia (B9 / N10 E1): intenções e entidades da mensagem do
    // contato, em background — não soma latência à resposta, e falhar só deixa a
    // mensagem sem análise. É dela que sai o assunto automático (E2).
    if let (false, false, Some(texto_contato), Some(mensagem_id)) = (
        de_mim,
        decide_jev && bot_vai_responder,
        msg_normalized.texto_para_ia(),
        mensagem_id,
    ) {
        let state_analise = state.clone();
        let texto = texto_contato.to_string();
        let tenant_str = envelope.tenant_id.to_string();
        let causation = envelope.event_id.to_string();
        let traceparent = envelope.traceparent.clone();
        tokio::spawn(async move {
            analisar_mensagem_best_effort(
                &state_analise,
                tenant_uuid,
                &tenant_str,
                atendimento_id,
                mensagem_id,
                &texto,
                &causation,
                &traceparent,
            )
            .await;
        });
    }

    // 3. Se o atendimento foi acabado de criar (is_new == true), audita a abertura
    let is_new = resolve_body
        .get("is_new")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if is_new {
        state.audit_logger.info(
            tenant_uuid,
            "atendimento.aberto",
            "Novo atendimento aberto para o contato",
            serde_json::json!({
                "atendimento_id": atendimento_id,
                "sender_id": mascarar_telefone(&msg_normalized.sender),
            }),
            None,
            None,
            Some(envelope.event_id.to_string()),
        );

        // Política de ticket/Kanban: posiciona o atendimento recém-aberto na etapa
        // inicial do fluxo. Falha aqui não interrompe o processamento da mensagem
        // (best-effort), mas é auditada/logada.
        if let Err(e) = aplicar_politica_ticket_kanban(
            state,
            tenant_uuid,
            &envelope.event_id.to_string(),
            &envelope.traceparent,
            atendimento_id,
            instance_id,
        )
        .await
        {
            tracing::warn!(
                atendimento_id = atendimento_id,
                "Falha ao aplicar política de ticket/Kanban: {:?}",
                e
            );
        }
    }

    // Mensagem do próprio número (atendente pelo celular, ou eco da resposta do
    // bot): já está registrada no thread; daqui para baixo é só automação de
    // resposta, que não se aplica. Encerrar aqui é o que quebra o laço
    // bot → eco → bot descrito na etapa 2.
    if de_mim {
        state.audit_logger.info(
            tenant_uuid,
            "bot.silenciado",
            "Mensagem enviada pelo próprio número da instância; bot não responde",
            serde_json::json!({
                "atendimento_id": atendimento_id,
                "motivo": "from_me",
            }),
            None,
            None,
            Some(envelope.event_id.to_string()),
        );
        return Ok(());
    }

    // 4. N8.5/E2 — buffer de agregação da rajada (substitui o lock de debounce).
    //
    // O que havia aqui: `SET NX EX 2` por remetente, e só a PRIMEIRA mensagem da
    // janela acionava o bot. Quem escrevia "oi" → "quero o preço" → "do produto X"
    // recebia resposta ao "oi". A v1 acumulava a rajada e respondia ao conjunto;
    // este bloco restaura esse comportamento.
    let mut contexto_bot = ContextoBot {
        tenant_uuid,
        mensagem_id,
        // Sem agregação, a IA lê só esta mensagem; a janela troca abaixo.
        mensagens_origem_ids: mensagem_id.into_iter().collect(),
        tenant_str: envelope.tenant_id.to_string(),
        atendimento_id,
        instance_id,
        sender: destino_do_bot(&resolve_body, &msg_normalized.sender),
        event_id: envelope.event_id.to_string(),
        traceparent: envelope.traceparent.clone(),
        bot_pode_atender: resolve_body
            .get("bot_pode_atender")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        // Ausente resolve para "responde": `data_postgres` antigo não manda o
        // campo, e nesse caso o comportamento correto é o de hoje. O padrão da
        // coluna é TRUE, então isto só difere para quem desligou de propósito.
        instancia_responde_bot: resolve_body
            .get("instancia_responde_bot")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        // F2 — ausente resolve para "responde", pelo mesmo motivo da instância:
        // um `data_postgres` anterior à 0055 não manda o campo.
        contato_ia_ativa: resolve_body
            .get("contato_ia_ativa")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        atendente_humano_id: resolve_body
            .get("atendente_humano_id")
            .and_then(|v| v.as_i64()),
    };

    // Sem texto do contato não há pergunta a responder: mídia sem legenda,
    // sticker, localização. Antes o bot era acionado de todo jeito com `content`,
    // que nesses casos é a URL da CDN — a IA recebia "https://..." como se fosse a
    // fala do cliente. O conteúdo da mídia entra na conversa pelo pipeline de
    // mídia (transcrição/análise), não por aqui.
    // `to_string`: o texto atravessa a fronteira da `tokio::spawn` abaixo e não
    // pode continuar emprestando de `msg_normalized`.
    // V3 — um CEP escrito pelo cliente preenche o cliente vinculado, se estiver
    // vazio. Falha aqui não interrompe a conversa: a mensagem já foi gravada.
    if let (false, Some(mensagem), Some(texto)) =
        (de_mim, mensagem_id, msg_normalized.texto_para_ia())
    {
        let pedido = Envelope {
            tenant_id: envelope.tenant_id.to_string(),
            schema_version: 1,
            message_id: Uuid::now_v7().to_string(),
            causation_id: envelope.event_id.to_string(),
            traceparent: envelope.traceparent.clone(),
            occurred_at: chrono::Utc::now().timestamp_millis(),
            kind: MessageKind::Request as i32,
            method: "PreencherDadosDoCliente".to_string(),
            payload: serde_json::to_vec(&serde_json::json!({
                "atendimento_id": atendimento_id,
                "mensagem_id": mensagem,
                "texto": texto,
            }))
            .unwrap_or_default(),
            error: None,
            auth_user_id: 0,
            auth_scopes: escopos_sistema(),
            auth_is_superuser: false,
            flow_permissions: vec![],
            user_agent: String::new(),
        };
        if let Err(e) = pg_client.call(pedido, Duration::from_secs(5)).await {
            tracing::warn!(erro = %e, "preenchimento do cliente pela conversa falhou");
        }
    }

    let texto_do_contato = msg_normalized.texto_para_ia().map(str::to_string);

    // N8.5/E3 — a fala do contato num atendimento encerrado com pesquisa aberta é
    // candidata a ser a nota. Vem ANTES do buffer: se for avaliação, não há
    // pergunta a agregar nem resposta de bot a dar — responder "posso ajudar em
    // algo mais?" a quem acabou de avaliar reabriria a conversa encerrada.
    if let Some(ref texto) = texto_do_contato {
        if tentar_registrar_avaliacao(
            state,
            tenant_uuid,
            &envelope.tenant_id.to_string(),
            atendimento_id,
            texto,
            &envelope.event_id.to_string(),
            &envelope.traceparent,
        )
        .await
        {
            return Ok(());
        }
    }

    // Se o bot não vai responder de qualquer forma — humano assumiu a conversa,
    // flag desligada, ou mensagem sem fala a responder — não há rajada a agregar.
    //
    // Este atalho não é otimização: sem ele, o conteúdo da mensagem iria para o
    // Redis (PII em repouso, §6.1 das diretrizes de segurança) para alimentar uma
    // resposta que nunca vai sair. Gravar PII para jogar fora 5 s depois é
    // exatamente o tipo de coleta que a diretriz manda evitar.
    if !contexto_bot.bot_pode_atender
        || contexto_bot.atendente_humano_id.is_some()
        || texto_do_contato.is_none()
    {
        acionar_bot(state, &contexto_bot, texto_do_contato).await?;
        return Ok(());
    }

    let janela = buffer_mensagens::janela();
    let na_janela = buffer_mensagens::enfileirar(
        state.redis_conn.as_ref(),
        tenant_uuid,
        &contexto_bot.sender,
        &buffer_mensagens::MensagemBufferizada {
            message_id: msg_normalized.message_id.clone(),
            texto: texto_do_contato.clone().unwrap_or_default(),
            mensagem_id,
        },
        janela,
    )
    .await;

    match na_janela {
        // Outra task já está esperando esta janela e vai responder pelo conjunto.
        buffer_mensagens::Enfileiramento::Acumulada => {
            tracing::debug!(
                atendimento_id = atendimento_id,
                "mensagem acumulada na janela de agregação em curso"
            );
        }
        // Esta mensagem abriu a janela: espera, drena e responde pelo conjunto.
        //
        // Em `tokio::spawn` de propósito. O `Consumer::run` chama o handler de
        // forma SEQUENCIAL (`handler(evento).await` dentro do laço): esperar aqui
        // pararia o consumo de TODOS os tenants pela duração da janela. O `XACK`
        // não depende disto — a persistência da mensagem já aconteceu acima.
        buffer_mensagens::Enfileiramento::Agendador => {
            let state_janela = state.clone();
            let sender = contexto_bot.sender.clone();
            let texto_da_abertura = texto_do_contato;
            tokio::spawn(async move {
                tokio::time::sleep(janela).await;

                let drenagem = buffer_mensagens::drenar(
                    state_janela.redis_conn.as_ref(),
                    contexto_bot.tenant_uuid,
                    &sender,
                )
                .await;
                // Redis caiu entre enfileirar e drenar: responde só à mensagem que
                // abriu a janela. Tratar como rajada vazia calava o bot, e o
                // cliente ficava sem resposta.
                let texto = match &drenagem {
                    Some(acumuladas) => {
                        let compilado = buffer_mensagens::compilar(acumuladas);
                        (!compilado.trim().is_empty()).then_some(compilado)
                    }
                    None => texto_da_abertura,
                };
                let acumuladas = drenagem.unwrap_or_default();
                let quantidade = acumuladas.len();
                // A análise da rajada vai para a última mensagem que a compôs.
                if let Some(ultima) = buffer_mensagens::ultima_mensagem_id(&acumuladas) {
                    contexto_bot.mensagem_id = Some(ultima);
                }
                // V3 — a frase de origem é conferida contra a rajada inteira,
                // o mesmo conjunto que o `compilar` juntou para a IA. Rajada
                // drenada vazia (Redis caiu no meio) mantém só esta mensagem.
                let origem = buffer_mensagens::mensagens_da_rajada(&acumuladas);
                if !origem.is_empty() {
                    contexto_bot.mensagens_origem_ids = origem;
                }

                // Span próprio: a task não herda o do handler, e sem ele a cadeia
                // webhook → resposta some para a rajada inteira. `traceparent` do
                // contexto liga esta task à mensagem que abriu a janela.
                let span = tracing::info_span!(
                    "mensagem.buffer",
                    tenant_id = %contexto_bot.tenant_uuid,
                    atendimento_id = contexto_bot.atendimento_id,
                    trace_id = %trace_id_de(&contexto_bot.traceparent),
                    mensagens_agregadas = quantidade,
                    janela_ms = janela.as_millis() as u64,
                );
                // `instrument`, não `enter()`: a guarda atravessando o `.await` deixa o
                // span ativo na thread enquanto outras tasks rodam nela, e o trace de
                // uma conversa ganha trechos de outra.
                use tracing::Instrument as _;
                async {
                    // Só a contagem: o texto agregado é fala do cliente (PII).
                    tracing::info!("janela de agregação drenada");

                    if let Err(e) = acionar_bot(&state_janela, &contexto_bot, texto).await {
                        tracing::warn!(erro = %e, "falha ao acionar o bot após a janela de agregação");
                    }
                }
                .instrument(span)
                .await;
            });
        }
        // Redis fora do ar (ou ausente, como nos testes): degrada para o
        // comportamento anterior — responde a esta mensagem sozinha, na hora.
        // Perder a agregação é aceitável; deixar o cliente sem resposta não é.
        buffer_mensagens::Enfileiramento::Indisponivel => {
            acionar_bot(state, &contexto_bot, texto_do_contato).await?;
        }
    }

    Ok(())
}

/// N8.5/E3 — extrai a nota 1..5 de uma resposta de pesquisa de satisfação.
///
/// Trata o caso barato antes de gastar uma chamada de IA: a esmagadora maioria
/// das respostas é o dígito solto. Só o que não casar aqui vai para o
/// `Sentimento` do `ia_engine`.
///
/// Deliberadamente conservador — devolve `None` em vez de chutar. Uma nota errada
/// contamina a média de satisfação, e o custo de errar para menos é só a pesquisa
/// expirar, que é o comportamento de quem não respondeu.
fn extrair_nota_da_resposta(texto: &str) -> Option<i32> {
    let t = texto.trim();

    // "5", "4." — resposta isolada.
    if let Some(n) = t
        .trim_end_matches(['.', '!', ')'])
        .trim()
        .parse::<i32>()
        .ok()
        .filter(|n| (1..=5).contains(n))
    {
        return Some(n);
    }

    // Contagem de estrelas: "⭐⭐⭐⭐" é resposta comum e não tem dígito.
    let estrelas = t.chars().filter(|c| *c == '⭐' || *c == '★').count();
    if (1..=5).contains(&estrelas)
        && t.chars()
            .all(|c| c == '⭐' || c == '★' || c.is_whitespace())
    {
        return Some(estrelas as i32);
    }

    // "nota 4", "dou 5", "4 estrelas" — um único dígito de 1 a 5 no texto curto.
    // O limite de tamanho evita casar o "5" de "meu pedido 512 não chegou".
    if t.chars().count() <= 40 {
        let digitos: Vec<i32> = t
            .chars()
            .filter(|c| c.is_ascii_digit())
            .filter_map(|c| c.to_digit(10).map(|d| d as i32))
            .collect();
        if digitos.len() == 1 && (1..=5).contains(&digitos[0]) {
            return Some(digitos[0]);
        }
    }

    None
}

/// N8.5/E3 — tenta interpretar a mensagem do contato como resposta da pesquisa.
///
/// Devolve `true` quando a mensagem FOI a avaliação — nesse caso o chamador não
/// aciona o bot: responder "posso ajudar em algo mais?" a quem acabou de dar nota
/// reabriria a conversa que o atendente encerrou.
///
/// Best-effort em todas as pontas: falha de RPC ou de IA significa "não era
/// avaliação", e a mensagem segue o fluxo normal.
async fn tentar_registrar_avaliacao(
    state: &AppState,
    tenant_uuid: Uuid,
    tenant_str: &str,
    atendimento_id: i32,
    texto: &str,
    causation_id: &str,
    traceparent: &str,
) -> bool {
    // Mesma janela do expirador: fora dela, a fala do contato é conversa nova.
    let ttl_horas = std::env::var("SMARTCORE_SCHEDULER_FEEDBACK_TTL_HORAS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(48);

    let aguardando = chamar_rpc(
        &state.pg_client,
        tenant_str,
        "AtendimentoAguardandoAvaliacao",
        serde_json::json!({ "atendimento_id": atendimento_id, "ttl_horas": ttl_horas }),
        causation_id,
        traceparent,
    )
    .await
    .ok()
    .and_then(|v| v.get("aguardando").and_then(|a| a.as_bool()))
    .unwrap_or(false);

    if !aguardando {
        return false;
    }

    // Regex primeiro (barato e determinístico); IA só no que sobrar.
    let (nota, origem) = match extrair_nota_da_resposta(texto) {
        Some(n) => (Some(n), "regex"),
        None => {
            let da_ia = state
                .ia_client
                .sentimento(
                    ia_engine::client::SentimentoInput {
                        tenant_id: tenant_str.to_string(),
                        historico: vec![ia_engine::ChatTurnInput {
                            role: "human".to_string(),
                            conteudo: texto.to_string(),
                        }],
                    },
                    traceparent,
                )
                .await
                .ok()
                .map(|s| s.nota)
                .filter(|n| (1..=5).contains(n));
            (da_ia, "ia")
        }
    };

    let Some(nota) = nota else {
        // Nem regex nem IA reconheceram nota: o contato escreveu outra coisa. A
        // pesquisa continua aberta até o TTL e a mensagem segue o fluxo normal.
        tracing::debug!(
            atendimento_id = atendimento_id,
            "mensagem em atendimento com pesquisa aberta não continha nota"
        );
        return false;
    };

    let gravou = chamar_rpc(
        &state.pg_client,
        tenant_str,
        "RegistrarAvaliacaoAtendimento",
        // O texto íntegro do cliente vai para a coluna `feedback` — é o comentário
        // dele sobre o atendimento. Não entra em log nem em span (ver abaixo).
        serde_json::json!({
            "atendimento_id": atendimento_id,
            "nota": nota,
            "feedback": texto,
        }),
        causation_id,
        traceparent,
    )
    .await;

    match gravou {
        Ok(v) => {
            let ok = v.get("gravado").and_then(|g| g.as_bool()).unwrap_or(false);
            if ok {
                // Só a nota e a origem: o comentário é PII e fica na coluna.
                tracing::info!(
                    tenant_id = %tenant_uuid,
                    atendimento_id = atendimento_id,
                    nota,
                    origem,
                    "avaliação do contato registrada"
                );
            }
            ok
        }
        Err(e) => {
            tracing::warn!(erro = %e, "falha ao registrar avaliação; mensagem segue o fluxo normal");
            false
        }
    }
}

/// Para onde o bot responde: o `destino` que o `data_postgres` resolveu ou, sem
/// ele, quem escreveu. Com só o LID, os dígitos sozinhos seriam lidos pelo
/// provedor como o telefone de outra pessoa.
fn destino_do_bot(resolucao: &serde_json::Value, remetente: &str) -> String {
    resolucao
        .get("destino")
        .and_then(|v| v.as_str())
        .filter(|d| !d.is_empty())
        .unwrap_or(remetente)
        .to_string()
}

/// Tudo que o acionamento do bot precisa saber, em valores próprios.
///
/// Existe porque a resposta passou a acontecer numa `tokio::spawn` (ver E2): a
/// task sobrevive ao handler que a criou e não pode emprestar nada dele.
struct ContextoBot {
    tenant_uuid: Uuid,
    /// Última mensagem persistida da rajada: recebe a análise que o motor Jev
    /// devolve junto com a resposta.
    mensagem_id: Option<i32>,
    /// V3 — todas as mensagens da rajada cujo texto a IA leu, na ordem do
    /// texto compilado. O `data_postgres` confere a frase de origem contra o
    /// texto delas, e não só contra o da última.
    mensagens_origem_ids: Vec<i32>,
    tenant_str: String,
    atendimento_id: i32,
    instance_id: i32,
    /// Telefone do contato. Vai mascarado para log/auditoria — nunca em claro.
    sender: String,
    event_id: String,
    traceparent: String,
    bot_pode_atender: bool,
    /// D3 — barreira da INSTÂNCIA: `false` cala a IA em todas as conversas
    /// daquele número. Precede o `bot_pode_atender` da conversa.
    instancia_responde_bot: bool,
    /// F2 — barreira do CONTATO (`oraculo_contato.ia_ativa`): `false` cala a
    /// IA para esta pessoa em qualquer conversa e em qualquer conexão. Fica
    /// entre a instância e a conversa.
    contato_ia_ativa: bool,
    atendente_humano_id: Option<i64>,
}

/// Barreira de bot + resposta automática: decide se o assistente responde e, em
/// caso positivo, consulta a IA, envia ao contato e registra no thread.
///
/// `texto_do_contato` é o texto **já agregado** da janela (E2) — não o de uma
/// mensagem isolada. `None` significa "não há fala a responder" (mídia sem
/// legenda, sticker, localização).
async fn acionar_bot(
    state: &AppState,
    ctx: &ContextoBot,
    texto_do_contato: Option<String>,
) -> anyhow::Result<()> {
    let tenant_uuid = ctx.tenant_uuid;
    let atendimento_id = ctx.atendimento_id;

    // Ordem das barreiras: ver `motivo_do_silencio`.
    let motivo_silencio = motivo_do_silencio(ctx, texto_do_contato.is_none());
    if motivo_silencio.is_none() {
        tracing::info!(
            atendimento_id = atendimento_id,
            sender = %mascarar_telefone(&ctx.sender),
            "Assistente virtual respondendo à mensagem..."
        );

        // Último elo da cascata de fallback: só vale quando o tenant não
        // configurou `msg_fallback`. O texto versionado no código existe para que
        // uma config não semeada nunca deixe o contato sem resposta.
        const BOT_TEXT_FALLBACK: &str = "Olá! Sou o assistente virtual. Recebi sua mensagem e ela já está na nossa fila de atendimento. Em breve um atendente falará com você.";

        // N8.5/E4: `msg_fallback` é configurável no painel, persistida e publicada
        // no Redis desde a N6 — e ninguém a lia. O tenant ajustava o texto e o
        // sistema continuava mandando a constante acima.
        //
        // `origem_texto` vai para o log e para a auditoria justamente porque a
        // ausência desse campo foi o que manteve o bug gêmeo (`persona_bot`,
        // corrigido em 28/07) invisível por semanas: sem ele não há como saber, em
        // produção, se a config do tenant está mesmo sendo aplicada.
        let (texto_fallback, origem_texto) = match config_tenant::texto(
            state.redis_conn.as_ref(),
            tenant_uuid,
            "msg_fallback",
        )
        .await
        {
            Some(t) => (t, "tenant"),
            None => (BOT_TEXT_FALLBACK.to_string(), "default"),
        };

        // N2.5: tenta responder via ia_engine (RAG); degrada para o texto fixo em
        // qualquer falha (timeout/indisponibilidade/erro do provedor) — a barreira
        // de bot NUNCA trava o atendimento por causa da IA.
        let pergunta = texto_do_contato.clone().unwrap_or_default();
        let mut transferida_pela_ia = false;
        let (bot_text, confianca_bot, info_ia) = match responder_via_ia(
            state,
            tenant_uuid,
            atendimento_id,
            ctx.mensagem_id,
            &ctx.mensagens_origem_ids,
            &pergunta,
            &ctx.event_id,
            &ctx.traceparent,
        )
        .await
        {
            Ok(mut r) if !r.texto.trim().is_empty() => {
                transferida_pela_ia = r.transferida;
                let texto = std::mem::take(&mut r.texto);
                let confianca = r.confianca;
                (texto, Some(confianca), Some(r))
            }
            Ok(_) => {
                tracing::warn!(
                    atendimento_id = atendimento_id,
                    origem_texto,
                    "ia_engine devolveu resposta vazia; usando fallback"
                );
                state.audit_logger.warn(
                    tenant_uuid,
                    "bot.degradado",
                    "Resposta da IA veio vazia — usando resposta padrão",
                    serde_json::json!({
                        "atendimento_id": atendimento_id,
                        "origem_texto": origem_texto,
                    }),
                    None,
                    None,
                    Some(ctx.event_id.clone()),
                );
                // Sem confiança: este texto não veio da IA, veio da config do
                // tenant (ou da constante). Gravar 0.0 seria mentir na medição.
                (texto_fallback, None, None)
            }
            Err(e) => {
                tracing::warn!(
                    atendimento_id = atendimento_id,
                    origem_texto,
                    "ia_engine indisponível/erro, usando fallback: {:?}",
                    e
                );
                state.audit_logger.warn(
                    tenant_uuid,
                    "bot.degradado",
                    "Falha ao consultar a IA — usando resposta padrão",
                    serde_json::json!({
                        "atendimento_id": atendimento_id,
                        "motivo": e.to_string(),
                        "origem_texto": origem_texto,
                    }),
                    None,
                    None,
                    Some(ctx.event_id.clone()),
                );
                // Sem confiança: este texto não veio da IA, veio da config do
                // tenant (ou da constante). Gravar 0.0 seria mentir na medição.
                (texto_fallback, None, None)
            }
        };
        let bot_text = bot_text.as_str();

        // Chaves exigidas pelo handler de data_whatsapp (main.rs de data_whatsapp,
        // handler_send_whatsapp_message): "id" (db id da instância) e "to_number"
        // (telefone) — não "instance_id"/"to" (bug pré-existente corrigido na N1.3).
        let outbound_payload = serde_json::json!({
            "id": ctx.instance_id,
            "to_number": ctx.sender,
            "text": bot_text,
        });

        let outbound_envelope = Envelope {
            tenant_id: ctx.tenant_str.clone(),
            schema_version: 1,
            message_id: Uuid::now_v7().to_string(),
            causation_id: ctx.event_id.clone(),
            traceparent: ctx.traceparent.clone(),
            occurred_at: chrono::Utc::now().timestamp_millis(),
            kind: MessageKind::Request as i32,
            method: "SendWhatsappMessage".to_string(),
            payload: serde_json::to_vec(&outbound_payload).unwrap_or_default(),
            error: None,
            auth_user_id: 0,
            auth_scopes: escopos_sistema(),
            auth_is_superuser: false,
            flow_permissions: vec![],
            user_agent: String::new(),
        };

        let out_resp = state
            .whatsapp_client
            .call(outbound_envelope, Duration::from_secs(5))
            .await?;
        if out_resp.kind == MessageKind::Error as i32 {
            let err_msg = out_resp
                .error
                .as_ref()
                .map(|e| e.message.as_str())
                .unwrap_or("Erro desconhecido");
            tracing::error!("Falha ao enviar resposta do bot: {}", err_msg);

            // Auditoria de falha de envio outbound (sem corpo da mensagem).
            state.audit_logger.warn(
                tenant_uuid,
                "mensagem.falha_envio",
                "Falha ao enviar resposta automática do assistente virtual",
                serde_json::json!({
                    "atendimento_id": atendimento_id,
                    "recipient": mascarar_telefone(&ctx.sender),
                    "error": err_msg,
                }),
                None,
                None,
                Some(ctx.event_id.clone()),
            );
        } else {
            // Persiste a resposta do bot no thread (remetente "bot" ⇒
            // `gerado_por_ia=true` no INSERT do data_postgres). Sem isto: o
            // atendente não vê no chat o que o bot respondeu, e o próprio bot
            // perde a memória das suas respostas — o `historico` do `Responder` é
            // montado a partir do `GetThread`, então cada turno veria só as falas
            // do contato. Best-effort: a mensagem já foi entregue ao contato, uma
            // falha aqui não deve derrubar o processamento (só deixa o thread
            // incompleto).
            //
            // Não realimenta o loop de envio: `processar_mensagem_persistida` só
            // reage a `sender_id == "atendente"`.
            //
            // O stanzaId devolvido pelo provedor vai junto: é o que correlaciona
            // os webhooks de status (`sent`/`delivered`/`read`) desta resposta com
            // a linha no thread — sem ele, `UpdateMessageStatus` não acha a
            // mensagem e o atendente nunca vê o "entregue/lido" do que o bot
            // respondeu. Também torna a persistência idempotente se o evento for
            // reentregue pela PEL.
            let stanza_bot = serde_json::from_slice::<serde_json::Value>(&out_resp.payload)
                .ok()
                .and_then(|v| {
                    v.get("message_id")
                        .and_then(|m| m.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_default();
            if let Err(e) = chamar_rpc(
                &state.pg_client,
                &ctx.tenant_str,
                "PersistMessage",
                serde_json::json!({
                    "atendimento_id": atendimento_id,
                    "content": bot_text,
                    "sender_id": REMETENTE_BOT,
                    "tipo": "texto",
                    "message_id_whatsapp": stanza_bot,
                    // Já entregue ao contato pelo envio acima.
                    "ja_entregue": true,
                    // D1, passo 1: a confiança da IA passa a ser gravada. Fica na
                    // linha da resposta porque o bot responde a uma rajada
                    // agregada — não existe "a mensagem respondida". Ausente
                    // quando o texto veio do fallback, e não da IA.
                    "confianca": confianca_bot,
                    // Plano ia-engine-jev: a escala da confiança muda com o
                    // motor (cosseno × probabilidade) — sem o motor ao lado,
                    // o histórico mistura as duas.
                    "motor": info_ia.as_ref().map(|i| i.motor.as_str()),
                    "modelo": info_ia.as_ref().map(|i| i.modelo.as_str()),
                }),
                &ctx.event_id,
                &ctx.traceparent,
            )
            .await
            {
                tracing::warn!(
                    atendimento_id = atendimento_id,
                    erro = %e,
                    "falha ao persistir a resposta do bot no thread (mensagem já entregue ao contato)"
                );
            }

            // Auditoria de barreira de bot (respondeu) e do envio outbound.
            // B4 — a decisão fica registrada ao lado da confiança: é o par que
            // permite calibrar os limiares depois. Número, não conteúdo — a
            // pergunta e a resposta continuam só no banco.
            let minima_automatica = config_tenant::numero(
                state.redis_conn.as_ref(),
                tenant_uuid,
                "confianca_minima_automatica",
            )
            .await
            .unwrap_or(0.8);
            // Motor Jev: a decisão vem dele (com limiares na escala certa);
            // motor atual ou reserva: a regra do B4 sobre a confiança.
            let decisao = match info_ia.as_ref().map(|i| i.decisao_motor.as_str()) {
                Some("a_revisar") => "revisao",
                Some("automatica") => "automatica",
                Some("transferida") => "transferida",
                Some("sem_info") => "sem_info",
                Some("barrada") => "barrada",
                _ => decisao_da_resposta(confianca_bot, transferida_pela_ia, minima_automatica),
            };
            // P16 — a resposta saiu, mas abaixo da confiança automática: o
            // cartão ganha a marca "revisar". Best-effort — falhar aqui não
            // desfaz a resposta que já foi enviada.
            if decisao == "revisao" {
                if let Err(e) = chamar_rpc(
                    &state.pg_client,
                    &ctx.tenant_str,
                    "DefinirRevisaoPendente",
                    serde_json::json!({ "atendimento_id": atendimento_id, "pendente": true }),
                    &ctx.event_id,
                    &ctx.traceparent,
                )
                .await
                {
                    tracing::warn!(erro = %e, "falha ao marcar a resposta para revisão");
                }
            }
            tracing::info!(
                atendimento_id,
                confianca = confianca_bot,
                decisao,
                "resposta do bot decidida"
            );
            state.audit_logger.info(
                tenant_uuid,
                "bot.respondeu",
                "Resposta automática do assistente virtual enviada com sucesso",
                serde_json::json!({
                    "atendimento_id": atendimento_id,
                    "recipient": mascarar_telefone(&ctx.sender),
                    "confianca": confianca_bot,
                    "decisao": decisao,
                    "motor": info_ia.as_ref().map(|i| i.motor.as_str()),
                    "modelo": info_ia.as_ref().map(|i| i.modelo.as_str()),
                    // No motor Jev, a confiança É a resposta apoiada na base.
                    "resposta_apoiada": info_ia
                        .as_ref()
                        .filter(|i| i.motor == "jev")
                        .and(confianca_bot),
                    "ato": info_ia.as_ref().map(|i| i.ato.as_str()),
                    "escalada": info_ia.as_ref().map(|i| i.escalada).unwrap_or(false),
                    "reserva": info_ia
                        .as_ref()
                        .map(|i| i.decisao_motor == "reserva")
                        .unwrap_or(false),
                }),
                None,
                None,
                Some(ctx.event_id.clone()),
            );
            state.audit_logger.info(
                tenant_uuid,
                "mensagem.enviada",
                "Mensagem outbound enviada com sucesso via data_whatsapp",
                serde_json::json!({
                    "atendimento_id": atendimento_id,
                    "recipient": mascarar_telefone(&ctx.sender),
                }),
                None,
                None,
                Some(ctx.event_id.clone()),
            );
        }
    } else {
        // Barreira de bot impediu a resposta automática (instância desligada,
        // humano ativo, flag da conversa desligada, ou mensagem sem texto).
        //
        // O motivo vai explícito: "por que o bot não respondeu?" é a pergunta que
        // chega ao suporte, e sem ele a trilha diz que houve barreira sem dizer
        // qual das quatro.
        state.audit_logger.info(
            tenant_uuid,
            "bot.silenciado",
            "Assistente virtual silenciado para o atendimento",
            serde_json::json!({
                "atendimento_id": atendimento_id,
                "instancia_responde_bot": ctx.instancia_responde_bot,
                "contato_ia_ativa": ctx.contato_ia_ativa,
                "bot_pode_atender": ctx.bot_pode_atender,
                "humano_ativo": ctx.atendente_humano_id.is_some(),
                "sem_texto": texto_do_contato.is_none(),
                "motivo": motivo_silencio.unwrap_or("sem_texto"),
            }),
            None,
            None,
            Some(ctx.event_id.clone()),
        );
    }

    Ok(())
}

/// Por que o bot não responde, ou `None` quando responde.
///
/// Ordem das barreiras, da mais externa para a mais interna — a primeira que
/// barra dá o motivo:
///  1. `instancia_desligada` → nenhuma conversa daquele número é respondida;
///  2. `contato`             → F2: a IA deste contato está desligada
///     (`oraculo_contato.ia_ativa`), em qualquer conversa e conexão;
///  3. `conversa_desligada`  → `bot_pode_atender` (assumir o atendimento zera);
///  4. `humano_ativo`        → `atendente_humano_id`;
///  5. `sem_texto`           → mídia sem legenda, sticker, localização.
///
/// O motivo vai para o `bot.silenciado`: "por que o bot não respondeu?" é a
/// pergunta que chega ao suporte.
fn motivo_do_silencio(ctx: &ContextoBot, sem_texto: bool) -> Option<&'static str> {
    if !ctx.instancia_responde_bot {
        Some("instancia_desligada")
    } else if !ctx.contato_ia_ativa {
        Some("contato")
    } else if !ctx.bot_pode_atender {
        Some("conversa_desligada")
    } else if ctx.atendente_humano_id.is_some() {
        Some("humano_ativo")
    } else if sem_texto {
        Some("sem_texto")
    } else {
        None
    }
}

/// Rótulo curto e estável do tipo de mídia (usado no caminho da chave do R2 e no
/// atributo `media_type` do span/telemetria).
fn rotulo_media_type(t: &domain_whatsapp::MediaType) -> &'static str {
    match t {
        domain_whatsapp::MediaType::Image => "image",
        domain_whatsapp::MediaType::Audio => "audio",
        domain_whatsapp::MediaType::Video => "video",
        domain_whatsapp::MediaType::Document => "document",
        // Figurinha é imagem para o atendente; o app só reconhece os quatro tipos acima.
        domain_whatsapp::MediaType::Sticker => "image",
        _ => "other",
    }
}

/// Extrai o `trace-id` do traceparent W3C (`00-<trace-id>-<span-id>-<flags>`) para
/// registrar como atributo de span; devolve o próprio valor quando o formato foge do padrão.
fn trace_id_de(traceparent: &str) -> &str {
    traceparent.split('-').nth(1).unwrap_or(traceparent)
}

/// Prazo do `DownloadWhatsappMedia`: o data_whatsapp espera a Evolution por até
/// 60 s (`TIMEOUT_REQUISICAO_SEGUNDOS` em infrastructure_evolution) e devolve o
/// arquivo inteiro em base64; o worker desistir em 5 s jogava fora downloads
/// grandes que ainda iam terminar. O pipeline de mídia roda em task própria
/// (`tokio::spawn`), fora do handler do evento: prazo longo aqui não aproxima o
/// handler do limite de reprocessamento da PEL. A folga acima dos 60 s cobre o
/// data_whatsapp codificar e devolver dezenas de MB depois que a Evolution
/// responde perto do limite.
const PRAZO_DOWNLOAD_MIDIA: Duration = Duration::from_secs(90);

/// Teto da mídia baixada, em bytes: o mesmo `SMARTCORE_MEDIA_MAX_BYTES` (padrão
/// 20 MiB) que o data_whatsapp aplica; valor ausente ou inválido cai no padrão.
fn limite_midia_bytes() -> u64 {
    std::env::var("SMARTCORE_MEDIA_MAX_BYTES")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(20 * 1024 * 1024)
}

/// `Some(tamanho)` quando o `fileLength` declarado passa do teto e a mídia deve
/// ser recusada antes do download. No limite exato ou sem tamanho declarado,
/// segue (a checagem depois do download no data_whatsapp continua valendo).
fn excede_limite_declarado(tamanho_declarado: Option<u64>, max_bytes: u64) -> Option<u64> {
    tamanho_declarado.filter(|n| *n > max_bytes)
}

/// Prazo do `PutFile` de mídia: 15 s de base + 1 s por MiB de base64, com teto
/// de 120 s. O data_storage decodifica o base64 e sobe ao R2 numa chamada só; o
/// tempo cresce com o tamanho, e o prazo padrão (5 s) não cobria vídeo.
fn prazo_put_file_midia(tamanho_base64: usize) -> Duration {
    let mib = (tamanho_base64 / (1024 * 1024)) as u64;
    Duration::from_secs((15 + mib).min(120))
}

/// Pipelines de mídia na etapa download + upload ao mesmo tempo. Cada um segura
/// o base64 inteiro (dezenas de MB por vídeo) por minutos quando o R2 está lento
/// (prazo do download + até três `PutFile`); sem teto, uma rajada de vídeos
/// estourava a memória do worker. Os demais esperam a vez — a URL da CDN vale
/// ~1h, folga de sobra para a fila.
const MIDIAS_EM_TRANSFERENCIA: usize = 4;

fn semaforo_transferencia_midia() -> &'static tokio::sync::Semaphore {
    static SEMAFORO: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    SEMAFORO.get_or_init(|| tokio::sync::Semaphore::new(MIDIAS_EM_TRANSFERENCIA))
}

/// P2a — bytes decodificados de um base64 sem decodificá-lo (o binário pode ter
/// dezenas de MB). Vale com e sem `=` de preenchimento; espaços e quebras de linha
/// não contam.
fn bytes_do_base64(base64: &str) -> i64 {
    let caracteres = base64
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .count() as i64;
    caracteres * 3 / 4
}

/// P2a — campos do ponteiro da mídia para o `AnexarAnaliseMidia`: chave do objeto,
/// mimetype, tamanho, nome original (só documento) e a marca de nota de voz.
///
/// O nome vem de `documentMessage.fileName` e é PII: vai no payload da RPC (para a
/// bolha mostrar), nunca em log ou span.
fn ponteiro_da_midia(
    file_key: &str,
    mime: &str,
    tamanho: i64,
    media_type: &domain_whatsapp::MediaType,
    media_payload: &serde_json::Value,
) -> serde_json::Value {
    let nome = match media_type {
        domain_whatsapp::MediaType::Document => media_payload
            .get("fileName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty()),
        _ => None,
    };
    let is_ptt = match media_type {
        domain_whatsapp::MediaType::Audio => media_payload.get("ptt").and_then(|v| v.as_bool()),
        _ => None,
    };
    serde_json::json!({
        "arquivo_midia": file_key,
        "mimetype": (!mime.is_empty()).then_some(mime),
        "tamanho": (tamanho > 0).then_some(tamanho),
        "nome_arquivo": nome,
        "is_ptt": is_ptt,
    })
}

/// F5 — chave da miniatura no R2: a da mídia com sufixo fixo. Fica no mesmo
/// prefixo do tenant e da conexão, e a mesma imagem reenviada reaproveita o
/// objeto (a chave da mídia já é o hash do conteúdo).
fn chave_da_miniatura(file_key: &str) -> String {
    format!("{file_key}-miniatura")
}

/// F5 — grava a miniatura JPEG da imagem (`JPEGThumbnail`) e devolve a chave.
///
/// Só imagem; miniatura ausente, grande demais (> 16 KB) ou que não é JPEG fica
/// de fora com `debug` (o conteúdo nunca vai para log). Falha do storage não
/// derruba nada: a mensagem segue sem miniatura.
async fn gravar_miniatura(
    state: &AppState,
    tenant_str: &str,
    file_key: &str,
    media_type: &domain_whatsapp::MediaType,
    media_payload: &serde_json::Value,
    causation_id: &str,
    traceparent: &str,
) -> Option<String> {
    if !matches!(media_type, domain_whatsapp::MediaType::Image) {
        return None;
    }
    let bytes = match domain_whatsapp::miniatura::da_imagem(media_payload) {
        domain_whatsapp::miniatura::Miniatura::Jpeg(b) => b,
        domain_whatsapp::miniatura::Miniatura::Ausente => return None,
        domain_whatsapp::miniatura::Miniatura::Descartada(motivo) => {
            tracing::debug!(motivo, "miniatura da imagem descartada");
            return None;
        }
    };
    let chave = chave_da_miniatura(file_key);
    let conteudo = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
    match chamar_rpc(
        &state.storage_client,
        tenant_str,
        "PutFile",
        serde_json::json!({
            "file_name": chave,
            "content_base64": conteudo,
            "content_type": "image/jpeg",
        }),
        causation_id,
        traceparent,
    )
    .await
    {
        Ok(_) => Some(chave),
        Err(e) => {
            tracing::warn!(erro = %e, "falha ao gravar a miniatura da imagem; segue sem ela");
            None
        }
    }
}

/// Pipeline de mídia (N6.1/P2a): baixa o binário da mídia da Evolution (via
/// `data_whatsapp`), grava no R2 (via `data_storage`, com `Content-Type`), grava
/// **logo em seguida** o ponteiro + metadados na mensagem (via `data_postgres`) e
/// avisa o realtime com `mensagem.midia_disponivel` — a bolha mostra o anexo sem
/// esperar a IA. Só então pede transcrição/análise ao `ia_engine` e anexa o
/// resultado numa segunda chamada. Roda em background (fire-and-forget): TODA
/// falha aqui degrada graciosamente — a mensagem já está no chat. Nunca propaga
/// erro nem faz pânico.
///
/// `skip_all`: `media_payload`/`raw_event` carregam metadados da mídia (potencial
/// PII) e o base64 nunca entra no span; só ids de correlação. `error_code` é
/// preenchido via `Span::record` quando alguma etapa falha; `ponteiro_ms` é o
/// tempo até o anexo ficar visível e `resultado` resume o desfecho
/// (`ok` | `parcial` — anexo visível, IA/análise ausente | `falhou` — sem anexo).
#[allow(clippy::too_many_arguments)]
#[tracing::instrument(
    skip_all,
    name = "midia.pipeline",
    fields(
        tenant_id = %tenant_uuid,
        trace_id = %trace_id_de(traceparent),
        message_id = mensagem_id,
        media_type = %rotulo_media_type(&media_type),
        error_code = tracing::field::Empty,
        ponteiro_ms = tracing::field::Empty,
        resultado = tracing::field::Empty,
    )
)]
async fn processar_pipeline_midia(
    state: &AppState,
    tenant_uuid: Uuid,
    tenant_str: &str,
    instance_id: i32,
    atendimento_id: i32,
    mensagem_id: i32,
    media_type: domain_whatsapp::MediaType,
    media_mime: Option<String>,
    media_payload: serde_json::Value,
    raw_event: &serde_json::Value,
    causation_id: &str,
    traceparent: &str,
    analisar: bool,
) {
    let span = tracing::Span::current();
    // Até o ponteiro ser gravado, qualquer saída antecipada é "sem anexo".
    span.record("resultado", "falhou");
    let inicio = std::time::Instant::now();
    let tipo_str = rotulo_media_type(&media_type);

    // A URL da CDN do WhatsApp expira em ~1h, por isso o download é disparado
    // imediatamente após a persistência (fila curta).
    // O downloadmedia espera só a mensagem do WhatsApp (`{"audioMessage": …}`),
    // não o evento inteiro: com o `data` completo a Evolution responde
    // "invalid media type" e nenhuma mídia era salva.
    let message = match raw_event.get("data").and_then(|d| d.get("message")) {
        Some(d) if d.is_object() => d.clone(),
        _ => {
            span.record("error_code", "sem_data");
            tracing::warn!("pipeline de mídia abortado: evento sem a mensagem do WhatsApp");
            return;
        }
    };

    // 0. Mídia declarada acima do teto: recusa antes do download. Baixar para só
    // depois medir trazia o arquivo inteiro em base64 para a memória (e segurava
    // uma vaga de transferência) para o data_whatsapp recusar do mesmo jeito.
    let max_bytes = limite_midia_bytes();
    let tamanho_declarado = domain_whatsapp::file_length_declarado(&media_payload);
    if let Some(declarado) = excede_limite_declarado(tamanho_declarado, max_bytes) {
        span.record("error_code", "download_falhou");
        tracing::warn!(
            motivo = "excede_limite",
            tamanho_declarado = declarado,
            limite_bytes = max_bytes,
            "download de mídia recusado antes do RPC: acima do limite; análise ausente"
        );
        return;
    }

    // Vaga na etapa que segura o binário (download + upload); solta logo depois
    // do upload, antes da IA. O semáforo nunca é fechado: `acquire` só falharia
    // se fosse.
    let vaga = semaforo_transferencia_midia().acquire().await.ok();

    // 1. Download da mídia (data_whatsapp). Erros 401/400/500 da Evolution são
    // transitório-terminais (token/mediaKey/URL expirados): não vale retry tardio —
    // o próprio erro já vem tratado do data_whatsapp; aqui só degradamos.
    // `file_length` (opcional; `null` quando não declarado) deixa o data_whatsapp
    // recusar antes de pedir o arquivo à Evolution.
    let mut download = match chamar_rpc_com_prazo(
        &state.whatsapp_client,
        tenant_str,
        "DownloadWhatsappMedia",
        serde_json::json!({
            "id": instance_id,
            "message": message,
            "file_length": tamanho_declarado,
        }),
        causation_id,
        traceparent,
        PRAZO_DOWNLOAD_MIDIA,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            span.record("error_code", "download_falhou");
            tracing::warn!(erro = %e, "download de mídia falhou; análise ausente");
            return;
        }
    };

    // Tira o base64 da resposta em vez de copiar: a resposta vive até o fim da
    // função e não deve segurar uma segunda cópia do binário.
    let base64 = match download.get_mut("base64").map(serde_json::Value::take) {
        Some(serde_json::Value::String(s)) => s,
        _ => String::new(),
    };
    if base64.is_empty() {
        span.record("error_code", "midia_vazia");
        tracing::warn!("download de mídia retornou base64 vazio; análise ausente");
        return;
    }
    let mime = download
        .get("mime_type")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or(media_mime)
        .unwrap_or_default();

    // 2. Grava o binário no R2 (data_storage). Chave content-addressable:
    // media/{tenant}/{instance}/{type}/{hash}. O hash do base64 (determinístico a
    // partir do conteúdo) garante dedup e evita colisão entre mídias distintas.
    let hash = {
        let mut hasher = Sha256::new();
        hasher.update(base64.as_bytes());
        format!("{:x}", hasher.finalize())
    };
    let file_key = format!("media/{tenant_str}/{instance_id}/{tipo_str}/{hash}");
    let tamanho = bytes_do_base64(&base64);

    // P2a: `content_type` vira metadado do objeto no R2 — sem ele o player recebe
    // `application/octet-stream` e não toca.
    //
    // Prazo proporcional ao tamanho e repetição em erro transitório: com o prazo
    // padrão (5 s) um vídeo de alguns MB expirava no worker enquanto o
    // data_storage ainda subia para o R2 — a mensagem ficava sem arquivo e sem
    // análise (02/12, message_id 13152). Repetir é seguro: a chave é o hash do
    // conteúdo e o PutFile sobrescreve o mesmo objeto.
    let prazo_put = prazo_put_file_midia(base64.len());
    // `Value::String(base64)` move a string para o payload; o `json!` só a
    // emprestaria e clonaria, deixando duas cópias vivas durante o upload.
    if let Err(e) = chamar_rpc_com_retentativa(
        &state.storage_client,
        tenant_str,
        "PutFile",
        serde_json::json!({
            "file_name": file_key,
            "content_base64": serde_json::Value::String(base64),
            "content_type": (!mime.is_empty()).then_some(mime.as_str()),
        }),
        causation_id,
        traceparent,
        prazo_put,
        &BACKOFF_PUT_FILE_MIDIA,
    )
    .await
    {
        span.record("error_code", "storage_falhou");
        tracing::warn!(erro = %e, "falha ao gravar mídia no storage; análise ausente");
        return;
    }
    // O binário já está no R2 (o base64 foi consumido pelo payload): a vaga da
    // transferência fica livre antes da IA.
    drop(vaga);

    // 2a. F5 — a miniatura que o WhatsApp manda junto com a imagem vai ao R2 ao
    // lado da mídia e entra no mesmo ponteiro: o chat a mostra enquanto a
    // imagem completa baixa. Best-effort: sem ela, a bolha é a de sempre.
    let chave_miniatura = gravar_miniatura(
        state,
        tenant_str,
        &file_key,
        &media_type,
        &media_payload,
        causation_id,
        traceparent,
    )
    .await;

    // 2b. P2a — ponteiro + metadados na mensagem ANTES da IA, e aviso ao realtime:
    // a bolha mostra o anexo assim que ele existe. Se esta gravação falhar, a
    // segunda chamada (depois da IA) leva o ponteiro de novo.
    let mut ponteiro = ponteiro_da_midia(&file_key, &mime, tamanho, &media_type, &media_payload);
    if let Some(chave) = &chave_miniatura {
        ponteiro["arquivo_miniatura"] = serde_json::json!(chave);
    }
    let ponteiro_gravado = match chamar_rpc(
        &state.pg_client,
        tenant_str,
        "AnexarAnaliseMidia",
        {
            let mut p = ponteiro.clone();
            p["mensagem_id"] = serde_json::json!(mensagem_id);
            p
        },
        causation_id,
        traceparent,
    )
    .await
    {
        Ok(_) => {
            span.record("ponteiro_ms", inicio.elapsed().as_millis() as i64);
            span.record("resultado", "parcial");
            publicar_realtime_unico(
                state,
                tenant_uuid,
                "mensagem.midia_disponivel",
                &mensagem_id.to_string(),
                serde_json::json!({
                    "atendimento_id": atendimento_id,
                    "mensagem_id": mensagem_id,
                }),
            )
            .await;
            true
        }
        Err(e) => {
            span.record("error_code", "ponteiro_falhou");
            tracing::warn!(erro = %e, "falha ao gravar o ponteiro da mídia; nova tentativa após a IA");
            false
        }
    };
    // Na segunda chamada vai só o que ainda falta gravar.
    let ponteiro_pendente = (!ponteiro_gravado).then_some(&ponteiro);

    // Desfecho comum de todas as saídas daqui em diante (`anexar_analise_midia`):
    // grava o que ainda falta (ponteiro pendente e/ou análise) e registra
    // `resultado` no span.
    let anexo = ContextoAnexo {
        tenant_uuid,
        tenant_str,
        atendimento_id,
        mensagem_id,
        tipo_str,
        inicio,
        causation_id,
        traceparent,
        ponteiro_pendente,
    };

    // 3. Config de IA do tenant (mesmo provider/api_key do LLM é reusado para
    // transcrição/visão neste ciclo — simplificação conhecida; providers dedicados
    // de transcrição/visão ficam para uma continuação). Resolvida ANTES do presign
    // porque o kill-switch de transcrição pode dispensar as duas etapas seguintes.
    if !analisar {
        anexar_analise_midia(state, &span, anexo, DesfechoAnalise::Dispensada).await;
        return;
    }

    let cfg_midia = match transcricao_habilitada(state, tenant_str, causation_id, traceparent).await
    {
        Ok(p) => p,
        Err(e) => {
            span.record("error_code", "config_falhou");
            tracing::warn!(erro = %e, "falha ao resolver config de IA; análise ausente");
            let falha = DesfechoAnalise::Falhou("config_falhou");
            anexar_analise_midia(state, &span, anexo, falha).await;
            return;
        }
    };

    // N6.4 (passo 4): kill-switch de transcrição por tenant. Desligado, o áudio
    // ainda vai para o R2 e o ponteiro é persistido (o atendente continua podendo
    // ouvir) — só a chamada à IA, o presign que a alimenta e o custo por minuto
    // transcrito são dispensados.
    let audio_sem_transcricao =
        matches!(media_type, domain_whatsapp::MediaType::Audio) && !cfg_midia;
    if audio_sem_transcricao {
        tracing::debug!("transcrição desligada para o tenant; persistindo só o ponteiro do áudio");
        anexar_analise_midia(state, &span, anexo, DesfechoAnalise::Dispensada).await;
        return;
    }

    // 4. URL pré-assinada para o ia_engine (Python) conseguir buscar o binário.
    let media_url = match chamar_rpc(
        &state.storage_client,
        tenant_str,
        "PresignFile",
        serde_json::json!({ "file_name": file_key, "expires_in": 3600 }),
        causation_id,
        traceparent,
    )
    .await
    {
        Ok(v) => v
            .get("url")
            .and_then(|u| u.as_str())
            .unwrap_or_default()
            .to_string(),
        Err(e) => {
            span.record("error_code", "presign_falhou");
            tracing::warn!(erro = %e, "falha ao pré-assinar URL da mídia; análise ausente");
            let falha = DesfechoAnalise::Falhou("presign_falhou");
            anexar_analise_midia(state, &span, anexo, falha).await;
            return;
        }
    };

    let media_ref = ia_engine::client::MediaRefInput {
        url: media_url,
        mimetype: mime,
        file_name: file_key.clone(),
    };

    // 5. Transcrição (áudio) ou interpretação (imagem/vídeo). Documento não passa por
    // IA neste ciclo — só o ponteiro é persistido. Falha na IA degrada: o ponteiro
    // já está gravado (ou vai na chamada final, se a primeira falhou).
    let desfecho = analisar_midia_na_ia(state, tenant_str, tipo_str, media_ref, traceparent).await;
    if let DesfechoAnalise::Falhou(_) = &desfecho {
        span.record("error_code", "ia_falhou");
    }

    // 6. Segunda chamada: só análise/resumo (e o ponteiro, se a primeira falhou).
    let transcricao = match &desfecho {
        DesfechoAnalise::Analisada { analise, .. } if tipo_str == "audio" => Some(analise.clone()),
        _ => None,
    };
    anexar_analise_midia(state, &span, anexo, desfecho).await;

    // 6b. Sentimento (N6.5): áudio transcrito também avalia o tom da conversa,
    // best-effort, em background — não atrasa o retorno deste pipeline.
    if let Some(texto) = transcricao {
        let state_sentimento = state.clone();
        let tenant_str_owned = tenant_str.to_string();
        let causation = causation_id.to_string();
        let traceparent_owned = traceparent.to_string();
        tokio::spawn(async move {
            avaliar_sentimento_best_effort(
                &state_sentimento,
                tenant_uuid,
                &tenant_str_owned,
                atendimento_id,
                &texto,
                &causation,
                &traceparent_owned,
            )
            .await;
        });
    }
}

/// O que a IA devolveu para uma mídia. `analise`/`resumo` derivam de conteúdo do
/// contato: nada aqui implementa `Debug`, para não parar em log.
pub(crate) enum DesfechoAnalise {
    Analisada {
        analise: String,
        resumo: String,
    },
    /// Motivo curto (`IaEngineError::motivo`), sem a mensagem de fora.
    Falhou(&'static str),
    /// Não era para passar pela IA: documento, transcrição desligada, grupo.
    Dispensada,
}

impl DesfechoAnalise {
    /// `midia.analisada` só quando houve análise. Antes a falha saía com o mesmo
    /// nome, e a trilha dizia que estava tudo certo.
    fn evento_de_auditoria(&self) -> Option<&'static str> {
        match self {
            DesfechoAnalise::Analisada { .. } => Some("midia.analisada"),
            DesfechoAnalise::Falhou(_) => Some("midia.analise_falhou"),
            DesfechoAnalise::Dispensada => None,
        }
    }
}

/// Pede a transcrição (áudio) ou a descrição (imagem e vídeo) ao `ia_engine` e
/// conta o desfecho. Não grava nem publica nada.
pub(crate) async fn analisar_midia_na_ia(
    state: &AppState,
    tenant_str: &str,
    tipo_str: &'static str,
    media: ia_engine::client::MediaRefInput,
    traceparent: &str,
) -> DesfechoAnalise {
    let resposta = match tipo_str {
        "audio" => state
            .ia_client
            .transcribe(
                ia_engine::client::TranscribeInput {
                    tenant_id: tenant_str.to_string(),
                    media,
                    language: String::new(),
                },
                traceparent,
            )
            .await
            .map(|out| (out.transcricao, out.resumo)),
        "image" | "video" => state
            .ia_client
            .interpret_media(
                ia_engine::client::InterpretMediaInput {
                    tenant_id: tenant_str.to_string(),
                    media,
                    media_type: tipo_str.to_string(),
                },
                traceparent,
            )
            .await
            .map(|out| (out.analise, out.resumo)),
        _ => return DesfechoAnalise::Dispensada,
    };
    let desfecho = match resposta {
        // O interruptor global do ia_engine responde vazio, sem erro: não é falha.
        Ok((analise, _)) if analise.trim().is_empty() => DesfechoAnalise::Dispensada,
        Ok((analise, resumo)) => DesfechoAnalise::Analisada { analise, resumo },
        Err(e) => {
            tracing::warn!(erro = %e, tipo = tipo_str, "análise de mídia falhou");
            DesfechoAnalise::Falhou(e.motivo())
        }
    };
    observability::usage_metrics::registrar_midia_analise(
        tipo_str,
        match &desfecho {
            DesfechoAnalise::Analisada { .. } => "analisada",
            DesfechoAnalise::Falhou("sem_fala") => "sem_fala",
            DesfechoAnalise::Falhou(_) => "falhou",
            DesfechoAnalise::Dispensada => "desligada",
        },
    );
    desfecho
}

/// Contexto do desfecho do pipeline de mídia: ids de correlação e o ponteiro que
/// ainda falta gravar (`None` quando a gravação logo após o upload deu certo).
#[derive(Clone, Copy)]
struct ContextoAnexo<'a> {
    tenant_uuid: Uuid,
    tenant_str: &'a str,
    atendimento_id: i32,
    mensagem_id: i32,
    tipo_str: &'static str,
    inicio: std::time::Instant,
    causation_id: &'a str,
    traceparent: &'a str,
    ponteiro_pendente: Option<&'a serde_json::Value>,
}

/// Desfecho do pipeline de mídia: grava análise/resumo (e o ponteiro, se a
/// gravação logo após o upload falhou), avisa o realtime quando o anexo só agora
/// ficou visível, audita `midia.analisada` ou `midia.analise_falhou` e registra
/// `resultado` no span `midia.pipeline` (recebido em `span`). Mídia dispensada da
/// IA não gera nenhum dos dois: não houve análise.
///
/// Sem nada a gravar (ponteiro já salvo e análise vazia — documento, IA falhou,
/// transcrição desligada) não chama o `data_postgres`: a primeira chamada já fez
/// o que importa.
///
/// `analise`/`resumo` derivam de conteúdo do contato (PII) e nunca entram no
/// span nem na auditoria — só ids, tipo e duração.
async fn anexar_analise_midia(
    state: &AppState,
    span: &tracing::Span,
    ctx: ContextoAnexo<'_>,
    desfecho: DesfechoAnalise,
) {
    let (analise, resumo) = match &desfecho {
        DesfechoAnalise::Analisada { analise, resumo } => (analise.as_str(), resumo.as_str()),
        _ => ("", ""),
    };
    let completo = !matches!(desfecho, DesfechoAnalise::Falhou(_));
    let mut payload = ctx
        .ponteiro_pendente
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    payload["mensagem_id"] = serde_json::json!(ctx.mensagem_id);
    if !analise.is_empty() {
        payload["analise"] = serde_json::json!(analise);
    }
    if !resumo.is_empty() {
        payload["resumo"] = serde_json::json!(resumo);
    }
    let ha_o_que_gravar =
        ctx.ponteiro_pendente.is_some() || !analise.is_empty() || !resumo.is_empty();

    if ha_o_que_gravar {
        if let Err(e) = chamar_rpc(
            &state.pg_client,
            ctx.tenant_str,
            "AnexarAnaliseMidia",
            payload,
            ctx.causation_id,
            ctx.traceparent,
        )
        .await
        {
            span.record("error_code", "persist_falhou");
            // Sem o ponteiro, a mensagem fica sem anexo; com ele, só sem análise.
            span.record(
                "resultado",
                if ctx.ponteiro_pendente.is_some() {
                    "falhou"
                } else {
                    "parcial"
                },
            );
            tracing::warn!(erro = %e, "falha ao anexar análise de mídia à mensagem");
            return;
        }
    }

    // O ponteiro entrou só agora (a primeira gravação tinha falhado): é aqui que
    // o anexo fica visível, então é aqui que o realtime é avisado.
    if ctx.ponteiro_pendente.is_some() {
        span.record("ponteiro_ms", ctx.inicio.elapsed().as_millis() as i64);
        publicar_realtime_unico(
            state,
            ctx.tenant_uuid,
            "mensagem.midia_disponivel",
            &ctx.mensagem_id.to_string(),
            serde_json::json!({
                "atendimento_id": ctx.atendimento_id,
                "mensagem_id": ctx.mensagem_id,
            }),
        )
        .await;
    }

    // C6: Publicar evento quando a análise foi completada (transcrição/descrição)
    if completo && (!analise.is_empty() || !resumo.is_empty()) {
        publicar_realtime_unico(
            state,
            ctx.tenant_uuid,
            "mensagem.midia_analisada",
            &ctx.mensagem_id.to_string(),
            serde_json::json!({
                "atendimento_id": ctx.atendimento_id,
                "mensagem_id": ctx.mensagem_id,
                "tipo": ctx.tipo_str,
            }),
        )
        .await;
    }

    span.record("resultado", if completo { "ok" } else { "parcial" });

    // Auditoria sem conteúdo/transcrição — só metadados operacionais. O download
    // em si não gera evento (o span já o rastreia).
    auditar_analise_midia(
        state,
        ctx.tenant_uuid,
        ctx.mensagem_id,
        ctx.tipo_str,
        ctx.inicio,
        ctx.causation_id,
        &desfecho,
    );
}

/// Audita o desfecho da análise: INFO quando analisada, WARN com o motivo quando
/// a IA falhou, nada quando a mídia não passa pela IA.
pub(crate) fn auditar_analise_midia(
    state: &AppState,
    tenant_uuid: Uuid,
    mensagem_id: i32,
    tipo_str: &'static str,
    inicio: std::time::Instant,
    causation_id: &str,
    desfecho: &DesfechoAnalise,
) {
    let Some(evento) = desfecho.evento_de_auditoria() else {
        return;
    };
    let mut contexto = serde_json::json!({
        "mensagem_id": mensagem_id,
        "tipo": tipo_str,
        "duracao_ms": inicio.elapsed().as_millis() as i64,
    });
    let correlacao = Some(causation_id.to_string());
    if let DesfechoAnalise::Falhou(motivo) = desfecho {
        contexto["motivo"] = serde_json::json!(motivo);
        state.audit_logger.warn(
            tenant_uuid,
            evento,
            "A IA não analisou a mídia; o anexo segue sem descrição",
            contexto,
            None,
            None,
            correlacao,
        );
    } else {
        state.audit_logger.info(
            tenant_uuid,
            evento,
            "Mídia recebida analisada e anexada à mensagem",
            contexto,
            None,
            None,
            correlacao,
        );
    }
}

/// Resolve a config de provider de IA do tenant (via `ResolverConfigIa` no
/// Lê o kill-switch de transcrição do tenant (N6.4) via `ResolverConfigIa`.
///
/// Antes esta função também montava o provedor de LLM para transcrição/visão;
/// isso saiu daqui quando o `ia_engine` passou a ler a config direto do Redis
/// (ver `gerenciamento_configuracoes_ia.md`). O que resta é decisão do worker:
/// gastar ou não uma transcrição paga antes de chamar a IA.
async fn transcricao_habilitada(
    state: &AppState,
    tenant_str: &str,
    causation_id: &str,
    traceparent: &str,
) -> anyhow::Result<bool> {
    let cfg = chamar_rpc(
        &state.pg_client,
        tenant_str,
        "ResolverConfigIa",
        serde_json::json!({}),
        causation_id,
        traceparent,
    )
    .await?;
    // Ausente na resposta = desligado (conservador): a transcrição custa
    // dinheiro/latência por áudio recebido.
    Ok(cfg
        .get("transcription_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

/// Avalia o sentimento de uma mensagem inbound (texto ou transcrição de áudio) e
/// persiste a leitura mais recente no atendimento (N6.5). Best-effort: qualquer
/// falha (config/RPC/parsing) só significa "sentimento não atualizado desta vez",
/// nunca afeta o atendimento. `skip_all`: o texto da mensagem é PII e nunca entra
/// no span — só a nota (número) é registrada.
#[tracing::instrument(
    skip_all,
    name = "ia.sentimento",
    fields(tenant_id = %tenant_uuid, atendimento_id = atendimento_id, nota = tracing::field::Empty)
)]
async fn avaliar_sentimento_best_effort(
    state: &AppState,
    tenant_uuid: Uuid,
    tenant_str: &str,
    atendimento_id: i32,
    texto: &str,
    causation_id: &str,
    traceparent: &str,
) {
    // Sem round-trip de config: o ia_engine resolve o provedor pelo tenant_id,
    // lendo do Redis. Antes era preciso um RPC `ResolverConfigIa` aqui só para
    // montar o `LlmProviderConfigInput` que ia no request.

    let motores = motores_do_tenant(state, tenant_uuid).await;
    // Motor Jev: o tom sai da leitura única (o `Sentimento` dele é só da
    // pesquisa de satisfação). Motor atual: o `Sentimento` de sempre.
    let (nota, label) = if motores.decide_nome == "jev" {
        match motores
            .decide
            .analyse(
                ia_engine::client::AnalyseInput {
                    tenant_id: tenant_str.to_string(),
                    mensagem: texto.to_string(),
                    ..Default::default()
                },
                traceparent,
            )
            .await
        {
            Ok(a) if a.sentimento_nota > 0 => (a.sentimento_nota, a.sentimento_label),
            Ok(_) => return,
            Err(e) => {
                tracing::warn!(erro = %e, "leitura do tom falhou; sentimento não atualizado");
                return;
            }
        }
    } else {
        match motores
            .decide
            .sentimento(
                ia_engine::client::SentimentoInput {
                    tenant_id: tenant_str.to_string(),
                    historico: vec![ia_engine::ChatTurnInput {
                        role: "human".to_string(),
                        conteudo: texto.to_string(),
                    }],
                },
                traceparent,
            )
            .await
        {
            Ok(s) => (s.nota, s.sentimento),
            Err(e) => {
                tracing::warn!(erro = %e, "ia_engine.Sentimento falhou; sentimento não atualizado");
                return;
            }
        }
    };

    tracing::Span::current().record("nota", nota);

    if let Err(e) = chamar_rpc(
        &state.pg_client,
        tenant_str,
        "AtualizarSentimentoAtendimento",
        serde_json::json!({
            "atendimento_id": atendimento_id,
            "nota": nota,
            "label": label,
        }),
        causation_id,
        traceparent,
    )
    .await
    {
        tracing::warn!(erro = %e, "falha ao persistir sentimento do atendimento");
    }
}

/// B9 (N10 E1+E2) — análise prévia de uma mensagem do contato.
///
/// Best-effort em todas as pontas: kill-switch do tenant desligado, `ListIntents`
/// fora, `Analyse` fora ou gravação recusada — em qualquer caso a mensagem só
/// fica sem análise, e a conversa segue igual. `skip_all`: a mensagem e os
/// valores de entidade são PII; o span leva só contagens.
///
/// Sem o histórico da conversa, por ora: a análise é da mensagem que chegou, e o
/// assunto sai da primeira que casar uma intenção.
#[allow(clippy::too_many_arguments)]
#[tracing::instrument(
    skip_all,
    name = "ia.analise",
    fields(
        tenant_id = %tenant_uuid,
        atendimento_id = atendimento_id,
        intents_count = tracing::field::Empty,
        entidades_count = tracing::field::Empty,
        assunto_definido = tracing::field::Empty,
        duracao_ms = tracing::field::Empty,
        motor = tracing::field::Empty,
        modelo = tracing::field::Empty
    )
)]
async fn analisar_mensagem_best_effort(
    state: &AppState,
    tenant_uuid: Uuid,
    tenant_str: &str,
    atendimento_id: i32,
    mensagem_id: i32,
    texto: &str,
    causation_id: &str,
    traceparent: &str,
) {
    let inicio = std::time::Instant::now();
    let (habilitada, tipos_entidade) =
        config_tenant::analise_previa(state.redis_conn.as_ref(), tenant_uuid)
            .await
            .unwrap_or((true, Vec::new()));
    if !habilitada {
        tracing::debug!("análise prévia desligada para o tenant");
        return;
    }

    let intents = carregar_intents(state, tenant_uuid, causation_id, traceparent).await;
    let tipos_intencao = tipos_de_intencao(&intents);
    let motores = motores_do_tenant(state, tenant_uuid).await;

    // Motor Jev: as últimas falas dão contexto a respostas curtas ("sim",
    // "500"). O motor atual segue analisando só a mensagem, como antes.
    let historico = if motores.motor == config_tenant::Motor::Llm {
        Vec::new()
    } else {
        historico_recente(
            state,
            tenant_str,
            atendimento_id,
            texto,
            causation_id,
            traceparent,
        )
        .await
    };
    let entrada = ia_engine::client::AnalyseInput {
        tenant_id: tenant_str.to_string(),
        mensagem: texto.to_string(),
        historico,
        valid_intent_types: tipos_intencao,
        valid_entity_types: tipos_entidade,
        intents: intents.as_ref().clone(),
        // Os tipos de entidade com descrição e estratégia o ia_engine_jev lê
        // da config do tenant (Redis); não precisam viajar aqui.
        entidades: Vec::new(),
    };

    // Sem sombra aqui: na sombra, a decisão do Jev é registrada pela resposta
    // (`somente_decisao`), que já inclui a leitura desta mensagem.
    let saida = match motores.decide.analyse(entrada, traceparent).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(erro = %e, "ia_engine.Analyse falhou; mensagem fica sem análise");
            return;
        }
    };

    let span = tracing::Span::current();
    span.record("intents_count", saida.intents.len());
    span.record("entidades_count", saida.entidades.len());
    span.record(
        "motor",
        if saida.motor.is_empty() {
            motores.decide_nome
        } else {
            saida.motor.as_str()
        },
    );
    span.record("modelo", saida.modelo.as_str());
    let assunto = gravar_analise(
        state,
        tenant_uuid,
        tenant_str,
        atendimento_id,
        mensagem_id,
        &saida,
        motores.decide_nome,
        true,
        causation_id,
        traceparent,
    )
    .await;
    span.record("assunto_definido", assunto);
    span.record(
        "smartcore_worker_analyse_duration_ms",
        inicio.elapsed().as_millis() as u64,
    );
}

/// Grava a análise de uma mensagem: o registro da decisão (motores novos), as
/// intenções e entidades (`AnexarAnaliseMensagem`) e, quando a leitura mediu,
/// o tom do atendimento. Usada pelo `Analyse` e pela análise que o motor Jev
/// devolve junto com a resposta. Best-effort; devolve se o assunto foi
/// definido. Nada de texto em log: contagens.
#[allow(clippy::too_many_arguments)]
async fn gravar_analise(
    state: &AppState,
    tenant_uuid: Uuid,
    tenant_str: &str,
    atendimento_id: i32,
    mensagem_id: i32,
    saida: &ia_engine::client::AnalyseOutput,
    motor_padrao: &str,
    anexar: bool,
    causation_id: &str,
    traceparent: &str,
) -> bool {
    let mut assunto_definido = false;
    if anexar {
        assunto_definido = anexar_intencoes_e_entidades(
            state,
            tenant_uuid,
            tenant_str,
            atendimento_id,
            mensagem_id,
            saida,
            motor_padrao,
            causation_id,
            traceparent,
        )
        .await;
    }
    // Motor Jev: o tom veio na mesma leitura — é o sentimento do atendimento.
    if saida.sentimento_nota > 0 {
        if let Err(e) = chamar_rpc(
            &state.pg_client,
            tenant_str,
            "AtualizarSentimentoAtendimento",
            serde_json::json!({
                "atendimento_id": atendimento_id,
                "nota": saida.sentimento_nota,
                "label": saida.sentimento_label,
            }),
            causation_id,
            traceparent,
        )
        .await
        {
            tracing::warn!(erro = %e, "falha ao persistir o tom do atendimento");
        }
    }
    assunto_definido
}

/// O registro da decisão (motor Jev) e a gravação de intenções e entidades na
/// mensagem. Devolve se o assunto do atendimento foi definido.
#[allow(clippy::too_many_arguments)]
async fn anexar_intencoes_e_entidades(
    state: &AppState,
    tenant_uuid: Uuid,
    tenant_str: &str,
    atendimento_id: i32,
    mensagem_id: i32,
    saida: &ia_engine::client::AnalyseOutput,
    motor_padrao: &str,
    causation_id: &str,
    traceparent: &str,
) -> bool {
    if saida.motor == "jev" {
        let registro = registro_da_analise(atendimento_id, motor_padrao, true, saida);
        registrar_decisao_ia(state, tenant_str, registro, causation_id, traceparent).await;
    }
    // O motor Jev já aplicou os pisos dele, cada um na sua escala (confiança
    // de `Choice` para o assunto, probabilidade de `Noul` para as etiquetas):
    // reaplicar aqui o 0,8 do motor atual misturaria as escalas.
    let piso_do_motor = if saida.motor == "jev" {
        Some(0.0)
    } else {
        None
    };

    let intents: Vec<serde_json::Value> = saida
        .intents
        .iter()
        .map(|i| serde_json::json!({ "tipo": i.tipo, "confianca": i.confianca }))
        .collect();
    let entidades: Vec<serde_json::Value> = saida
        .entidades
        .iter()
        .map(|e| serde_json::json!({ "tipo": e.tipo, "valor": e.valor, "confianca": e.confianca }))
        .collect();

    let mut assunto_definido = false;
    match chamar_rpc(
        &state.pg_client,
        tenant_str,
        "AnexarAnaliseMensagem",
        serde_json::json!({
            "mensagem_id": mensagem_id,
            "atendimento_id": atendimento_id,
            "intents": intents,
            "entidades": entidades,
            // P14/P15 — o mesmo "quando confio na IA" do B4 decide se a
            // intenção vira etiqueta e se a entidade entra no cadastro.
            "piso_confianca": match piso_do_motor {
                Some(p) => p,
                None => config_tenant::numero(
                    state.redis_conn.as_ref(),
                    tenant_uuid,
                    "confianca_minima_automatica",
                )
                .await
                .unwrap_or(0.8),
            },
        }),
        causation_id,
        traceparent,
    )
    .await
    {
        Ok(resp) => {
            assunto_definido = resp
                .get("assunto_definido")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            // P14 — contagem, nunca nomes nem conteúdo.
            let etiquetas = resp
                .get("etiquetas_aplicadas")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let campos_contato = resp
                .get("campos_contato_preenchidos")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            tracing::info!(
                etiquetas_aplicadas = etiquetas,
                campos_contato_preenchidos = campos_contato,
                "análise gravada"
            );
            if etiquetas > 0 || campos_contato > 0 {
                publicar_realtime(
                    state,
                    tenant_uuid,
                    "atendimento.etiquetas_atualizadas",
                    serde_json::json!({ "atendimento_id": atendimento_id }),
                )
                .await;
            }
        }
        Err(e) => tracing::warn!(erro = %e, "falha ao gravar a análise da mensagem"),
    }
    assunto_definido
}

/// B9 — as tags das intenções cadastradas, no formato que o `Analyse` do motor
/// atual espera: separadas por vírgula. Vazio quando não há intenção nenhuma.
fn tipos_de_intencao(intents: &[ia_engine::client::IntentDefInput]) -> String {
    intents
        .iter()
        .map(|i| i.tag.as_str())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

/// As últimas falas do atendimento (sem a mensagem que está sendo analisada),
/// para o motor Jev entender respostas curtas. Best-effort: falha = sem
/// histórico.
async fn historico_recente(
    state: &AppState,
    tenant_str: &str,
    atendimento_id: i32,
    mensagem_atual: &str,
    causation_id: &str,
    traceparent: &str,
) -> Vec<ia_engine::ChatTurnInput> {
    let Ok(resp) = chamar_rpc(
        &state.pg_client,
        tenant_str,
        "GetThread",
        serde_json::json!({ "atendimento_id": atendimento_id, "limit": 6 }),
        causation_id,
        traceparent,
    )
    .await
    else {
        return Vec::new();
    };
    let mut turnos: Vec<ia_engine::ChatTurnInput> = resp
        .get("mensagens")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let conteudo = m.get("conteudo").and_then(|v| v.as_str())?;
                    if conteudo.is_empty() {
                        return None;
                    }
                    let remetente = m.get("remetente").and_then(|v| v.as_str()).unwrap_or("");
                    let role = if remetente == REMETENTE_ATENDENTE || remetente == REMETENTE_BOT {
                        "ai"
                    } else {
                        "human"
                    };
                    Some(ia_engine::ChatTurnInput {
                        role: role.to_string(),
                        conteudo: conteudo.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if turnos
        .last()
        .is_some_and(|t| t.conteudo.trim() == mensagem_atual.trim())
    {
        turnos.pop();
    }
    let excesso = turnos.len().saturating_sub(4);
    turnos.split_off(excesso)
}

/// Aplica a política de ticket/Kanban a um atendimento recém-aberto via RPC ao
/// `data_postgres` e, havendo movimento, audita `ticket.transicionado` + `kanban.movido`
/// e publica o evento de realtime para o tenant (WS-2.4).
async fn aplicar_politica_ticket_kanban(
    state: &AppState,
    tenant_uuid: Uuid,
    causation_id: &str,
    traceparent: &str,
    atendimento_id: i32,
    instance_id: i32,
) -> anyhow::Result<()> {
    // P7 — a conexão por onde a conversa entrou decide o departamento, e o
    // departamento decide o fluxo. Era o roteamento por número da v1: quem tem
    // um número de vendas e outro de suporte via os dois caírem na mesma fila.
    let payload = serde_json::json!({
        "atendimento_id": atendimento_id,
        "instance_id": instance_id,
    });

    let req_envelope = Envelope {
        tenant_id: tenant_uuid.to_string(),
        schema_version: 1,
        message_id: Uuid::now_v7().to_string(),
        causation_id: causation_id.to_string(),
        traceparent: traceparent.to_string(),
        occurred_at: chrono::Utc::now().timestamp_millis(),
        kind: MessageKind::Request as i32,
        method: "AplicarPoliticaTicketKanban".to_string(),
        payload: serde_json::to_vec(&payload).unwrap_or_default(),
        error: None,
        auth_user_id: 0,
        auth_scopes: escopos_sistema(),
        auth_is_superuser: false,
        flow_permissions: vec![],
        user_agent: String::new(),
    };

    let resp = state
        .pg_client
        .call(req_envelope, Duration::from_secs(5))
        .await?;
    if resp.kind == MessageKind::Error as i32 {
        let err_msg = resp
            .error
            .as_ref()
            .map(|e| e.message.as_str())
            .unwrap_or("Erro desconhecido");
        anyhow::bail!("Falha ao aplicar política de ticket/Kanban: {}", err_msg);
    }

    let body: serde_json::Value = serde_json::from_slice(&resp.payload)?;
    let moved = body.get("moved").and_then(|v| v.as_bool()).unwrap_or(false);
    if !moved {
        // Sem fluxo configurado / já posicionado: nada a auditar como transição.
        return Ok(());
    }

    let etapa_id = body.get("etapa_id").and_then(|v| v.as_i64());
    let etapa_nome = body
        .get("etapa_nome")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let ticket_status = body
        .get("ticket_status")
        .and_then(|v| v.as_str())
        .unwrap_or("fila")
        .to_string();

    let contexto = serde_json::json!({
        "atendimento_id": atendimento_id,
        "etapa_id": etapa_id,
        "etapa_nome": etapa_nome,
        "status": ticket_status,
    });

    state.audit_logger.info(
        tenant_uuid,
        "ticket.transicionado",
        "Ticket posicionado pela política automática de atendimento",
        contexto.clone(),
        None,
        None,
        Some(causation_id.to_string()),
    );
    state.audit_logger.info(
        tenant_uuid,
        "kanban.movido",
        "Atendimento movido para a etapa inicial do Kanban",
        contexto.clone(),
        None,
        None,
        Some(causation_id.to_string()),
    );

    // Realtime: notifica o tenant sobre a movimentação no Kanban.
    if let Some(ref bus_conn) = state.bus_conn {
        let channel = format!("tenant:{}:events", tenant_uuid);
        let event_payload = serde_json::json!({
            "event_type": "kanban.movido",
            "tenant_id": tenant_uuid.to_string(),
            "payload": contexto,
        });
        let mut conn = bus_conn.clone();
        let payload_str = event_payload.to_string();
        let publish_res: Result<u32, _> = redis::cmd("PUBLISH")
            .arg(&channel)
            .arg(&payload_str)
            .query_async(&mut conn)
            .await;
        if let Err(e) = publish_res {
            tracing::error!(
                "Erro ao publicar movimento de Kanban no Redis Pub/Sub: {:?}",
                e
            );
        }
    }

    Ok(())
}

async fn processar_status_mensagem(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let envelope = evt.desserializar::<serde_json::Value>()?;
    let raw_event = envelope
        .payload
        .get("raw_event")
        .ok_or_else(|| anyhow::anyhow!("raw_event ausente"))?;
    let data = raw_event
        .get("data")
        .ok_or_else(|| anyhow::anyhow!("data ausente no status"))?;
    let status_str = data
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("sent");
    let ids = ids_do_status(data);
    if ids.is_empty() {
        anyhow::bail!("id da mensagem ausente");
    }

    tracing::info!(
        event_id = %envelope.event_id,
        tenant_id = %envelope.tenant_id,
        mensagens = ids.len(),
        status = %status_str,
        "Worker processando evento whatsapp.message.status"
    );

    let tenant_uuid = envelope.tenant_id;
    let tenant = tenant_uuid.to_string();
    let causation = envelope.event_id.to_string();

    #[derive(serde::Deserialize)]
    struct StatusResp {
        mensagem_id: Option<i32>,
        atendimento_id: Option<i64>,
    }

    let mut eventos_realtime: Vec<(i32, i64)> = Vec::new();

    for msg_id in &ids {
        let resp = chamar_rpc(
            &state.pg_client,
            &tenant,
            "UpdateMessageStatus",
            serde_json::json!({ "message_id_whatsapp": msg_id, "status": status_str }),
            &causation,
            &envelope.traceparent,
        )
        .await
        .map_err(|e| {
            anyhow::anyhow!("Falha ao atualizar status da mensagem no data_postgres: {e}")
        })?;

        if let Ok(r) = serde_json::from_value::<StatusResp>(resp) {
            if let (Some(m_id), Some(a_id)) = (r.mensagem_id, r.atendimento_id) {
                eventos_realtime.push((m_id, a_id));
            }
        }
    }

    // Convenção do glossário (§8): confirmação de status outbound usa `mensagem.confirmada`.
    state.audit_logger.info(
        tenant_uuid,
        "mensagem.confirmada",
        "Status de mensagem do WhatsApp atualizado",
        serde_json::json!({
            "message_id_whatsapp": ids.first(),
            "mensagens": ids.len(),
            "status": status_str,
        }),
        None,
        None,
        Some(causation.clone()),
    );

    // P1.1-B — Publicar status com dedupe. Sem `atendimento_id` o cliente não sabe
    // que é da conversa aberta.
    for (mensagem_id, atendimento_id) in eventos_realtime {
        publicar_status_na_conversa(state, tenant_uuid, mensagem_id, atendimento_id, status_str)
            .await;
    }

    Ok(())
}

/// Os ids que um evento de status cobre: o recibo da evolution-go traz vários
/// (`ids`); o formato antigo, um só (`key.id`).
fn ids_do_status(data: &serde_json::Value) -> Vec<String> {
    let mut ids: Vec<String> = data
        .get("ids")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        if let Some(id) = data
            .get("key")
            .and_then(|k| k.get("id"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            ids.push(id.to_string());
        }
    }
    ids
}

/// P1.1-B — Avisa a conversa aberta que o ✓ de uma mensagem mudou, com dedupe.
/// Sem `atendimento_id` e `mensagem_id` o cliente não sabe que é da conversa aberta
/// e não aplica patch local — o status só aparecia ao fechar e abrir a janela.
async fn publicar_status_na_conversa(
    state: &AppState,
    tenant_id: Uuid,
    mensagem_id: i32,
    atendimento_id: i64,
    status: &str,
) {
    let payload = serde_json::json!({
        "atendimento_id": atendimento_id,
        "mensagem_id": mensagem_id,
        "status": status,
    });
    let discriminador = format!("{mensagem_id}:{status}");
    publicar_realtime_unico(
        state,
        tenant_id,
        "mensagem.status_atualizado",
        &discriminador,
        payload,
    )
    .await;
}

/// Consome "message.persisted" (drenado do outbox pelo `OutboxRelay` do data_postgres)
/// e fecha o elo outbox->outbound do atendente (WS-6.3 / N1.3): quando `sender_id`
/// é "atendente", resolve instância/telefone do contato e envia via
/// `data_whatsapp::SendWhatsappMessage`, com retry/backoff e atualização de
/// `status_envio`. Mensagens do contato/bot (`sender_id` != "atendente") também
/// passam pelo outbox mas já foram entregues antes de chegar aqui — no-op.
async fn processar_mensagem_persistida(
    state: &AppState,
    evt: transport::bus::EventoBruto,
) -> anyhow::Result<()> {
    let envelope = evt.desserializar::<serde_json::Value>()?;

    let sender_id = envelope
        .payload
        .get("sender_id")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    // N8.5/E3: mensagens do BOT criadas pelo servidor (hoje, o pedido de
    // avaliação) também precisam sair para o contato. A resposta que o próprio
    // worker já entregou nasce com `status_envio='sent'` e é descartada pelo
    // check de idempotência logo abaixo — a fonte de verdade é o status, não o
    // remetente. Sem este par de remetentes, a pesquisa ficava no thread e o
    // cliente nunca era perguntado.
    if sender_id != REMETENTE_ATENDENTE && sender_id != REMETENTE_BOT {
        return Ok(());
    }

    let mensagem_id: i32 = envelope
        .payload
        .get("message_id")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| {
            anyhow::anyhow!("message_id ausente/inválido no evento message.persisted")
        })?;

    let tenant_id = envelope.tenant_id.to_string();
    let causation_id = envelope.event_id.to_string();

    let destino = chamar_rpc(
        &state.pg_client,
        &tenant_id,
        "ResolverDestinoEnvioOutbound",
        serde_json::json!({ "mensagem_id": mensagem_id }),
        &causation_id,
        &envelope.traceparent,
    )
    .await?;

    let status_envio = destino
        .get("status_envio")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    if status_envio != "pending" {
        // Reentrega do consumer group (at-least-once) de um evento já processado
        // (sent/failed): no-op idempotente — status_envio é a fonte de verdade.
        tracing::debug!(
            mensagem_id = mensagem_id,
            status_envio = status_envio,
            "mensagem outbound já processada, ignorando reentrega"
        );
        return Ok(());
    }

    let atendimento_do_destino = destino.get("atendimento_id").and_then(|v| v.as_i64());
    let instance_id = destino
        .get("instance_id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| anyhow::anyhow!("instance_id ausente na resolução de destino"))?;
    let to_number = destino
        .get("to_number")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("to_number ausente na resolução de destino"))?
        .to_string();
    let conteudo = destino
        .get("conteudo")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    // P2b: anexo do atendente sai como MÍDIA (`SendWhatsappMedia`); só texto
    // puro vai por `SendWhatsappMessage`. Antes, o anexo saía como o texto do
    // `conteudo` — que, sem legenda, é o nome do arquivo ("audio.m4a").
    let midia = envelope
        .payload
        .get("midia")
        .filter(|m| m.is_object())
        .cloned();
    let EnvioOutbound {
        stanza_id,
        ultimo_erro,
        ..
    } = match midia {
        Some(midia) => {
            enviar_midia_outbound(
                state,
                &tenant_id,
                mensagem_id,
                instance_id,
                &to_number,
                &midia,
                &causation_id,
                &envelope.traceparent,
            )
            .await
        }
        None => {
            let send_payload = serde_json::json!({
                "id": instance_id,
                "to_number": to_number,
                "text": conteudo,
                "encaminhada": leva_selo_de_encaminhada(&envelope.payload),
            });
            enviar_com_retry(
                state,
                &tenant_id,
                "SendWhatsappMessage",
                send_payload,
                &causation_id,
                &envelope.traceparent,
            )
            .await
        }
    };

    if let Some(stanza_id) = stanza_id {
        chamar_rpc(
            &state.pg_client,
            &tenant_id,
            "MarcarMensagemEnviada",
            serde_json::json!({ "mensagem_id": mensagem_id, "message_id_whatsapp": stanza_id }),
            &causation_id,
            &envelope.traceparent,
        )
        .await?;
        // A conversa aberta troca o relógio pelo ✓ sem precisar reabrir.
        if let Some(atendimento_id) = atendimento_do_destino {
            publicar_status_na_conversa(
                state,
                envelope.tenant_id,
                mensagem_id,
                atendimento_id,
                "sent",
            )
            .await;
        }
        return Ok(());
    }

    // Falha definitiva após esgotar as tentativas.
    if let Err(e) = chamar_rpc(
        &state.pg_client,
        &tenant_id,
        "MarcarMensagemFalhaEnvio",
        serde_json::json!({ "mensagem_id": mensagem_id }),
        &causation_id,
        &envelope.traceparent,
    )
    .await
    {
        tracing::error!(
            mensagem_id = mensagem_id,
            "falha ao marcar status_envio='failed': {:?}",
            e
        );
    }

    state.audit_logger.warn(
        envelope.tenant_id,
        "mensagem.envio_falhou",
        "Falha definitiva ao enviar mensagem outbound do atendente ao WhatsApp",
        serde_json::json!({ "mensagem_id": mensagem_id }),
        None,
        None,
        Some(causation_id),
    );
    if let Some(atendimento_id) = atendimento_do_destino {
        publicar_status_na_conversa(
            state,
            envelope.tenant_id,
            mensagem_id,
            atendimento_id,
            "failed",
        )
        .await;
    }

    anyhow::bail!(
        "Falha definitiva ao enviar mensagem outbound (mensagem_id={}): {:?}",
        mensagem_id,
        ultimo_erro
    );
}

/// Resultado do envio outbound ao `data_whatsapp`: o stanzaId quando o provedor
/// aceitou, ou o último erro depois de esgotar as tentativas.
struct EnvioOutbound {
    stanza_id: Option<String>,
    ultimo_erro: Option<anyhow::Error>,
    /// Quantas chamadas ao `data_whatsapp` foram feitas (0 = nem chegou a tentar).
    tentativas: u32,
}

/// Chama `metodo` no `data_whatsapp` com retry/backoff (1s/2s/4s) para falhas
/// transitórias do provedor. Comum ao texto e à mídia.
async fn enviar_com_retry(
    state: &AppState,
    tenant_id: &str,
    metodo: &str,
    payload: serde_json::Value,
    causation_id: &str,
    traceparent: &str,
) -> EnvioOutbound {
    let backoffs_secs = [0u64, 1, 2, 4];
    let mut ultimo_erro: Option<anyhow::Error> = None;
    let mut stanza_id: Option<String> = None;
    let mut tentativas = 0u32;
    for espera_secs in backoffs_secs {
        if espera_secs > 0 {
            tokio::time::sleep(Duration::from_secs(espera_secs)).await;
        }
        tentativas += 1;
        match chamar_rpc(
            &state.whatsapp_client,
            tenant_id,
            metodo,
            payload.clone(),
            causation_id,
            traceparent,
        )
        .await
        {
            Ok(resp) => {
                stanza_id = resp
                    .get("message_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                ultimo_erro = None;
                break;
            }
            Err(e) => ultimo_erro = Some(e),
        }
    }
    EnvioOutbound {
        stanza_id,
        ultimo_erro,
        tentativas,
    }
}

/// P2b — categoria do anexo no vocabulário do `SendWhatsappMedia`. O
/// `data_postgres` grava `image|audio|video` e trata o resto como documento;
/// aqui vale a mesma regra, para o `data_whatsapp` nunca recusar o tipo.
fn categoria_de_envio(categoria: &str) -> &'static str {
    match categoria {
        "image" => "image",
        "audio" => "audio",
        "video" => "video",
        _ => "document",
    }
}

/// P2b — legenda real do anexo, se houver. Nunca cai para o nome do arquivo nem
/// para o `content` do evento (que, sem legenda, É o nome do arquivo).
fn legenda_do_anexo(midia: &serde_json::Value) -> Option<&str> {
    midia
        .get("legenda")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
}

/// P2b — corpo do `SendWhatsappMedia`. A URL assinada é credencial: vai só aqui,
/// no corpo do RPC, nunca em span ou log.
fn corpo_envio_midia(
    instance_id: i64,
    to_number: &str,
    midia: &serde_json::Value,
    media_url: &str,
) -> serde_json::Value {
    let categoria = midia
        .get("categoria")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let nome_arquivo = midia
        .get("nome_arquivo")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    serde_json::json!({
        "id": instance_id,
        "to_number": to_number,
        "media_type": categoria_de_envio(categoria),
        "media_url": media_url,
        "caption": legenda_do_anexo(midia),
        "file_name": nome_arquivo,
        "encaminhada": leva_selo_de_encaminhada(midia),
    })
}

/// A mensagem deve chegar ao contato com o selo "Encaminhada". O campo vem no
/// bloco `midia` do anexo e na raiz do evento no texto.
fn leva_selo_de_encaminhada(origem: &serde_json::Value) -> bool {
    origem
        .get("encaminhada")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Extrai o status HTTP do provedor da mensagem de erro do RPC
/// (`"HTTP status 500"` / `"erro HTTP (status 400)"`), para o span.
fn http_status_do_erro(mensagem: &str) -> Option<u16> {
    let resto = &mensagem[mensagem.find("status ")? + "status ".len()..];
    let digitos: String = resto.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digitos.len() == 3 {
        digitos.parse().ok()
    } else {
        None
    }
}

/// P2b — envia o anexo do atendente como mídia: assina uma URL de leitura curta
/// (a evolution-go baixa o arquivo por ela) e chama `SendWhatsappMedia` com o
/// mesmo retry do texto. `skip_all`: telefone, URL e legenda ficam fora do span.
#[allow(clippy::too_many_arguments)]
#[tracing::instrument(
    name = "outbound.midia",
    skip_all,
    fields(
        tenant_id = %tenant_id,
        mensagem_id = mensagem_id,
        categoria = tracing::field::Empty,
        encaminhada = leva_selo_de_encaminhada(midia),
        tentativas = tracing::field::Empty,
        http_status = tracing::field::Empty,
        error_code = tracing::field::Empty
    )
)]
async fn enviar_midia_outbound(
    state: &AppState,
    tenant_id: &str,
    mensagem_id: i32,
    instance_id: i64,
    to_number: &str,
    midia: &serde_json::Value,
    causation_id: &str,
    traceparent: &str,
) -> EnvioOutbound {
    let span = tracing::Span::current();
    let categoria = categoria_de_envio(
        midia
            .get("categoria")
            .and_then(|v| v.as_str())
            .unwrap_or_default(),
    );
    span.record("categoria", categoria);

    let chave = midia
        .get("chave")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let mimetype = midia
        .get("mimetype")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    // Validade curta, mas maior que o download da evolution-go (15 min).
    let presign = chamar_rpc(
        &state.storage_client,
        tenant_id,
        "PresignFile",
        serde_json::json!({
            "file_name": chave,
            "expires_in": 900,
            "content_type": mimetype,
        }),
        causation_id,
        traceparent,
    )
    .await;
    let media_url = match presign {
        Ok(resp) => resp
            .get("url")
            .and_then(|u| u.as_str())
            .filter(|u| !u.is_empty())
            .map(str::to_string),
        Err(e) => {
            tracing::warn!(erro = %e, "falha ao assinar a URL do anexo outbound");
            None
        }
    };
    let Some(media_url) = media_url else {
        span.record("error_code", "presign_falhou");
        span.record("tentativas", 0u32);
        return EnvioOutbound {
            stanza_id: None,
            ultimo_erro: Some(anyhow::anyhow!(
                "não foi possível assinar a URL do anexo (mensagem_id={mensagem_id})"
            )),
            tentativas: 0,
        };
    };

    let corpo = corpo_envio_midia(instance_id, to_number, midia, &media_url);
    let envio = enviar_com_retry(
        state,
        tenant_id,
        "SendWhatsappMedia",
        corpo,
        causation_id,
        traceparent,
    )
    .await;

    span.record("tentativas", envio.tentativas);
    if envio.stanza_id.is_none() {
        let mensagem_erro = envio
            .ultimo_erro
            .as_ref()
            .map(|e| e.to_string())
            .unwrap_or_default();
        let http_status = http_status_do_erro(&mensagem_erro);
        if let Some(status) = http_status {
            span.record("http_status", status);
        }
        // 4xx = o provedor recusou o envio (tentar de novo não resolve);
        // o resto é falha transitória que esgotou o retry.
        let error_code = match http_status {
            Some(s) if (400..500).contains(&s) && s != 429 => "provedor_recusou",
            _ => "esgotou_retries",
        };
        span.record("error_code", error_code);
        tracing::warn!("envio do anexo outbound falhou");
    }
    envio
}

#[cfg(test)]
mod tests_atribuicao {
    use super::payload_da_atribuicao;

    #[test]
    fn avisa_o_usuario_de_quem_recebeu() {
        let resp = serde_json::json!({
            "atendente_id": 4,
            "atendente_usuario_id": 17,
            "fluxo_nome": "Financeiro",
        });
        let payload = payload_da_atribuicao(99, &resp).unwrap();
        assert_eq!(payload["usuario_id"], 17);
        assert_eq!(payload["atendimento_id"], 99);
        assert_eq!(payload["fluxo_nome"], "Financeiro");
    }

    #[test]
    fn sem_atribuicao_ou_sem_login_nao_ha_quem_avisar() {
        assert!(payload_da_atribuicao(1, &serde_json::json!({})).is_none());
        let sem_login = serde_json::json!({ "atendente_id": 4, "atendente_usuario_id": null });
        assert!(payload_da_atribuicao(1, &sem_login).is_none());
    }
}

#[cfg(test)]
mod tests_decisao {
    use super::decisao_da_resposta;

    #[test]
    fn fallback_nao_se_passa_por_resposta_da_ia() {
        assert_eq!(decisao_da_resposta(None, false, 0.8), "degradada");
    }

    #[test]
    fn transferencia_vence_a_faixa_de_confianca() {
        assert_eq!(decisao_da_resposta(Some(0.95), true, 0.8), "transferida");
    }

    #[test]
    fn abaixo_da_automatica_e_revisao_e_acima_e_automatica() {
        assert_eq!(decisao_da_resposta(Some(0.6), false, 0.8), "revisao");
        assert_eq!(decisao_da_resposta(Some(0.8), false, 0.8), "automatica");
    }
}

#[cfg(test)]
mod testes_destino_do_bot {
    use super::destino_do_bot;

    #[test]
    fn responde_ao_destino_resolvido_e_nao_aos_digitos_do_lid() {
        let lid = "82506422431828";
        for destino in ["558899990000", "82506422431828@lid"] {
            let r = serde_json::json!({ "destino": destino });
            assert_eq!(destino_do_bot(&r, lid), destino);
        }
        assert_eq!(
            destino_do_bot(&serde_json::json!({}), "558899990000"),
            "558899990000"
        );
    }
}

#[cfg(test)]
mod tests_analise {
    use super::{
        etapas_json, intents_do_catalogo, registro_da_resposta, texto_para_busca, tipos_de_intencao,
    };

    #[test]
    fn mensagem_curta_e_buscada_com_a_ultima_fala_do_atendente() {
        let turno = |role: &str, c: &str| super::ia_engine::ChatTurnInput {
            role: role.to_string(),
            conteudo: c.to_string(),
        };
        let hist = vec![
            turno("human", "quero banner"),
            turno("ai", "Qual material: lona ou vinil?"),
            turno("human", "e em lona?"),
        ];
        assert_eq!(
            texto_para_busca("e em lona?", &hist),
            "Qual material: lona ou vinil?\ne em lona?"
        );
        let longa = "quero saber o prazo de entrega dos banners em lona";
        assert_eq!(texto_para_busca(longa, &hist), longa);
        assert_eq!(texto_para_busca("500", &[]), "500");
    }

    #[test]
    fn etapas_somam_por_nome() {
        let e = |etapa: &str, ms: i64| super::ia_engine::client::EtapaOutput {
            etapa: etapa.to_string(),
            ms,
        };
        let j = etapas_json(&[
            e("leitura", 120),
            e("conferencia", 90),
            e("conferencia", 80),
        ]);
        assert_eq!(j, serde_json::json!({ "leitura": 120, "conferencia": 170 }));
    }

    #[test]
    fn catalogo_traz_a_coleta() {
        let resp = serde_json::json!({ "intents": [{
            "tag": "panfletos", "campos_coleta": ["formato", 3],
            "max_perguntas": 2, "apos_coleta": "continuar"
        }]});
        let i = &intents_do_catalogo(&resp)[0];
        assert_eq!(i.campos_coleta, vec!["formato".to_string()]);
        assert_eq!((i.max_perguntas, i.apos_coleta.as_str()), (2, "continuar"));
    }

    #[test]
    fn junta_as_tags_das_intencoes_cadastradas() {
        let resp = serde_json::json!({
            "intents": [
                { "tag": "segunda_via_boleto", "grupo": "financeiro", "descricao": "boleto" },
                { "tag": " duvida_entrega " },
                { "tag": "" },
                { "grupo": "sem_tag" },
            ]
        });
        let intents = intents_do_catalogo(&resp);
        assert_eq!(intents.len(), 2);
        assert_eq!(intents[0].grupo, "financeiro");
        assert_eq!(intents[0].descricao, "boleto");
        assert_eq!(
            tipos_de_intencao(&intents),
            "segunda_via_boleto,duvida_entrega"
        );
        assert_eq!(
            tipos_de_intencao(&intents_do_catalogo(&serde_json::json!({}))),
            ""
        );
    }

    #[test]
    fn registro_da_resposta_sem_texto_e_com_motivo() {
        let r = super::ia_engine::client::ResponderOutput {
            resposta_texto: "texto que não pode ir para o registro".into(),
            transferir_atendimento: true,
            motivo_transferencia: "regra:Fechar pedido".into(),
            regra_id: 7,
            motor: "jev".into(),
            trechos: vec![
                super::ia_engine::client::TrechoAvaliadoOutput {
                    id: "3".into(),
                    aprovado: true,
                    conflito: false,
                },
                super::ia_engine::client::TrechoAvaliadoOutput {
                    id: "4".into(),
                    aprovado: false,
                    conflito: false,
                },
            ],
            ..Default::default()
        };
        let reg = registro_da_resposta(10, "llm", true, &r, Some(2));
        assert_eq!(reg["etapas"], serde_json::json!({}));
        assert_eq!(reg["escalada"], false);
        assert_eq!(reg["motor"], "jev");
        assert_eq!(reg["regra_id"], 7);
        assert_eq!(reg["fluxo_id"], 2);
        assert_eq!(reg["trechos_aprovados"], serde_json::json!(["3"]));
        assert_eq!(reg["trechos_descartados"], serde_json::json!(["4"]));
        assert!(!reg.to_string().contains("não pode ir"));
    }
}

#[cfg(test)]
mod tests {
    /// C4 (08/12): `fileLength` acima do teto recusa antes do RPC; número,
    /// string, ausente e limite exato.
    #[test]
    fn midia_acima_do_limite_declarado_e_recusada_antes_do_download() {
        const MAX: u64 = 20 * 1024 * 1024;
        fn recusa(v: &serde_json::Value) -> Option<u64> {
            super::excede_limite_declarado(domain_whatsapp::file_length_declarado(v), MAX)
        }
        let numero = serde_json::json!({ "fileLength": MAX + 1 });
        let string = serde_json::json!({ "fileLength": (MAX + 1).to_string() });
        let ausente = serde_json::json!({ "mimetype": "video/mp4" });
        let exato = serde_json::json!({ "fileLength": MAX.to_string() });
        assert_eq!(recusa(&numero), Some(MAX + 1));
        assert_eq!(recusa(&string), Some(MAX + 1));
        assert_eq!(recusa(&ausente), None);
        assert_eq!(recusa(&exato), None);
    }

    #[test]
    fn status_do_recibo_cobre_todos_os_ids() {
        let data = serde_json::json!({ "status": "read", "key": { "id": "A" }, "ids": ["A", "B"] });
        assert_eq!(super::ids_do_status(&data), vec!["A", "B"]);
    }

    #[test]
    fn status_no_formato_antigo_usa_a_chave() {
        let data = serde_json::json!({ "status": "read", "key": { "id": "A" } });
        assert_eq!(super::ids_do_status(&data), vec!["A"]);
        assert!(super::ids_do_status(&serde_json::json!({})).is_empty());
    }

    use super::*;
    use contracts::{Envelope, MessageKind};
    use std::time::Duration;
    use transport::bus::EventoBruto;
    use transport::runtime::{Endpoint, Server};
    use uuid::Uuid;

    pub(crate) static WORKER_TEST_MUTEX: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn evento_message_received(tenant_id: &str) -> EventoBruto {
        let raw_event = serde_json::json!({
            "data": {
                "key": {
                    "remoteJid": "5511999998888@s.whatsapp.net",
                    "fromMe": false,
                    "id": "MSG1234"
                },
                "pushName": "João Silva",
                "messageTimestamp": chrono::Utc::now().timestamp(),
                "message": {
                    "conversation": "Preciso de ajuda"
                }
            }
        });

        let payload = serde_json::json!({
            "instance_id": 42,
            "provider": "evolution",
            "raw_event": raw_event
        });

        EventoBruto {
            stream_id: "1234567890-0".to_string(),
            tenant_id: tenant_id.to_string(),
            event_id: Uuid::now_v7().to_string(),
            event_type: "whatsapp.message.received".to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            traceparent: "00-trace-worker-01-01".to_string(),
            payload: serde_json::to_string(&payload).unwrap(),
        }
    }

    #[tokio::test]
    async fn test_processar_mensagem_recebida_sucesso() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29220";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let pg_endpoint = Endpoint::parse(pg_addr).unwrap();
        let pg_server = Server::new(pg_endpoint, "flatbuffers")
            .route("ResolveAtendimentoParaContato", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "status": "success",
                        "contato_id": 10,
                        "atendimento_id": 42,
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "ResolveAtendimentoParaContatoReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("PersistMessage", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "status": "success", "message_id": 100 });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "PersistMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move {
            pg_server.run().await.unwrap();
        });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            whatsapp_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_received(&Uuid::new_v4().to_string());
        let resultado = processar_mensagem_recebida(&state, evt).await;
        assert!(
            resultado.is_ok(),
            "Esperava sucesso, obteve: {:?}",
            resultado
        );

        pg_handle.abort();
    }

    /// N6.2: a resposta do bot precisa ir para o thread, não só para o WhatsApp —
    /// senão o atendente não vê o que o bot respondeu e o próprio bot perde a
    /// memória das suas falas (o `historico` do Responder vem do `GetThread`).
    /// Aqui a IA é deixada falhar de propósito (sem rota `ResolverConfigIa`): o
    /// fallback textual é enviado e DEVE ser persistido com `sender_id = "bot"`.
    /// D3 — a barreira da instância cala o bot mesmo com a conversa liberada.
    ///
    /// É o `AppInstance.resposta_bot` da v1, que a v2 tinha perdido: sem ele não
    /// havia como silenciar um número inteiro para atender no plantão ou durante
    /// uma campanha manual.
    #[tokio::test]
    async fn instancia_com_bot_desligado_nao_aciona_a_ia() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29244";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let persistidas: Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let persistidas_rota = persistidas.clone();

        let pg_endpoint = Endpoint::parse(pg_addr).unwrap();
        let pg_server = Server::new(pg_endpoint, "flatbuffers")
            .route("ResolveAtendimentoParaContato", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "status": "success",
                        "contato_id": 10,
                        "atendimento_id": 42,
                        // Conversa liberada, humano ausente — só a INSTÂNCIA está
                        // desligada. É exatamente a barreira sob teste.
                        "bot_pode_atender": true,
                        "instancia_responde_bot": false,
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "ResolveAtendimentoParaContatoReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("PersistMessage", move |env| {
                let coletor = persistidas_rota.clone();
                Box::pin(async move {
                    if let Ok(p) = serde_json::from_slice::<serde_json::Value>(&env.payload) {
                        coletor.lock().unwrap().push(p);
                    }
                    let reply = serde_json::json!({ "status": "success", "message_id": 100 });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "PersistMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("SendWhatsappMessage", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "status": "success" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "SendWhatsappMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move {
            pg_server.run().await.unwrap();
        });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            whatsapp_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_received(&Uuid::new_v4().to_string());
        let resultado = processar_mensagem_recebida(&state, evt).await;
        assert!(resultado.is_ok(), "obteve: {:?}", resultado);

        let vistas = persistidas.lock().unwrap().clone();
        let do_bot: Vec<_> = vistas
            .iter()
            .filter(|p| p.get("sender_id").and_then(|v| v.as_str()) == Some(REMETENTE_BOT))
            .collect();
        assert!(
            do_bot.is_empty(),
            "instância com bot desligado não pode responder; persistidas: {vistas:?}"
        );
        // A mensagem do contato continua sendo registrada: desligar o bot cala a
        // resposta automática, não a conversa.
        assert_eq!(vistas.len(), 1, "a mensagem do contato deve ser persistida");

        pg_handle.abort();
    }

    /// F2 — a barreira do contato cala o bot com a instância e a conversa
    /// liberadas: o contato com a IA desligada não recebe resposta automática.
    #[tokio::test]
    async fn contato_com_ia_desligada_nao_aciona_a_ia() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29451";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let persistidas: Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let persistidas_rota = persistidas.clone();

        let pg_endpoint = Endpoint::parse(pg_addr).unwrap();
        let pg_server = Server::new(pg_endpoint, "flatbuffers")
            .route("ResolveAtendimentoParaContato", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "status": "success",
                        "contato_id": 10,
                        "atendimento_id": 42,
                        // Instância e conversa liberadas, humano ausente — só o
                        // CONTATO está com a IA desligada (F2).
                        "bot_pode_atender": true,
                        "instancia_responde_bot": true,
                        "contato_ia_ativa": false,
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "ResolveAtendimentoParaContatoReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("PersistMessage", move |env| {
                let coletor = persistidas_rota.clone();
                Box::pin(async move {
                    if let Ok(p) = serde_json::from_slice::<serde_json::Value>(&env.payload) {
                        coletor.lock().unwrap().push(p);
                    }
                    let reply = serde_json::json!({ "status": "success", "message_id": 100 });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "PersistMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("SendWhatsappMessage", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "status": "success" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "SendWhatsappMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move {
            pg_server.run().await.unwrap();
        });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            whatsapp_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_received(&Uuid::new_v4().to_string());
        let resultado = processar_mensagem_recebida(&state, evt).await;
        assert!(resultado.is_ok(), "obteve: {:?}", resultado);

        let vistas = persistidas.lock().unwrap().clone();
        let do_bot: Vec<_> = vistas
            .iter()
            .filter(|p| p.get("sender_id").and_then(|v| v.as_str()) == Some(REMETENTE_BOT))
            .collect();
        assert!(
            do_bot.is_empty(),
            "contato com a IA desligada não pode receber resposta; persistidas: {vistas:?}"
        );
        // A mensagem do contato continua sendo registrada: desligar a IA do
        // contato cala a resposta automática, não a conversa.
        assert_eq!(vistas.len(), 1, "a mensagem do contato deve ser persistida");

        pg_handle.abort();
    }

    /// F2 — a ordem das barreiras e o motivo do `bot.silenciado`.
    fn contexto_de_teste() -> ContextoBot {
        ContextoBot {
            tenant_uuid: Uuid::nil(),
            mensagem_id: None,
            mensagens_origem_ids: vec![],
            tenant_str: String::new(),
            atendimento_id: 1,
            instance_id: 1,
            sender: String::new(),
            event_id: String::new(),
            traceparent: String::new(),
            bot_pode_atender: true,
            instancia_responde_bot: true,
            contato_ia_ativa: true,
            atendente_humano_id: None,
        }
    }

    #[test]
    fn barreira_do_contato_fica_entre_instancia_e_conversa() {
        let liberado = contexto_de_teste();
        assert_eq!(motivo_do_silencio(&liberado, false), None);
        assert_eq!(motivo_do_silencio(&liberado, true), Some("sem_texto"));

        let contato = ContextoBot {
            contato_ia_ativa: false,
            ..contexto_de_teste()
        };
        assert_eq!(motivo_do_silencio(&contato, false), Some("contato"));

        // A instância desligada vem antes do contato.
        let instancia_e_contato = ContextoBot {
            instancia_responde_bot: false,
            contato_ia_ativa: false,
            ..contexto_de_teste()
        };
        assert_eq!(
            motivo_do_silencio(&instancia_e_contato, false),
            Some("instancia_desligada")
        );

        // O contato vem antes da conversa e do humano.
        let contato_conversa_humano = ContextoBot {
            contato_ia_ativa: false,
            bot_pode_atender: false,
            atendente_humano_id: Some(7),
            ..contexto_de_teste()
        };
        assert_eq!(
            motivo_do_silencio(&contato_conversa_humano, false),
            Some("contato")
        );

        // Ligar a IA do contato não religa a conversa assumida por humano.
        let conversa = ContextoBot {
            bot_pode_atender: false,
            ..contexto_de_teste()
        };
        assert_eq!(
            motivo_do_silencio(&conversa, false),
            Some("conversa_desligada")
        );
        let humano = ContextoBot {
            atendente_humano_id: Some(7),
            ..contexto_de_teste()
        };
        assert_eq!(motivo_do_silencio(&humano, false), Some("humano_ativo"));
    }

    #[tokio::test]
    async fn test_resposta_do_bot_e_persistida_no_thread() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29228";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        // Coleta os payloads de PersistMessage vistos pelo data_postgres falso.
        let persistidas: Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let persistidas_rota = persistidas.clone();

        let pg_endpoint = Endpoint::parse(pg_addr).unwrap();
        let pg_server = Server::new(pg_endpoint, "flatbuffers")
            .route("ResolveAtendimentoParaContato", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "status": "success",
                        "contato_id": 10,
                        "atendimento_id": 42,
                        // Barreira de bot liberada e nenhum humano no atendimento.
                        "bot_pode_atender": true,
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "ResolveAtendimentoParaContatoReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("PersistMessage", move |env| {
                let coletor = persistidas_rota.clone();
                Box::pin(async move {
                    if let Ok(p) = serde_json::from_slice::<serde_json::Value>(&env.payload) {
                        coletor.lock().unwrap().push(p);
                    }
                    let reply = serde_json::json!({ "status": "success", "message_id": 100 });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "PersistMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            // O mesmo endpoint faz o papel do data_whatsapp neste teste (o state
            // aponta os dois clientes para ele): envio outbound bem-sucedido.
            .route("SendWhatsappMessage", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "status": "success" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "SendWhatsappMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move {
            pg_server.run().await.unwrap();
        });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            whatsapp_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_received(&Uuid::new_v4().to_string());
        let resultado = processar_mensagem_recebida(&state, evt).await;
        assert!(resultado.is_ok(), "obteve: {:?}", resultado);

        let vistas = persistidas.lock().unwrap().clone();
        let do_bot: Vec<_> = vistas
            .iter()
            .filter(|p| p.get("sender_id").and_then(|v| v.as_str()) == Some(REMETENTE_BOT))
            .collect();
        assert_eq!(
            do_bot.len(),
            1,
            "esperava exatamente 1 PersistMessage do bot; vistas: {vistas:?}"
        );
        assert!(
            !do_bot[0]
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .is_empty(),
            "a resposta persistida do bot não pode ser vazia"
        );
        // Resposta do bot já saiu pelo WhatsApp: não pode nascer pendente de envio,
        // senão o elo outbox->outbound a enviaria de novo.
        assert_eq!(
            do_bot[0].get("ja_entregue").and_then(|v| v.as_bool()),
            Some(true)
        );
        // D1: neste teste a IA não responde (mock sem expectativa), então o texto
        // vem do fallback — e fallback NÃO tem confiança. Gravar 0.0 aqui seria
        // mentir na medição que vai calibrar os limiares.
        assert!(
            do_bot[0]
                .get("confianca")
                .is_none_or(serde_json::Value::is_null),
            "resposta de fallback não pode carregar confiança: {:?}",
            do_bot[0]
        );
        // A mensagem inbound do contato segue persistida (não foi substituída) e
        // carrega o stanzaId, que é a chave de idempotência da reentrega.
        let do_contato: Vec<_> = vistas
            .iter()
            .filter(|p| p.get("sender_id").and_then(|v| v.as_str()) != Some(REMETENTE_BOT))
            .collect();
        assert_eq!(do_contato.len(), 1);
        assert_eq!(
            do_contato[0]
                .get("message_id_whatsapp")
                .and_then(|v| v.as_str()),
            Some("MSG1234")
        );

        pg_handle.abort();
    }

    /// Evento `messages.upsert` com `fromMe: true` — o que a Evolution devolve
    /// quando o atendente escreve pelo celular/WhatsApp Web e, principalmente,
    /// quando ela ecoa a mensagem que o próprio bot acabou de enviar.
    fn evento_message_received_from_me(tenant_id: &str) -> EventoBruto {
        let raw_event = serde_json::json!({
            "data": {
                "key": {
                    "remoteJid": "5511999998888@s.whatsapp.net",
                    "fromMe": true,
                    "id": "MSGFROMME"
                },
                "pushName": "Atendimento",
                "messageTimestamp": chrono::Utc::now().timestamp(),
                "message": { "conversation": "Bom dia, em que posso ajudar?" }
            }
        });
        let payload = serde_json::json!({
            "instance_id": 42,
            "provider": "evolution",
            "raw_event": raw_event
        });
        EventoBruto {
            stream_id: "1234567890-1".to_string(),
            tenant_id: tenant_id.to_string(),
            event_id: Uuid::now_v7().to_string(),
            event_type: "whatsapp.message.received".to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            traceparent: "00-trace-worker-02-01".to_string(),
            payload: serde_json::to_string(&payload).unwrap(),
        }
    }

    /// Mensagem do próprio número: grava como ATENDENTE, já entregue, e NÃO aciona
    /// o bot (regra da v1, `protocolo_comunicacao.md` §4.2). Sem isso, o eco da
    /// resposta do bot voltava como se fosse fala do cliente e o bot respondia a si
    /// mesmo — laço que se realimenta a cada volta do webhook.
    #[tokio::test]
    async fn test_mensagem_from_me_vira_atendente_e_nao_aciona_o_bot() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29229";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let persistidas: Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let persistidas_rota = persistidas.clone();
        let envios = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let envios_rota = envios.clone();

        let pg_endpoint = Endpoint::parse(pg_addr).unwrap();
        let pg_server = Server::new(pg_endpoint, "flatbuffers")
            .route("ResolveAtendimentoParaContato", |env| {
                Box::pin(async move {
                    // Barreira de bot LIBERADA de propósito: o que impede a resposta
                    // aqui tem de ser o `fromMe`, não a configuração do tenant.
                    let reply = serde_json::json!({
                        "status": "success",
                        "contato_id": 10,
                        "atendimento_id": 42,
                        "bot_pode_atender": true,
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "ResolveAtendimentoParaContatoReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("PersistMessage", move |env| {
                let coletor = persistidas_rota.clone();
                Box::pin(async move {
                    if let Ok(p) = serde_json::from_slice::<serde_json::Value>(&env.payload) {
                        coletor.lock().unwrap().push(p);
                    }
                    let reply = serde_json::json!({ "status": "success", "message_id": 101 });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "PersistMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("SendWhatsappMessage", move |env| {
                let contador = envios_rota.clone();
                Box::pin(async move {
                    contador.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let reply = serde_json::json!({ "status": "success" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "SendWhatsappMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move {
            pg_server.run().await.unwrap();
        });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            whatsapp_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_received_from_me(&Uuid::new_v4().to_string());
        let resultado = processar_mensagem_recebida(&state, evt).await;
        assert!(resultado.is_ok(), "obteve: {:?}", resultado);

        let vistas = persistidas.lock().unwrap().clone();
        assert_eq!(
            vistas.len(),
            1,
            "fromMe deve gerar só a própria persistência; vistas: {vistas:?}"
        );
        assert_eq!(
            vistas[0].get("sender_id").and_then(|v| v.as_str()),
            Some(REMETENTE_ATENDENTE)
        );
        assert_eq!(
            vistas[0].get("ja_entregue").and_then(|v| v.as_bool()),
            Some(true),
            "mensagem já entregue pelo celular do atendente não pode entrar na fila de envio"
        );
        assert_eq!(
            vistas[0]
                .get("message_id_whatsapp")
                .and_then(|v| v.as_str()),
            Some("MSGFROMME")
        );
        assert_eq!(
            envios.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "o bot não pode responder ao eco da própria mensagem"
        );

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_processar_mensagem_recebida_erro_rpc() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29221";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let pg_endpoint = Endpoint::parse(pg_addr).unwrap();
        let pg_server =
            Server::new(pg_endpoint, "flatbuffers").route("ResolveAtendimentoParaContato", |env| {
                Box::pin(async move {
                    let error_env = contracts::ErrorEnvelope {
                        code: "DB_ERROR".to_string(),
                        message: "Falha ao resolver".to_string(),
                        ..Default::default()
                    };
                    Envelope {
                        kind: MessageKind::Error as i32,
                        method: "ResolveAtendimentoParaContatoReply".to_string(),
                        error: Some(error_env),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move {
            pg_server.run().await.unwrap();
        });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            whatsapp_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_received(&Uuid::new_v4().to_string());
        let resultado = processar_mensagem_recebida(&state, evt).await;
        assert!(resultado.is_err(), "Esperava erro na persistência RPC");

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_processar_mensagem_recebida_sem_data_postgres() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", "tcp://127.0.0.1:29229");

        let pg_client_res = transport::conectar_cliente("data_postgres").await;
        if pg_client_res.is_err() {
            return;
        }

        let pg_client = Arc::new(pg_client_res.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            whatsapp_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_received(&Uuid::new_v4().to_string());
        let resultado = processar_mensagem_recebida(&state, evt).await;
        assert!(resultado.is_err(), "Esperava erro de conexão recusada");
    }

    #[tokio::test]
    async fn test_processar_mensagem_tenant_uuid_invalido_falha_desserializacao() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29223";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let pg_endpoint = Endpoint::parse(pg_addr).unwrap();
        let pg_server = Server::new(pg_endpoint, "flatbuffers")
            .route("ResolveAtendimentoParaContato", |env| {
                Box::pin(async move { env })
            });
        let pg_handle = tokio::spawn(async move {
            pg_server.run().await.unwrap();
        });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            whatsapp_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = EventoBruto {
            stream_id: "1234-0".to_string(),
            tenant_id: "nao-e-um-uuid".to_string(),
            event_id: Uuid::now_v7().to_string(),
            event_type: "message.received".to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            traceparent: "".to_string(),
            payload: r#"{"content":"ok","sender_id":"s"}"#.to_string(),
        };
        let resultado = processar_mensagem_recebida(&state, evt).await;
        assert!(resultado.is_err(), "Esperava erro de UUID inválido");

        pg_handle.abort();
    }

    fn evento_message_persistida(sender_id: &str, mensagem_id: i64) -> EventoBruto {
        let payload = serde_json::json!({
            "message_id": mensagem_id.to_string(),
            "sender_id": sender_id,
            "content": "mensagem de teste do atendente",
            "timestamp": chrono::Utc::now().timestamp_millis(),
        });

        EventoBruto {
            stream_id: "9999-0".to_string(),
            tenant_id: Uuid::new_v4().to_string(),
            event_id: Uuid::now_v7().to_string(),
            event_type: "message.persisted".to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            traceparent: "00-trace-worker-n13-01".to_string(),
            payload: serde_json::to_string(&payload).unwrap(),
        }
    }

    #[tokio::test]
    async fn test_processar_mensagem_persistida_sender_contato_noop() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        // Servidor sem nenhuma rota registrada: se o código tentasse qualquer RPC
        // aqui, receberia um erro do servidor (método desconhecido) e o teste falharia.
        let pg_addr = "tcp://127.0.0.1:29390";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", pg_addr);

        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers");
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let whatsapp_client = Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            pg_client,
            whatsapp_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_persistida("contato", 1);
        let resultado = processar_mensagem_persistida(&state, evt).await;
        assert!(
            resultado.is_ok(),
            "mensagem de contato/bot deve ser no-op: {:?}",
            resultado
        );

        pg_handle.abort();
    }

    #[tokio::test]
    async fn test_processar_mensagem_persistida_sucesso_envia() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29392";
        let wa_addr = "tcp://127.0.0.1:29393";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", wa_addr);

        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers")
            .route("ResolverDestinoEnvioOutbound", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "atendimento_id": 42,
                        "instance_id": 7,
                        "to_number": "5511999998888",
                        "status_envio": "pending",
                        "conteudo": "mensagem de teste do atendente",
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "ResolverDestinoEnvioOutboundReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("MarcarMensagemEnviada", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "status": "ok" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "MarcarMensagemEnviadaReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });
        let selos = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let selos_c = selos.clone();
        let wa_server = Server::new(Endpoint::parse(wa_addr).unwrap(), "flatbuffers").route(
            "SendWhatsappMessage",
            move |env| {
                let selos = selos_c.clone();
                Box::pin(async move {
                    let pedido: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    selos.lock().unwrap().push(pedido["encaminhada"].clone());
                    let reply =
                        serde_json::json!({ "status": "success", "message_id": "WA-STANZA-1" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "SendWhatsappMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            },
        );
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        let wa_handle = tokio::spawn(async move { wa_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let whatsapp_client = Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            pg_client,
            whatsapp_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_persistida("atendente", 100);
        let resultado = processar_mensagem_persistida(&state, evt).await;
        assert!(
            resultado.is_ok(),
            "Esperava sucesso, obteve: {:?}",
            resultado
        );

        // Texto encaminhado leva o selo; o comum, não.
        let mut evt = evento_message_persistida("atendente", 101);
        let mut payload: serde_json::Value = serde_json::from_str(&evt.payload).unwrap();
        payload["encaminhada"] = true.into();
        evt.payload = payload.to_string();
        processar_mensagem_persistida(&state, evt)
            .await
            .expect("texto encaminhado");
        assert_eq!(*selos.lock().unwrap(), vec![false, true]);

        pg_handle.abort();
        wa_handle.abort();
    }

    #[tokio::test]
    async fn test_processar_mensagem_persistida_idempotente_ja_enviada() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29394";
        // whatsapp aponta para o mesmo servidor mock (sem rota SendWhatsappMessage):
        // se o código tentasse enviar de novo, receberia erro de método desconhecido —
        // confirma que o caminho idempotente não chama SendWhatsappMessage.
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", pg_addr);

        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers").route(
            "ResolverDestinoEnvioOutbound",
            |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "atendimento_id": 42,
                        "instance_id": 7,
                        "to_number": "5511999998888",
                        "status_envio": "sent",
                        "conteudo": "já enviada antes",
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "ResolverDestinoEnvioOutboundReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            },
        );
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let whatsapp_client = Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client: pg_client.clone(),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            pg_client,
            whatsapp_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_persistida("atendente", 101);
        let resultado = processar_mensagem_persistida(&state, evt).await;
        assert!(
            resultado.is_ok(),
            "reentrega de mensagem já enviada deve ser idempotente (no-op): {:?}",
            resultado
        );

        pg_handle.abort();
    }

    /// `message.persisted` de um anexo do atendente, como o `data_postgres`
    /// publica em `enviar_midia` (P2b: com `legenda`).
    fn evento_message_persistida_com_midia(mensagem_id: i64, legenda: &str) -> EventoBruto {
        let payload = serde_json::json!({
            "message_id": mensagem_id.to_string(),
            "sender_id": "atendente",
            // Sem legenda, o `content` é o nome do arquivo.
            "content": "audio.m4a",
            "timestamp": chrono::Utc::now().timestamp_millis(),
            "midia": {
                "chave": "outbound/42/0190-abc",
                "mimetype": "audio/mp4",
                "categoria": "audio",
                "nome_arquivo": "audio.m4a",
                "legenda": legenda,
                "is_ptt": false,
            },
        });
        EventoBruto {
            stream_id: "9999-1".to_string(),
            tenant_id: Uuid::new_v4().to_string(),
            event_id: Uuid::now_v7().to_string(),
            event_type: "message.persisted".to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            traceparent: "00-trace-worker-p2b-01".to_string(),
            payload: serde_json::to_string(&payload).unwrap(),
        }
    }

    /// P2b — anexo do atendente sai por `SendWhatsappMedia` (nunca por
    /// `SendWhatsappMessage`), com URL assinada de 900 s e `content_type` do
    /// anexo; legenda vazia NÃO vira o nome do arquivo.
    #[tokio::test]
    async fn test_processar_mensagem_persistida_midia_envia_como_midia() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29440";
        let wa_addr = "tcp://127.0.0.1:29441";
        let st_addr = "tcp://127.0.0.1:29442";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", wa_addr);
        std::env::set_var("SMARTCORE_DATA_STORAGE_ENDPOINT", st_addr);

        let marcou = Arc::new(AtomicUsize::new(0));
        let marcou_c = marcou.clone();
        let envios_texto = Arc::new(AtomicUsize::new(0));
        let envios_texto_c = envios_texto.clone();
        let corpo_midia: Arc<std::sync::Mutex<Option<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(None));
        let corpo_midia_c = corpo_midia.clone();
        let corpo_presign: Arc<std::sync::Mutex<Option<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(None));
        let corpo_presign_c = corpo_presign.clone();

        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers")
            .route("ResolverDestinoEnvioOutbound", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "atendimento_id": 42,
                        "instance_id": 7,
                        "to_number": "5511999998888",
                        "status_envio": "pending",
                        "conteudo": "audio.m4a",
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "ResolverDestinoEnvioOutboundReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("MarcarMensagemEnviada", move |env| {
                let marcou = marcou_c.clone();
                Box::pin(async move {
                    marcou.fetch_add(1, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "MarcarMensagemEnviadaReply".to_string(),
                        payload: serde_json::to_vec(&serde_json::json!({ "status": "ok" }))
                            .unwrap(),
                        ..env
                    }
                })
            });
        let wa_server = Server::new(Endpoint::parse(wa_addr).unwrap(), "flatbuffers")
            .route("SendWhatsappMedia", move |env| {
                let corpo = corpo_midia_c.clone();
                Box::pin(async move {
                    *corpo.lock().unwrap() = serde_json::from_slice(&env.payload).ok();
                    let reply =
                        serde_json::json!({ "status": "success", "message_id": "WA-MIDIA-1" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "SendWhatsappMediaReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("SendWhatsappMessage", move |env| {
                let contador = envios_texto_c.clone();
                Box::pin(async move {
                    contador.fetch_add(1, Ordering::SeqCst);
                    let reply = serde_json::json!({ "status": "success", "message_id": "X" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        method: "SendWhatsappMessageReply".to_string(),
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            });
        let st_server = Server::new(Endpoint::parse(st_addr).unwrap(), "flatbuffers").route(
            "PresignFile",
            move |env| {
                let corpo = corpo_presign_c.clone();
                Box::pin(async move {
                    *corpo.lock().unwrap() = serde_json::from_slice(&env.payload).ok();
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(
                            &serde_json::json!({ "url": "https://r2/assinada" }),
                        )
                        .unwrap(),
                        ..env
                    }
                })
            },
        );
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        let wa_handle = tokio::spawn(async move { wa_server.run().await.unwrap() });
        let st_handle = tokio::spawn(async move { st_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let whatsapp_client = Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap());
        let storage_client = Arc::new(transport::conectar_cliente("data_storage").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            storage_client,
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
            pg_client,
            whatsapp_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
        };

        let evt = evento_message_persistida_com_midia(200, "");
        let resultado = processar_mensagem_persistida(&state, evt).await;
        assert!(resultado.is_ok(), "obteve: {:?}", resultado);

        assert_eq!(
            envios_texto.load(Ordering::SeqCst),
            0,
            "anexo não pode sair como texto"
        );
        assert_eq!(marcou.load(Ordering::SeqCst), 1, "marca como enviada");

        let presign = corpo_presign.lock().unwrap().clone().expect("PresignFile");
        assert_eq!(presign["file_name"].as_str(), Some("outbound/42/0190-abc"));
        assert_eq!(presign["expires_in"].as_u64(), Some(900));
        assert_eq!(presign["content_type"].as_str(), Some("audio/mp4"));

        let corpo = corpo_midia
            .lock()
            .unwrap()
            .clone()
            .expect("SendWhatsappMedia");
        assert_eq!(corpo["id"].as_i64(), Some(7));
        assert_eq!(corpo["media_type"].as_str(), Some("audio"));
        assert_eq!(corpo["media_url"].as_str(), Some("https://r2/assinada"));
        assert_eq!(corpo["file_name"].as_str(), Some("audio.m4a"));
        assert!(
            corpo["caption"].is_null(),
            "legenda vazia não pode virar o nome do arquivo: {corpo:?}"
        );

        pg_handle.abort();
        wa_handle.abort();
        st_handle.abort();
    }

    /// P2b — a legenda real vai como `caption`; vazia ou só espaços, nenhuma.
    /// Categoria fora do vocabulário vira documento.
    #[test]
    fn corpo_envio_midia_usa_so_a_legenda_real() {
        let com_legenda = serde_json::json!({
            "categoria": "image",
            "nome_arquivo": "foto.jpg",
            "legenda": "Veja o orçamento",
        });
        let corpo = corpo_envio_midia(7, "5511", &com_legenda, "https://r2/x");
        assert_eq!(corpo["caption"].as_str(), Some("Veja o orçamento"));
        assert_eq!(corpo["encaminhada"], false, "envio comum sai sem selo");
        let mut encaminhada = com_legenda.clone();
        encaminhada["encaminhada"] = true.into();
        let corpo = corpo_envio_midia(7, "5511", &encaminhada, "https://r2/x");
        assert_eq!(corpo["encaminhada"], true);
        assert_eq!(corpo["media_type"].as_str(), Some("image"));

        let sem_legenda = serde_json::json!({
            "categoria": "document",
            "nome_arquivo": "contrato.pdf",
            "legenda": "   ",
        });
        let corpo = corpo_envio_midia(7, "5511", &sem_legenda, "https://r2/x");
        assert!(corpo["caption"].is_null());
        assert_eq!(corpo["file_name"].as_str(), Some("contrato.pdf"));

        // Evento antigo, sem o campo `legenda`: também sem caption.
        let antigo = serde_json::json!({ "categoria": "outra", "nome_arquivo": "x.bin" });
        let corpo = corpo_envio_midia(7, "5511", &antigo, "https://r2/x");
        assert!(corpo["caption"].is_null());
        assert_eq!(corpo["media_type"].as_str(), Some("document"));
    }

    #[test]
    fn http_status_do_erro_le_os_dois_formatos_do_provedor() {
        assert_eq!(
            http_status_do_erro("Erro de conexão/rede no provedor: HTTP status 503 Service"),
            Some(503)
        );
        assert_eq!(
            http_status_do_erro("O provedor retornou erro HTTP (status 400): corpo"),
            Some(400)
        );
        assert_eq!(http_status_do_erro("timeout"), None);
    }

    #[test]
    fn rotulo_media_type_mapeia_variantes() {
        assert_eq!(
            rotulo_media_type(&domain_whatsapp::MediaType::Image),
            "image"
        );
        assert_eq!(
            rotulo_media_type(&domain_whatsapp::MediaType::Audio),
            "audio"
        );
        assert_eq!(
            rotulo_media_type(&domain_whatsapp::MediaType::Video),
            "video"
        );
        assert_eq!(
            rotulo_media_type(&domain_whatsapp::MediaType::Document),
            "document"
        );
        assert_eq!(
            rotulo_media_type(&domain_whatsapp::MediaType::Text),
            "other"
        );
    }

    #[test]
    fn bytes_do_base64_conta_com_e_sem_preenchimento() {
        assert_eq!(bytes_do_base64("QUJD"), 3);
        assert_eq!(bytes_do_base64("QQ=="), 1);
        assert_eq!(bytes_do_base64("QQ"), 1);
        assert_eq!(bytes_do_base64("QUI="), 2);
        assert_eq!(bytes_do_base64("QU\nJD"), 3);
        assert_eq!(bytes_do_base64(""), 0);
    }

    #[test]
    fn ponteiro_da_midia_leva_nome_so_de_documento_e_ptt_so_de_audio() {
        let doc = ponteiro_da_midia(
            "media/t/1/document/h",
            "application/pdf",
            10,
            &domain_whatsapp::MediaType::Document,
            &serde_json::json!({ "fileName": "contrato.pdf", "ptt": true }),
        );
        assert_eq!(doc["nome_arquivo"], "contrato.pdf");
        assert!(doc["is_ptt"].is_null());

        let audio = ponteiro_da_midia(
            "media/t/1/audio/h",
            "",
            0,
            &domain_whatsapp::MediaType::Audio,
            &serde_json::json!({ "fileName": "x", "ptt": true }),
        );
        assert!(audio["nome_arquivo"].is_null());
        assert_eq!(audio["is_ptt"], true);
        assert!(audio["mimetype"].is_null());
        assert!(audio["tamanho"].is_null());
    }

    #[test]
    fn trace_id_de_extrai_o_segundo_campo_do_traceparent() {
        assert_eq!(
            trace_id_de("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"),
            "4bf92f3577b34da6a3ce929d0e0e4736"
        );
        // Formato fora do padrão: devolve o próprio valor.
        assert_eq!(trace_id_de("semtracos"), "semtracos");
    }

    /// N8.5/E3 — a extração de nota roda antes da IA e decide se a mensagem do
    /// contato vira avaliação. Errar aqui contamina a média de satisfação com
    /// número que o cliente nunca deu, então o teste fixa os dois lados: o que
    /// TEM de casar e, principalmente, o que NÃO pode casar.
    #[test]
    fn extrai_nota_das_respostas_tipicas_da_pesquisa() {
        assert_eq!(extrair_nota_da_resposta("5"), Some(5));
        assert_eq!(extrair_nota_da_resposta(" 4 "), Some(4));
        assert_eq!(extrair_nota_da_resposta("3."), Some(3));
        assert_eq!(extrair_nota_da_resposta("1!"), Some(1));
        assert_eq!(extrair_nota_da_resposta("nota 4"), Some(4));
        assert_eq!(extrair_nota_da_resposta("dou 5, obrigado"), Some(5));
        assert_eq!(extrair_nota_da_resposta("⭐⭐⭐⭐"), Some(4));
        assert_eq!(extrair_nota_da_resposta("★★★"), Some(3));
    }

    #[test]
    fn nao_inventa_nota_onde_nao_ha() {
        // Fora da escala 1..5.
        assert_eq!(extrair_nota_da_resposta("0"), None);
        assert_eq!(extrair_nota_da_resposta("10"), None);
        assert_eq!(extrair_nota_da_resposta("7"), None);
        // Texto sem número: é o `Sentimento` da IA que decide, não o regex.
        assert_eq!(extrair_nota_da_resposta("foi ótimo, obrigado!"), None);
        // O "5" aqui é parte de um número de pedido — não é avaliação. Este é o
        // caso que justifica o limite de tamanho na heurística.
        assert_eq!(
            extrair_nota_da_resposta(
                "meu pedido 512 ainda não chegou e eu preciso muito dele para amanhã"
            ),
            None
        );
        // Dois dígitos soltos: ambíguo demais para chutar.
        assert_eq!(extrair_nota_da_resposta("entre 3 e 4"), None);
        assert_eq!(extrair_nota_da_resposta(""), None);
        // Estrelas demais não viram nota 5 por arredondamento.
        assert_eq!(extrair_nota_da_resposta("⭐⭐⭐⭐⭐⭐⭐"), None);
    }

    /// E2 (02/12) — prazo do PutFile de mídia: base para arquivo pequeno, cresce
    /// com o base64 e não passa do teto.
    #[test]
    fn prazo_put_file_midia_cresce_com_o_tamanho_e_tem_teto() {
        assert_eq!(prazo_put_file_midia(0), Duration::from_secs(15));
        assert_eq!(prazo_put_file_midia(4), Duration::from_secs(15));
        // Vídeo de ~35 MB vira ~47 MB de base64.
        assert_eq!(
            prazo_put_file_midia(47 * 1024 * 1024),
            Duration::from_secs(62)
        );
        assert_eq!(
            prazo_put_file_midia(500 * 1024 * 1024),
            Duration::from_secs(120)
        );
    }

    /// Só repete o que pode dar certo na segunda vez: prazo, conexão e erro que
    /// o serviço marcou como `retryable`.
    #[test]
    fn erro_transitorio_separa_prazo_e_retryable_do_resto() {
        use transport::error::TransportError;
        assert!(erro_transitorio(&anyhow::Error::from(
            TransportError::Timeout
        )));
        // Conexão caída o MuxClient já reconecta e reenvia: não repetir por cima.
        assert!(!erro_transitorio(&anyhow::Error::from(
            TransportError::Closed
        )));
        assert!(!erro_transitorio(&anyhow::Error::from(
            TransportError::Codec("x".into())
        )));
        let rpc = |retryable| {
            anyhow::Error::from(ErroRpc {
                metodo: "PutFile".into(),
                mensagem: "falha".into(),
                retryable,
            })
        };
        assert!(erro_transitorio(&rpc(true)));
        assert!(!erro_transitorio(&rpc(false)));
        assert!(!erro_transitorio(&anyhow::anyhow!("outro")));
        // Depois de prazo expirado a repetição ganha o dobro, até 240 s.
        let s = Duration::from_secs;
        let timeout = anyhow::Error::from(TransportError::Timeout);
        assert_eq!(prazo_da_repeticao(s(40), &timeout), s(80));
        assert_eq!(prazo_da_repeticao(s(200), &timeout), s(240));
        assert_eq!(prazo_da_repeticao(s(40), &rpc(true)), s(40));
        // O texto do erro continua o mesmo de antes do tipo.
        assert_eq!(rpc(false).to_string(), "RPC PutFile falhou: falha");
    }

    /// E2 (02/12, message_id 13152) — o PutFile de mídia expirou uma vez e a
    /// mensagem ficou sem arquivo. Agora a primeira tentativa expira, a segunda
    /// grava; e um erro que não é transitório não é repetido.
    #[tokio::test]
    async fn put_file_de_midia_repete_apos_timeout_e_nao_repete_erro_definitivo() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let st_addr = "tcp://127.0.0.1:29450";
        std::env::set_var("SMARTCORE_DATA_STORAGE_ENDPOINT", st_addr);

        let chamadas_put = Arc::new(AtomicUsize::new(0));
        let chamadas_put_c = chamadas_put.clone();
        let chamadas_invalido = Arc::new(AtomicUsize::new(0));
        let chamadas_invalido_c = chamadas_invalido.clone();
        let st_server = Server::new(Endpoint::parse(st_addr).unwrap(), "flatbuffers")
            .route("PutFile", move |env| {
                let chamadas = chamadas_put_c.clone();
                Box::pin(async move {
                    // A primeira chamada demora mais que o prazo do teste.
                    if chamadas.fetch_add(1, Ordering::SeqCst) == 0 {
                        tokio::time::sleep(Duration::from_millis(600)).await;
                    }
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "uri": "r2://k" }))
                            .unwrap(),
                        ..env
                    }
                })
            })
            .route("PutFileInvalido", move |env| {
                let chamadas = chamadas_invalido_c.clone();
                Box::pin(async move {
                    chamadas.fetch_add(1, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Error as i32,
                        method: "PutFileInvalidoReply".to_string(),
                        error: Some(contracts::ErrorEnvelope {
                            code: "VALIDATION".to_string(),
                            message: "content_base64 inválido".to_string(),
                            retryable: false,
                            ..Default::default()
                        }),
                        ..env
                    }
                })
            });
        let st_handle = tokio::spawn(async move { st_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let storage_client = transport::conectar_cliente("data_storage").await.unwrap();
        let backoffs = [Duration::from_millis(10), Duration::from_millis(10)];

        let resp = chamar_rpc_com_retentativa(
            &storage_client,
            &Uuid::new_v4().to_string(),
            "PutFile",
            serde_json::json!({ "file_name": "media/t/1/video/abc", "content_base64": "QUJD" }),
            "causation-e2",
            "00-trace-e2-01-01",
            Duration::from_millis(200),
            &backoffs,
        )
        .await
        .expect("a repetição deveria gravar a mídia");
        assert_eq!(resp["uri"].as_str(), Some("r2://k"));
        assert_eq!(
            chamadas_put.load(Ordering::SeqCst),
            2,
            "uma tentativa que expira e uma repetição que grava"
        );

        let erro = chamar_rpc_com_retentativa(
            &storage_client,
            &Uuid::new_v4().to_string(),
            "PutFileInvalido",
            serde_json::json!({ "file_name": "media/t/1/video/abc" }),
            "causation-e2",
            "00-trace-e2-01-01",
            Duration::from_millis(200),
            &backoffs,
        )
        .await
        .expect_err("erro de validação não pode virar sucesso");
        assert!(erro.to_string().contains("content_base64 inválido"));
        assert_eq!(
            chamadas_invalido.load(Ordering::SeqCst),
            1,
            "erro definitivo não é repetido"
        );

        st_handle.abort();
    }

    /// B15 — provedor de embeddings fora do ar: a resposta sai sem a base, em
    /// vez de o cliente ficar sem nenhuma.
    #[tokio::test]
    async fn test_responde_sem_a_base_quando_o_embedding_falha() {
        use ia_engine::client::{IaEngineError, ResponderOutput};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29480";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_STORAGE_ENDPOINT", pg_addr);
        // As demais consultas são opcionais e recebem "método não existe".
        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers").route(
            "ResolverConfigIa",
            |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: b"{}".to_vec(),
                        ..env
                    }
                })
            },
        );
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let mut mock_ia = ia_engine::MockIaEngineClient::new();
        mock_ia
            .expect_embed()
            .times(1)
            .returning(|_, _| Err(IaEngineError::Unavailable("fora".into())));
        mock_ia
            .expect_responder()
            .times(1)
            .withf(|p, _| p.dados_treinamento.is_empty() && p.trechos.is_empty())
            .returning(|_, _| {
                Ok(ResponderOutput {
                    resposta_texto: "olá".into(),
                    ..Default::default()
                })
            });
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            pg_client: Arc::new(transport::conectar_cliente("data_postgres").await.unwrap()),
            whatsapp_client: Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap()),
            storage_client: Arc::new(transport::conectar_cliente("data_storage").await.unwrap()),
            ia_client: Arc::new(mock_ia),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };

        let tenant = Uuid::new_v4();
        let resposta = responder_via_ia(&state, tenant, 1, None, &[], "oi", "c", "00-t-1-01")
            .await
            .expect("a falha do embedding não derruba a resposta");
        assert_eq!(resposta.texto, "olá");
        pg_handle.abort();
    }

    /// HAPPY PATH do pipeline de mídia (áudio): download -> storage -> ponteiro
    /// -> transcrição -> anexa análise. Cobre a orquestração ponta-a-ponta com
    /// servidores mock dos três serviços de dados + `MockIaEngineClient`.
    ///
    /// P2a: o ponteiro (com mimetype e tamanho) é gravado ANTES da IA, o `PutFile`
    /// leva `content_type`, e a segunda chamada leva só a análise.
    #[tokio::test]
    async fn test_pipeline_midia_audio_transcreve_e_anexa() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29420";
        let wa_addr = "tcp://127.0.0.1:29421";
        let st_addr = "tcp://127.0.0.1:29422";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", wa_addr);
        std::env::set_var("SMARTCORE_DATA_STORAGE_ENDPOINT", st_addr);

        let anexou = Arc::new(AtomicBool::new(false));
        let anexou_c = anexou.clone();
        // Payloads de `AnexarAnaliseMidia`, na ordem em que chegaram.
        let anexos: Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let anexos_pg = anexos.clone();
        let anexos_ia = anexos.clone();
        let content_type_put: Arc<std::sync::Mutex<Option<String>>> =
            Arc::new(std::sync::Mutex::new(None));
        let content_type_put_c = content_type_put.clone();

        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers")
            .route("ResolverConfigIa", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "llm_provider": "openai",
                        "llm_model": "gpt-4o-mini",
                        "api_key": "chave-teste",
                        // Kill-switch de transcrição LIGADO para este tenant (N6.4).
                        "transcription_enabled": true,
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("AnexarAnaliseMidia", move |env| {
                let anexou = anexou_c.clone();
                let anexos = anexos_pg.clone();
                Box::pin(async move {
                    let payload: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    anexos.lock().unwrap().push(payload);
                    anexou.store(true, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "status": "ok" }))
                            .unwrap(),
                        ..env
                    }
                })
            });
        let wa_server = Server::new(Endpoint::parse(wa_addr).unwrap(), "flatbuffers").route(
            "DownloadWhatsappMedia",
            |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "base64": "QUJD",
                        "mime_type": "audio/ogg",
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            },
        );
        let st_server = Server::new(Endpoint::parse(st_addr).unwrap(), "flatbuffers")
            .route("PutFile", move |env| {
                let content_type_put = content_type_put_c.clone();
                Box::pin(async move {
                    let payload: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    *content_type_put.lock().unwrap() =
                        payload["content_type"].as_str().map(String::from);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "uri": "r2://k" }))
                            .unwrap(),
                        ..env
                    }
                })
            })
            .route("PresignFile", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(
                            &serde_json::json!({ "url": "https://r2/presigned" }),
                        )
                        .unwrap(),
                        ..env
                    }
                })
            });

        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        let wa_handle = tokio::spawn(async move { wa_server.run().await.unwrap() });
        let st_handle = tokio::spawn(async move { st_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let mut mock_ia = ia_engine::MockIaEngineClient::new();
        mock_ia.expect_transcribe().times(1).returning(move |_, _| {
            // P2a: quando a IA é chamada, o ponteiro já tem de estar gravado.
            let gravados = anexos_ia.lock().unwrap();
            assert_eq!(gravados.len(), 1, "o ponteiro deve ser gravado antes da IA");
            assert_eq!(
                gravados[0]["arquivo_midia"]
                    .as_str()
                    .map(|s| s.starts_with("media/")),
                Some(true)
            );
            assert_eq!(gravados[0]["mimetype"].as_str(), Some("audio/ogg"));
            // "QUJD" decodifica em 3 bytes ("ABC").
            assert_eq!(gravados[0]["tamanho"].as_i64(), Some(3));
            Ok(ia_engine::client::TranscribeOutput {
                transcricao: "olá mundo".to_string(),
                resumo: "saudação".to_string(),
            })
        });

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let whatsapp_client = Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap());
        let storage_client = Arc::new(transport::conectar_cliente("data_storage").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            pg_client,
            whatsapp_client,
            storage_client,
            ia_client: Arc::new(mock_ia),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };

        let tenant = Uuid::new_v4();
        let raw_event = serde_json::json!({
            "data": {
                "key": { "remoteJid": "5511999998888@s.whatsapp.net", "id": "MSGA" },
                "message": { "audioMessage": { "url": "http://x/a.ogg", "mimetype": "audio/ogg" } }
            }
        });

        processar_pipeline_midia(
            &state,
            tenant,
            &tenant.to_string(),
            42,
            99,
            7,
            domain_whatsapp::MediaType::Audio,
            Some("audio/ogg".to_string()),
            serde_json::json!({ "url": "http://x/a.ogg" }),
            &raw_event,
            "causation-1",
            "00-trace-pipe-01-01",
            true,
        )
        .await;

        assert!(
            anexou.load(Ordering::SeqCst),
            "AnexarAnaliseMidia deveria ter sido chamado ao fim do pipeline"
        );
        assert_eq!(
            content_type_put.lock().unwrap().as_deref(),
            Some("audio/ogg"),
            "PutFile deve levar o content_type da mídia"
        );
        let gravados = anexos.lock().unwrap().clone();
        assert_eq!(gravados.len(), 2, "ponteiro e análise em duas chamadas");
        // A segunda chamada grava só análise/resumo.
        assert!(gravados[1].get("arquivo_midia").is_none());
        assert_eq!(gravados[1]["analise"].as_str(), Some("olá mundo"));
        assert_eq!(gravados[1]["resumo"].as_str(), Some("saudação"));

        pg_handle.abort();
        wa_handle.abort();
        st_handle.abort();
    }

    /// B5 — falha da IA nunca sai como `midia.analisada`, e o motivo é o do erro.
    #[tokio::test]
    async fn desfecho_da_analise_separa_falha_de_sucesso() {
        use ia_engine::client::{IaEngineError, InterpretMediaOutput, MediaRefInput};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        // O cliente só conecta com alguém ouvindo; nenhuma rota é chamada aqui.
        let endereco = "tcp://127.0.0.1:29459";
        let servidor = Server::new(Endpoint::parse(endereco).unwrap(), "flatbuffers");
        let ouvindo = tokio::spawn(async move { servidor.run().await.unwrap() });
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", endereco);
        let cliente = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());

        for (resposta, esperado) in [
            (Err(IaEngineError::SemCredito("x".into())), "sem_credito"),
            (Err(IaEngineError::Unavailable("x".into())), "indisponivel"),
            (Err(IaEngineError::Invalid("x".into())), "invalido"),
            (Ok(InterpretMediaOutput::default()), "dispensada"),
            (
                Ok(InterpretMediaOutput {
                    analise: "uma nota fiscal".into(),
                    resumo: "nota".into(),
                }),
                "analisada",
            ),
        ] {
            let mut mock_ia = ia_engine::MockIaEngineClient::new();
            mock_ia
                .expect_interpret_media()
                .times(1)
                .return_once(move |_, _| resposta);
            let state = AppState {
                redis_conn: None,
                bus_conn: None,
                audit_logger: observability::AuditLogger::new_dummy("worker"),
                pg_client: cliente.clone(),
                whatsapp_client: cliente.clone(),
                storage_client: cliente.clone(),
                ia_client: Arc::new(mock_ia),
                fluxos_cache: FluxosCache::novo(),
                ia_client_jev: None,
                intents_cache: IntentsCache::novo(),
            };
            let desfecho =
                analisar_midia_na_ia(&state, "t", "image", MediaRefInput::default(), "").await;
            let visto = match &desfecho {
                DesfechoAnalise::Analisada { .. } => "analisada",
                DesfechoAnalise::Falhou(motivo) => *motivo,
                DesfechoAnalise::Dispensada => "dispensada",
            };
            assert_eq!(visto, esperado);
            let evento = desfecho.evento_de_auditoria();
            assert_eq!(
                evento == Some("midia.analisada"),
                esperado == "analisada",
                "falha não pode sair como analisada: {evento:?}"
            );
        }
        ouvindo.abort();
        assert_eq!(DesfechoAnalise::Dispensada.evento_de_auditoria(), None);
    }

    /// F5 — imagem com `JPEGThumbnail`: a miniatura sobe ao storage ao lado da
    /// mídia (mesma chave com sufixo, `image/jpeg`) e entra no ponteiro.
    #[tokio::test]
    async fn pipeline_de_imagem_grava_a_miniatura_e_a_poe_no_ponteiro() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29452";
        let wa_addr = "tcp://127.0.0.1:29453";
        let st_addr = "tcp://127.0.0.1:29454";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", wa_addr);
        std::env::set_var("SMARTCORE_DATA_STORAGE_ENDPOINT", st_addr);

        let anexos: Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let anexos_c = anexos.clone();
        let puts: Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let puts_c = puts.clone();

        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers")
            .route("ResolverConfigIa", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "transcription_enabled": false });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("AnexarAnaliseMidia", move |env| {
                let anexos = anexos_c.clone();
                Box::pin(async move {
                    let payload: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    anexos.lock().unwrap().push(payload);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "status": "ok" }))
                            .unwrap(),
                        ..env
                    }
                })
            });
        let wa_server = Server::new(Endpoint::parse(wa_addr).unwrap(), "flatbuffers").route(
            "DownloadWhatsappMedia",
            |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "base64": "QUJD", "mime_type": "image/jpeg" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            },
        );
        let st_server = Server::new(Endpoint::parse(st_addr).unwrap(), "flatbuffers").route(
            "PutFile",
            move |env| {
                let puts = puts_c.clone();
                Box::pin(async move {
                    let mut payload: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    // O conteúdo não interessa ao teste; só a chave e o tipo.
                    payload["content_base64"] = serde_json::Value::Null;
                    puts.lock().unwrap().push(payload);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "uri": "r2://k" }))
                            .unwrap(),
                        ..env
                    }
                })
            },
        );

        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        let wa_handle = tokio::spawn(async move { wa_server.run().await.unwrap() });
        let st_handle = tokio::spawn(async move { st_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let whatsapp_client = Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap());
        let storage_client = Arc::new(transport::conectar_cliente("data_storage").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            pg_client,
            whatsapp_client,
            storage_client,
            ia_client: Arc::new(ia_engine::MockIaEngineClient::new()),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };

        // JPEG mínimo (FF D8 FF E0 …) em base64, como a evolution-go manda.
        let miniatura = "/9j/4AAQSkZJRgABAQAAAQABAAD/2w==";
        let sub = serde_json::json!({
            "url": "http://x/i.jpg",
            "mimetype": "image/jpeg",
            "JPEGThumbnail": miniatura,
        });
        let tenant = Uuid::new_v4();
        let raw_event = serde_json::json!({
            "data": {
                "key": { "remoteJid": "5511999998888@s.whatsapp.net", "id": "MSGI" },
                "message": { "imageMessage": sub.clone() }
            }
        });

        processar_pipeline_midia(
            &state,
            tenant,
            &tenant.to_string(),
            42,
            99,
            9,
            domain_whatsapp::MediaType::Image,
            Some("image/jpeg".to_string()),
            sub,
            &raw_event,
            "causation-3",
            "00-trace-pipe-03-01",
            false,
        )
        .await;

        let puts = puts.lock().unwrap().clone();
        assert_eq!(puts.len(), 2, "mídia e miniatura: {puts:?}");
        let chave_midia = puts[0]["file_name"].as_str().unwrap().to_string();
        let chave_mini = puts[1]["file_name"].as_str().unwrap().to_string();
        assert_eq!(chave_mini, format!("{chave_midia}-miniatura"));
        assert_eq!(puts[1]["content_type"].as_str(), Some("image/jpeg"));
        let anexos = anexos.lock().unwrap().clone();
        assert!(!anexos.is_empty());
        assert_eq!(
            anexos[0]["arquivo_midia"].as_str(),
            Some(chave_midia.as_str())
        );
        assert_eq!(
            anexos[0]["arquivo_miniatura"].as_str(),
            Some(chave_mini.as_str())
        );

        pg_handle.abort();
        wa_handle.abort();
        st_handle.abort();
    }

    #[test]
    fn imagem_sem_miniatura_nao_gera_chave_e_a_chave_tem_sufixo_fixo() {
        assert_eq!(
            chave_da_miniatura("media/t/1/image/h"),
            "media/t/1/image/h-miniatura"
        );
    }

    /// N6.4 (passo 4) — kill-switch de transcrição POR TENANT: com a flag desligada,
    /// o áudio ainda vai para o R2 e o ponteiro é persistido (o atendente continua
    /// podendo ouvir), mas nem a IA nem o presign que a alimenta são acionados —
    /// nada de custo por minuto transcrito num tenant que não pediu a feature.
    #[tokio::test]
    async fn test_pipeline_midia_audio_sem_transcricao_persiste_so_o_ponteiro() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29430";
        let wa_addr = "tcp://127.0.0.1:29431";
        let st_addr = "tcp://127.0.0.1:29432";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", wa_addr);
        std::env::set_var("SMARTCORE_DATA_STORAGE_ENDPOINT", st_addr);

        let anexou = Arc::new(AtomicBool::new(false));
        let anexou_c = anexou.clone();
        let presignou = Arc::new(AtomicBool::new(false));
        let presignou_c = presignou.clone();

        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers")
            .route("ResolverConfigIa", |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({
                        "llm_provider": "openai",
                        "llm_model": "gpt-4o-mini",
                        "api_key": "chave-teste",
                        // Kill-switch DESLIGADO para este tenant.
                        "transcription_enabled": false,
                    });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            })
            .route("AnexarAnaliseMidia", move |env| {
                let anexou = anexou_c.clone();
                Box::pin(async move {
                    let payload: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    // O ponteiro do arquivo é o que não pode faltar, já com os
                    // metadados do anexo (P2a); sem análise.
                    assert!(!payload["arquivo_midia"].as_str().unwrap_or("").is_empty());
                    assert_eq!(payload["mimetype"].as_str(), Some("audio/ogg"));
                    assert!(payload.get("analise").is_none());
                    anexou.store(true, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "status": "ok" }))
                            .unwrap(),
                        ..env
                    }
                })
            });
        let wa_server = Server::new(Endpoint::parse(wa_addr).unwrap(), "flatbuffers").route(
            "DownloadWhatsappMedia",
            |env| {
                Box::pin(async move {
                    let reply = serde_json::json!({ "base64": "QUJD", "mime_type": "audio/ogg" });
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&reply).unwrap(),
                        ..env
                    }
                })
            },
        );
        let st_server = Server::new(Endpoint::parse(st_addr).unwrap(), "flatbuffers")
            .route("PutFile", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "uri": "r2://k" }))
                            .unwrap(),
                        ..env
                    }
                })
            })
            .route("PresignFile", move |env| {
                let presignou = presignou_c.clone();
                Box::pin(async move {
                    presignou.store(true, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(
                            &serde_json::json!({ "url": "https://r2/presigned" }),
                        )
                        .unwrap(),
                        ..env
                    }
                })
            });

        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        let wa_handle = tokio::spawn(async move { wa_server.run().await.unwrap() });
        let st_handle = tokio::spawn(async move { st_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        // A IA NÃO pode ser chamada: `never()` falha o teste se o kill-switch vazar.
        let mut mock_ia = ia_engine::MockIaEngineClient::new();
        mock_ia.expect_transcribe().never();

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let whatsapp_client = Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap());
        let storage_client = Arc::new(transport::conectar_cliente("data_storage").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            pg_client,
            whatsapp_client,
            storage_client,
            ia_client: Arc::new(mock_ia),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };

        let tenant = Uuid::new_v4();
        let raw_event = serde_json::json!({
            "data": {
                "key": { "remoteJid": "5511999998888@s.whatsapp.net", "id": "MSGB" },
                "message": { "audioMessage": { "url": "http://x/b.ogg", "mimetype": "audio/ogg" } }
            }
        });

        processar_pipeline_midia(
            &state,
            tenant,
            &tenant.to_string(),
            42,
            99,
            8,
            domain_whatsapp::MediaType::Audio,
            Some("audio/ogg".to_string()),
            serde_json::json!({ "url": "http://x/b.ogg" }),
            &raw_event,
            "causation-2",
            "00-trace-pipe-02-01",
            true,
        )
        .await;

        assert!(
            anexou.load(Ordering::SeqCst),
            "o ponteiro do áudio deve ser persistido mesmo sem transcrição"
        );
        assert!(
            !presignou.load(Ordering::SeqCst),
            "sem transcrição não há por que pré-assinar URL para a IA"
        );

        pg_handle.abort();
        wa_handle.abort();
        st_handle.abort();
    }

    #[tokio::test]
    async fn fluxos_cache_respeita_ttl() {
        let cache = FluxosCache::com_ttl(Duration::from_millis(50));
        let tenant = Uuid::new_v4();
        assert!(cache.obter(tenant).await.is_none(), "vazio no início");

        cache
            .gravar(
                tenant,
                Arc::new(vec![FluxoItem {
                    chave: "Vendas - funil".to_string(),
                    fluxo_id: 1,
                }]),
            )
            .await;
        assert!(cache.obter(tenant).await.is_some(), "fresco após gravar");

        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(cache.obter(tenant).await.is_none(), "expira após o TTL");
    }

    /// Plano 43 (E3): no miss, 100 mensagens simultâneas do mesmo tenant fazem
    /// UMA carga do catálogo.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn cache_por_tenant_coalesce_cem_cargas_simultaneas() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        const N: usize = 100;
        let cache = FluxosCache::novo();
        let cargas = Arc::new(AtomicUsize::new(0));
        let barreira = Arc::new(tokio::sync::Barrier::new(N));
        let tenant = Uuid::new_v4();

        let mut tarefas = tokio::task::JoinSet::new();
        for _ in 0..N {
            let (cache, cargas, barreira) = (cache.clone(), cargas.clone(), barreira.clone());
            tarefas.spawn(async move {
                barreira.wait().await;
                cache
                    .obter_ou_carregar(tenant, async {
                        cargas.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        Ok::<_, std::convert::Infallible>(Arc::new(vec![FluxoItem {
                            chave: "Vendas - funil".to_string(),
                            fluxo_id: 1,
                        }]))
                    })
                    .await
            });
        }
        while let Some(resultado) = tarefas.join_next().await {
            let fluxos = resultado.expect("tarefa do teste").expect("carga");
            assert_eq!(fluxos.len(), 1);
        }
        assert_eq!(cargas.load(Ordering::SeqCst), 1);
    }

    /// Plano 43 (E3): falha da carga não fica no cache.
    #[tokio::test]
    async fn cache_por_tenant_nao_grava_falha() {
        let cache = IntentsCache::novo();
        let tenant = Uuid::new_v4();
        let falha = cache
            .obter_ou_carregar(tenant, async { Err::<Arc<Vec<_>>, _>("rpc caiu") })
            .await;
        assert!(falha.is_err());
        assert!(cache.obter(tenant).await.is_none(), "falha não gravada");

        let ok = cache
            .obter_ou_carregar(tenant, async { Ok::<_, &str>(Arc::new(Vec::new())) })
            .await;
        assert!(ok.is_ok());
        assert!(cache.obter(tenant).await.is_some(), "sucesso gravado");
    }

    /// A transferência só dispara a RPC quando a chave devolvida pela IA casa um fluxo
    /// conhecido; chave desconhecida é ignorada (sem transferência).
    #[tokio::test]
    async fn aplicar_transferencia_ia_chama_rpc_quando_chave_casa() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29430";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let transferiu = Arc::new(AtomicBool::new(false));
        let transferiu_c = transferiu.clone();
        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers").route(
            "TransferirAtendimentoParaFluxo",
            move |env| {
                let flag = transferiu_c.clone();
                Box::pin(async move {
                    flag.store(true, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(
                            &serde_json::json!({ "transferido": true, "etapa_id": 11 }),
                        )
                        .unwrap(),
                        ..env
                    }
                })
            },
        );
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            whatsapp_client: pg_client.clone(),
            storage_client: pg_client.clone(),
            pg_client,
            ia_client: std::sync::Arc::new(ia_engine::MockIaEngineClient::new()),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };

        let fluxos = vec![FluxoItem {
            chave: "Vendas - funil".to_string(),
            fluxo_id: 7,
        }];

        // Chave desconhecida: não transfere.
        aplicar_transferencia_ia(
            &state,
            Uuid::new_v4(),
            42,
            &fluxos,
            "Inexistente - x",
            serde_json::json!({}),
            "c",
            "tp",
        )
        .await;
        assert!(
            !transferiu.load(Ordering::SeqCst),
            "chave desconhecida não transfere"
        );

        // Chave conhecida: dispara a RPC de transferência.
        aplicar_transferencia_ia(
            &state,
            Uuid::new_v4(),
            42,
            &fluxos,
            "Vendas - funil",
            serde_json::json!({}),
            "c",
            "tp",
        )
        .await;
        assert!(
            transferiu.load(Ordering::SeqCst),
            "chave conhecida transfere"
        );

        pg_handle.abort();
    }

    /// P4 — a chave da IA com caixa, espaços e acentos diferentes da do fluxo ainda
    /// casa, e a RPC recebe o `fluxo_id` certo, sem precisar recarregar a lista.
    #[tokio::test]
    async fn aplicar_transferencia_ia_casa_chave_com_caixa_e_acento_diferentes() {
        use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29433";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let fluxo_recebido = Arc::new(AtomicI64::new(0));
        let fluxo_recebido_c = fluxo_recebido.clone();
        let recarregou = Arc::new(AtomicBool::new(false));
        let recarregou_c = recarregou.clone();
        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers")
            .route("TransferirAtendimentoParaFluxo", move |env| {
                let fluxo = fluxo_recebido_c.clone();
                Box::pin(async move {
                    let body: serde_json::Value = serde_json::from_slice(&env.payload).unwrap();
                    fluxo.store(body["fluxo_id"].as_i64().unwrap_or(-1), Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(
                            &serde_json::json!({ "transferido": true, "etapa_id": 11 }),
                        )
                        .unwrap(),
                        ..env
                    }
                })
            })
            .route("ListarFluxosDoTenant", move |env| {
                let flag = recarregou_c.clone();
                Box::pin(async move {
                    flag.store(true, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "fluxos": [] })).unwrap(),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            whatsapp_client: pg_client.clone(),
            storage_client: pg_client.clone(),
            pg_client,
            ia_client: Arc::new(ia_engine::MockIaEngineClient::new()),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };

        let fluxos = vec![
            FluxoItem {
                chave: "Atendimento - Triagem inicial".to_string(),
                fluxo_id: 300,
            },
            FluxoItem {
                chave: "Comercial - Cotações e Pedidos".to_string(),
                fluxo_id: 301,
            },
        ];

        aplicar_transferencia_ia(
            &state,
            Uuid::new_v4(),
            42,
            &fluxos,
            "  COMERCIAL -  cotacoes e pedidos ",
            serde_json::json!({ "motor": "jev", "motivo": "pede_humano" }),
            "c",
            "tp",
        )
        .await;

        assert_eq!(
            fluxo_recebido.load(Ordering::SeqCst),
            301,
            "a chave normalizada casa o fluxo Comercial"
        );
        assert!(
            !recarregou.load(Ordering::SeqCst),
            "chave que casa não recarrega os fluxos"
        );

        pg_handle.abort();
    }

    /// P4 — chave que não casa a lista em mãos (cache velho) invalida o cache, recarrega
    /// os fluxos UMA vez e transfere se o fluxo aparecer na lista nova.
    #[tokio::test]
    async fn aplicar_transferencia_ia_recarrega_fluxos_quando_chave_nao_casa() {
        use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29434";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let fluxo_recebido = Arc::new(AtomicI64::new(0));
        let fluxo_recebido_c = fluxo_recebido.clone();
        let recargas = Arc::new(AtomicUsize::new(0));
        let recargas_c = recargas.clone();
        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers")
            .route("TransferirAtendimentoParaFluxo", move |env| {
                let fluxo = fluxo_recebido_c.clone();
                Box::pin(async move {
                    let body: serde_json::Value = serde_json::from_slice(&env.payload).unwrap();
                    fluxo.store(body["fluxo_id"].as_i64().unwrap_or(-1), Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "transferido": true }))
                            .unwrap(),
                        ..env
                    }
                })
            })
            .route("ListarFluxosDoTenant", move |env| {
                let contador = recargas_c.clone();
                Box::pin(async move {
                    contador.fetch_add(1, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({
                            "fluxos": [
                                { "id": 302, "setor": "Financeiro", "descricao": "Boletos" }
                            ]
                        }))
                        .unwrap(),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            whatsapp_client: pg_client.clone(),
            storage_client: pg_client.clone(),
            pg_client,
            ia_client: Arc::new(ia_engine::MockIaEngineClient::new()),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };

        // Lista velha: o fluxo Financeiro ainda não existia nela.
        let fluxos_velhos = vec![FluxoItem {
            chave: "Comercial - vendas".to_string(),
            fluxo_id: 301,
        }];

        aplicar_transferencia_ia(
            &state,
            Uuid::new_v4(),
            42,
            &fluxos_velhos,
            "financeiro - BOLETOS",
            serde_json::json!({ "motor": "llm" }),
            "c",
            "tp",
        )
        .await;

        assert_eq!(
            recargas.load(Ordering::SeqCst),
            1,
            "uma recarga por tentativa"
        );
        assert_eq!(
            fluxo_recebido.load(Ordering::SeqCst),
            302,
            "transfere para o fluxo achado na lista recarregada"
        );

        // Chave que nem a lista nova conhece: recarrega uma vez e não transfere.
        fluxo_recebido.store(0, Ordering::SeqCst);
        aplicar_transferencia_ia(
            &state,
            Uuid::new_v4(),
            43,
            &fluxos_velhos,
            "Jurídico - contratos",
            serde_json::json!({ "motor": "llm" }),
            "c",
            "tp",
        )
        .await;

        assert_eq!(
            recargas.load(Ordering::SeqCst),
            2,
            "uma recarga por tentativa"
        );
        assert_eq!(
            fluxo_recebido.load(Ordering::SeqCst),
            0,
            "chave desconhecida não transfere"
        );

        pg_handle.abort();
    }

    /// Sentimento avaliado com sucesso persiste nota/label via
    /// `AtualizarSentimentoAtendimento`; best-effort, nunca propaga erro.
    #[tokio::test]
    async fn avaliar_sentimento_best_effort_persiste_nota_e_label() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let _guard = WORKER_TEST_MUTEX.lock().await;
        let pg_addr = "tcp://127.0.0.1:29431";
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", pg_addr);

        let persistiu = Arc::new(AtomicBool::new(false));
        let persistiu_c = persistiu.clone();
        let pg_server = Server::new(Endpoint::parse(pg_addr).unwrap(), "flatbuffers")
            .route("ResolverConfigIa", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({
                            "llm_provider": "openai",
                            "llm_model": "gpt-4o-mini",
                            "api_key": "sk-teste",
                        }))
                        .unwrap(),
                        ..env
                    }
                })
            })
            .route("AtualizarSentimentoAtendimento", move |env| {
                let flag = persistiu_c.clone();
                Box::pin(async move {
                    let body: serde_json::Value = serde_json::from_slice(&env.payload).unwrap();
                    assert_eq!(body["nota"].as_i64(), Some(8));
                    assert_eq!(body["label"].as_str(), Some("positivo"));
                    flag.store(true, Ordering::SeqCst);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({})).unwrap(),
                        ..env
                    }
                })
            });
        let pg_handle = tokio::spawn(async move { pg_server.run().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(150)).await;

        let mut mock_ia = ia_engine::MockIaEngineClient::new();
        mock_ia.expect_sentimento().times(1).returning(|_, _| {
            Ok(ia_engine::client::SentimentoOutput {
                nota: 8,
                sentimento: "positivo".to_string(),
                feedback: "cliente satisfeito".to_string(),
            })
        });

        let pg_client = Arc::new(transport::conectar_cliente("data_postgres").await.unwrap());
        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            whatsapp_client: pg_client.clone(),
            storage_client: pg_client.clone(),
            pg_client,
            ia_client: Arc::new(mock_ia),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };

        avaliar_sentimento_best_effort(
            &state,
            Uuid::new_v4(),
            "tenant-x",
            42,
            "estou muito feliz com o atendimento",
            "c",
            "tp",
        )
        .await;

        assert!(
            persistiu.load(Ordering::SeqCst),
            "deveria ter persistido a nota/label do sentimento"
        );

        pg_handle.abort();
    }

    /// P1.1-B — Dedupe realtime: o discriminador nunca contém PII (telefone).
    #[test]
    fn publicar_realtime_unico_discriminador_sem_pii() {
        // A chave de dedupe é montada só com ids, tipo e status.
        let tenant = Uuid::nil();
        let chave = chave_dedupe_realtime(
            tenant,
            "mensagem.status_atualizado",
            &format!("{}:{}", 12345, "delivered"),
        );
        assert_eq!(
            chave,
            format!("tenant:{tenant}:rt:mensagem.status_atualizado:12345:delivered")
        );
        // Status diferentes da mesma mensagem não colidem na janela.
        assert_ne!(
            chave,
            chave_dedupe_realtime(tenant, "mensagem.status_atualizado", "12345:read")
        );
    }

    /// P1.1-B — Buffer com hash: chave sem telefone, determinístico por sender.
    #[tokio::test]
    async fn buffer_chave_hash_sem_telefone() {
        // O módulo buffer_mensagens usa sha256 truncado: a chave não expõe PII.
        let sender = "5511999998888";

        use crate::buffer_mensagens;
        let h1 = buffer_mensagens::hash_sender(sender);
        let h2 = buffer_mensagens::hash_sender(sender);

        // Determinístico
        assert_eq!(h1, h2);
        // Sem telefone
        assert!(!h1.contains("5511"));
        assert!(!h1.contains("9999"));
        // 16 caracteres hex
        assert_eq!(h1.len(), 16);
    }

    /// P1.1-B — Stream defasado: canal com capacidade 1 para forçar Lagged.
    #[tokio::test]
    async fn stream_atendimentos_lagged_emite_aviso() {
        // Teste unitário: criar um broadcast com capacidade 1,
        // enviar 2 mensagens rapidamente, e verificar que o recv()
        // retorna Lagged.
        let (tx, mut rx) = tokio::sync::broadcast::channel::<String>(1);

        tx.send("evento_1".to_string()).ok();
        tx.send("evento_2".to_string()).ok();

        // Com capacidade 1, evento_1 foi sobrescrito: o primeiro recv informa a perda...
        assert!(matches!(
            rx.recv().await,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(1))
        ));

        // ...e o canal continua utilizável: é por isso que o stream_atendimentos
        // avisa `stream.defasado` e segue no laço em vez de encerrar.
        assert_eq!(rx.recv().await, Ok("evento_2".to_string()));
    }

    // --- P6: foto do contato no R2 ---

    #[test]
    fn chave_avatar_e_pelo_conteudo_e_sem_pii() {
        let a = chave_avatar(7, "QUJD");
        assert!(a.starts_with("contatos/7/avatar-"), "{a}");
        assert!(a.ends_with(".jpg"), "{a}");
        // `avatar-` + 8 hex + `.jpg`.
        let sha8 = &a["contatos/7/avatar-".len()..a.len() - ".jpg".len()];
        assert_eq!(sha8.len(), 8);
        assert!(sha8.chars().all(|c| c.is_ascii_hexdigit()));
        // Mesma foto, mesma chave; foto nova, chave nova.
        assert_eq!(a, chave_avatar(7, "QUJD"));
        assert_ne!(a, chave_avatar(7, "REVG"));
        // Cabe em `foto_perfil` (VARCHAR(255)).
        assert!(chave_avatar(i32::MAX, "QUJD").len() <= 255);
    }

    #[test]
    fn chave_trava_foto_so_tem_ids() {
        let t = Uuid::nil();
        assert_eq!(chave_trava_foto(t, 7), format!("tenant:{t}:foto:sync:7"));
    }

    #[test]
    fn telefone_do_contato_do_evento_prefere_o_numero_real_ao_lid() {
        let lid = serde_json::json!({
            "remoteJid": "82506422431828@lid",
            "remoteJidAlt": "558899990000@s.whatsapp.net",
        });
        assert_eq!(telefone_do_contato_do_evento(&lid), "558899990000");
        // Sem alternativo, fica o que veio (comportamento anterior).
        let so_lid = serde_json::json!({ "remoteJid": "82506422431828@lid" });
        assert_eq!(telefone_do_contato_do_evento(&so_lid), "82506422431828");
        let comum = serde_json::json!({ "id": "5511999998888@s.whatsapp.net" });
        assert_eq!(telefone_do_contato_do_evento(&comum), "5511999998888");
        assert_eq!(telefone_do_contato_do_evento(&serde_json::json!({})), "");
    }

    /// `events.PushName` da evolution-go: `JID` por LID com `JIDAlt` telefone.
    #[test]
    fn telefone_e_nome_do_push_name_da_evolution_go() {
        let push = serde_json::json!({
            "JID": "82506422431828@lid",
            "JIDAlt": "558899990000@s.whatsapp.net",
            "OldPushName": "Antigo",
            "NewPushName": " Maria ",
        });
        assert_eq!(telefone_do_contato_do_evento(&push), "558899990000");
        assert_eq!(nome_de_perfil_do_evento(&push), "Maria");
    }

    /// `events.Contact` (agenda do aparelho): o `fullName` é o rótulo do dono
    /// do aparelho, não vira nome de perfil.
    #[test]
    fn nome_da_agenda_do_aparelho_nao_vira_nome_de_perfil() {
        let contato = serde_json::json!({
            "JID": "558899990000@s.whatsapp.net",
            "Action": { "fullName": "Maria da Padaria", "firstName": "Maria" },
            "FromFullSync": false,
        });
        assert_eq!(telefone_do_contato_do_evento(&contato), "558899990000");
        assert_eq!(nome_de_perfil_do_evento(&contato), "");
        // O formato Baileys continua valendo.
        let baileys = serde_json::json!({ "id": "5511@s.whatsapp.net", "pushName": "Ana" });
        assert_eq!(nome_de_perfil_do_evento(&baileys), "Ana");
    }

    #[test]
    fn telefone_da_foto_alterada_so_aceita_jid_de_usuario() {
        let jid = |j: &str| serde_json::json!({ "JID": j, "Remove": false });
        assert_eq!(
            telefone_da_foto_alterada(&jid("558899990000@s.whatsapp.net")).as_deref(),
            Some("558899990000")
        );
        // Sufixo de aparelho não faz parte do telefone.
        assert_eq!(
            telefone_da_foto_alterada(&jid("558899990000:12@s.whatsapp.net")).as_deref(),
            Some("558899990000")
        );
        // LID, grupo, vazio e lixo: nada a sincronizar.
        assert_eq!(telefone_da_foto_alterada(&jid("82506422431828@lid")), None);
        assert_eq!(telefone_da_foto_alterada(&jid("1203630@g.us")), None);
        assert_eq!(telefone_da_foto_alterada(&jid("@s.whatsapp.net")), None);
        assert_eq!(telefone_da_foto_alterada(&jid("abc@s.whatsapp.net")), None);
        assert_eq!(telefone_da_foto_alterada(&serde_json::json!({})), None);
    }

    #[test]
    fn so_falha_do_provedor_pausa_a_foto_do_tenant() {
        assert!(falha_pede_pausa_da_foto("download_falhou"));
        for codigo in [
            "destino_falhou",
            "sem_destino",
            "storage_falhou",
            "registro_falhou",
            "foto_vazia",
            "tipo_recusado",
        ] {
            assert!(!falha_pede_pausa_da_foto(codigo), "{codigo}");
        }
        let t = Uuid::nil();
        assert_eq!(chave_pausa_foto(t), format!("tenant:{t}:foto:pausa"));
    }

    /// Admissão sem espera: com as vagas tomadas, o pedido é recusado na hora
    /// (o consumidor nunca fica esperando a foto); vaga devolvida, volta a
    /// aceitar.
    #[test]
    fn admissao_da_foto_recusa_sem_esperar_quando_cheia() {
        let semaforo: &'static tokio::sync::Semaphore =
            Box::leak(Box::new(tokio::sync::Semaphore::new(2)));
        let a = admitir_foto(semaforo).expect("primeira vaga");
        let _b = admitir_foto(semaforo).expect("segunda vaga");
        assert!(admitir_foto(semaforo).is_none());
        drop(a);
        assert!(admitir_foto(semaforo).is_some());
    }

    fn evento_foto(tenant_id: &str, contato_id: i32) -> EventoBruto {
        EventoBruto {
            stream_id: "1-0".to_string(),
            tenant_id: tenant_id.to_string(),
            event_id: Uuid::now_v7().to_string(),
            event_type: EVENTO_FOTO_SINCRONIZAR.to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            traceparent: "00-trace-foto-01-01".to_string(),
            payload: serde_json::json!({ "contato_id": contato_id, "instance_id": null })
                .to_string(),
        }
    }

    /// Sobe os três serviços de dados com rotas mock para a sincronização da
    /// foto. `resposta_wa` é o que o `BaixarFotoDoContato` devolve. Registra os
    /// payloads de `PutFile` e de `RegistrarFotoDoContato`, na ordem.
    #[allow(clippy::type_complexity)]
    async fn servicos_da_foto(
        base: u16,
        resposta_wa: serde_json::Value,
    ) -> (
        AppState,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Vec<tokio::task::JoinHandle<()>>,
    ) {
        let pg_addr = format!("tcp://127.0.0.1:{base}");
        let wa_addr = format!("tcp://127.0.0.1:{}", base + 1);
        let st_addr = format!("tcp://127.0.0.1:{}", base + 2);
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", &pg_addr);
        std::env::set_var("SMARTCORE_DATA_WHATSAPP_ENDPOINT", &wa_addr);
        std::env::set_var("SMARTCORE_DATA_STORAGE_ENDPOINT", &st_addr);

        let registros: Arc<std::sync::Mutex<Vec<serde_json::Value>>> = Arc::default();
        let puts: Arc<std::sync::Mutex<Vec<serde_json::Value>>> = Arc::default();
        let pedidos_wa: Arc<std::sync::Mutex<Vec<serde_json::Value>>> = Arc::default();
        let (registros_c, puts_c, pedidos_wa_c) =
            (registros.clone(), puts.clone(), pedidos_wa.clone());

        let pg_server = Server::new(Endpoint::parse(&pg_addr).unwrap(), "flatbuffers")
            .route("DestinoDaFotoDoContato", |env| {
                Box::pin(async move {
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(
                            &serde_json::json!({ "instance_id": 42, "telefone": "5511999998888" }),
                        )
                        .unwrap(),
                        ..env
                    }
                })
            })
            .route("RegistrarFotoDoContato", move |env| {
                let registros = registros_c.clone();
                Box::pin(async move {
                    let p: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    registros.lock().unwrap().push(p);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(
                            &serde_json::json!({ "sucesso": true, "alterada": true }),
                        )
                        .unwrap(),
                        ..env
                    }
                })
            });
        let wa_server = Server::new(Endpoint::parse(&wa_addr).unwrap(), "flatbuffers").route(
            "BaixarFotoDoContato",
            move |env| {
                let pedidos = pedidos_wa_c.clone();
                let resposta = resposta_wa.clone();
                Box::pin(async move {
                    let p: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    pedidos.lock().unwrap().push(p);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&resposta).unwrap(),
                        ..env
                    }
                })
            },
        );
        let st_server = Server::new(Endpoint::parse(&st_addr).unwrap(), "flatbuffers").route(
            "PutFile",
            move |env| {
                let puts = puts_c.clone();
                Box::pin(async move {
                    let p: serde_json::Value =
                        serde_json::from_slice(&env.payload).unwrap_or_default();
                    puts.lock().unwrap().push(p);
                    Envelope {
                        kind: MessageKind::Reply as i32,
                        payload: serde_json::to_vec(&serde_json::json!({ "uri": "r2://k" }))
                            .unwrap(),
                        ..env
                    }
                })
            },
        );
        let handles = vec![
            tokio::spawn(async move { pg_server.run().await.unwrap() }),
            tokio::spawn(async move { wa_server.run().await.unwrap() }),
            tokio::spawn(async move { st_server.run().await.unwrap() }),
        ];
        tokio::time::sleep(Duration::from_millis(150)).await;

        let state = AppState {
            redis_conn: None,
            bus_conn: None,
            audit_logger: observability::AuditLogger::new_dummy("worker"),
            pg_client: Arc::new(transport::conectar_cliente("data_postgres").await.unwrap()),
            whatsapp_client: Arc::new(transport::conectar_cliente("data_whatsapp").await.unwrap()),
            storage_client: Arc::new(transport::conectar_cliente("data_storage").await.unwrap()),
            ia_client: Arc::new(ia_engine::MockIaEngineClient::new()),
            fluxos_cache: FluxosCache::novo(),
            ia_client_jev: None,
            intents_cache: IntentsCache::novo(),
        };
        (state, registros, puts, pedidos_wa, handles)
    }

    /// P6 — foto baixada: vai para o R2 com `content_type`, e a MESMA chave é
    /// registrada no contato. O número vem do `data_postgres`, não do evento.
    #[tokio::test]
    async fn sincronizar_foto_grava_no_r2_e_registra_a_chave() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let (state, registros, puts, pedidos_wa, handles) = servicos_da_foto(
            29460,
            serde_json::json!({ "base64": "QUJD", "mime": "image/jpeg" }),
        )
        .await;

        let tenant = Uuid::new_v4().to_string();
        processar_foto_do_contato(&state, evento_foto(&tenant, 7))
            .await
            .unwrap();

        let pedidos = pedidos_wa.lock().unwrap().clone();
        assert_eq!(pedidos.len(), 1);
        assert_eq!(pedidos[0]["id"], 42);
        assert_eq!(pedidos[0]["number"], "5511999998888");

        let puts = puts.lock().unwrap().clone();
        assert_eq!(puts.len(), 1);
        let chave = puts[0]["file_name"].as_str().unwrap().to_string();
        assert_eq!(chave, chave_avatar(7, "QUJD"));
        assert_eq!(puts[0]["content_type"], "image/jpeg");
        assert_eq!(puts[0]["content_base64"], "QUJD");

        let registros = registros.lock().unwrap().clone();
        assert_eq!(registros.len(), 1);
        assert_eq!(registros[0]["contato_id"], 7);
        assert_eq!(registros[0]["chave"], chave.as_str());

        for h in handles {
            h.abort();
        }
    }

    /// P6 — sem foto: nada vai para o R2, e o registro pede para apagar a chave.
    #[tokio::test]
    async fn sincronizar_foto_sem_foto_apaga_a_chave_sem_gravar_no_r2() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let (state, registros, puts, _pedidos_wa, handles) =
            servicos_da_foto(29463, serde_json::json!({ "sem_foto": true })).await;

        let tenant = Uuid::new_v4().to_string();
        processar_foto_do_contato(&state, evento_foto(&tenant, 8))
            .await
            .unwrap();

        assert!(puts.lock().unwrap().is_empty());
        let registros = registros.lock().unwrap().clone();
        assert_eq!(registros.len(), 1);
        assert_eq!(registros[0]["contato_id"], 8);
        assert_eq!(registros[0]["sem_foto"], true);
        assert!(registros[0].get("chave").is_none());

        for h in handles {
            h.abort();
        }
    }

    /// P6 — foto recusada (host fora do CDN): a chave atual fica, só a data
    /// anda; nada vai para o R2.
    #[tokio::test]
    async fn sincronizar_foto_recusada_so_registra_a_verificacao() {
        let _guard = WORKER_TEST_MUTEX.lock().await;
        let (state, registros, puts, _pedidos_wa, handles) =
            servicos_da_foto(29466, serde_json::json!({ "recusada": "host_recusado" })).await;

        let resultado = sincronizar_foto_do_contato(
            &state,
            &Uuid::new_v4().to_string(),
            9,
            None,
            "causa",
            "00-trace-foto-01-01",
        )
        .await;

        assert_eq!(resultado, Ok((ResultadoFoto::HostRecusado, false)));
        assert!(puts.lock().unwrap().is_empty());
        let registros = registros.lock().unwrap().clone();
        assert_eq!(registros.len(), 1);
        assert!(registros[0].get("chave").is_none());
        assert!(registros[0].get("sem_foto").is_none());

        for h in handles {
            h.abort();
        }
    }
}
