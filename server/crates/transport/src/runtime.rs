// transport/src/runtime.rs  (comentários em pt-br)
use crate::codec::Codec;
use crate::error::TransportError;
use crate::framing::{read_frame, write_frame, Frame};
use contracts::Envelope;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio::time::{sleep, timeout, Duration};

#[derive(Debug, Clone)]
pub enum Endpoint {
    Uds(PathBuf),
    Tcp(String), // host:port resolvível (IP ou hostname)
}

impl Endpoint {
    pub fn parse(s: &str) -> anyhow::Result<Self> {
        if let Some(path) = s.strip_prefix("unix://") {
            Ok(Endpoint::Uds(PathBuf::from(path)))
        } else if let Some(addr_str) = s.strip_prefix("tcp://") {
            // Aceita IP:porta E hostname:porta (DNS do Docker). Validamos só que há
            // host e porta; a resolução acontece no bind/dial via ToSocketAddrs do Tokio.
            if addr_str
                .rsplit_once(':')
                .is_none_or(|(h, p)| h.is_empty() || p.parse::<u16>().is_err())
            {
                anyhow::bail!("Endpoint TCP invalido (esperado host:porta): {}", addr_str);
            }
            Ok(Endpoint::Tcp(addr_str.to_string()))
        } else {
            anyhow::bail!(
                "Formato de endpoint invalido: {}. Deve comecar com unix:// ou tcp://",
                s
            )
        }
    }
}

// Parâmetros de resiliência do cliente (keepalive + reconexão com backoff).
const KEEPALIVE_INTERVALO: Duration = Duration::from_secs(15);
const KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(5);
const BACKOFF_INICIAL: Duration = Duration::from_millis(100);
const BACKOFF_MAX: Duration = Duration::from_secs(10);
const MAX_TENTATIVAS_RECONEXAO: u32 = 6;

/// Uma sessão multiplexada sobre uma única conexão física (UDS ou TCP).
/// Mantém o mapa de chamadas pendentes (corr_id → oneshot) e um sinalizador de saúde
/// que os loops de leitura/escrita derrubam quando a conexão cai.
struct Conexao {
    tx: mpsc::Sender<Frame>,
    pendentes: Arc<Mutex<HashMap<u128, oneshot::Sender<Frame>>>>,
    saudavel: Arc<AtomicBool>,
}

impl Conexao {
    /// Monta os loops de leitura/escrita sobre o stream e devolve a conexão pronta.
    fn nova<S>(stream: S) -> Arc<Self>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (tx, mut rx) = mpsc::channel::<Frame>(100);
        let pendentes = Arc::new(Mutex::new(HashMap::<u128, oneshot::Sender<Frame>>::new()));
        let saudavel = Arc::new(AtomicBool::new(true));

        let (mut read_half, mut write_half) = tokio::io::split(stream);

        // Loop de escrita: consome do canal rx e envia no socket. Ao falhar, marca a
        // conexão como morta para disparar a reconexão na próxima chamada.
        let saudavel_w = saudavel.clone();
        tokio::spawn(async move {
            while let Some(frame) = rx.recv().await {
                if let Err(e) = write_frame(&mut write_half, &frame).await {
                    tracing::error!("Erro de escrita no loop do cliente: {:?}", e);
                    break;
                }
            }
            saudavel_w.store(false, Ordering::SeqCst);
        });

        // Loop de leitura: lê do socket e entrega ao oneshot correspondente (inclui PONGs,
        // que são roteados pelo mesmo corr_id do PING). Ao cair, marca a conexão como morta.
        let pendentes_loop = pendentes.clone();
        let saudavel_r = saudavel.clone();
        tokio::spawn(async move {
            loop {
                match read_frame(&mut read_half).await {
                    Ok(frame) => {
                        let mut map = pendentes_loop.lock().await;
                        if let Some(tx_resp) = map.remove(&frame.corr_id) {
                            let _ = tx_resp.send(frame);
                        } else {
                            tracing::warn!(
                                "Resposta recebida sem chamada pendente para corr_id: {}",
                                frame.corr_id
                            );
                        }
                    }
                    Err(e) => {
                        tracing::debug!("Loop de leitura encerrado (conexao fechada): {:?}", e);
                        break;
                    }
                }
            }
            saudavel_r.store(false, Ordering::SeqCst);
        });

        Arc::new(Self {
            tx,
            pendentes,
            saudavel,
        })
    }

    fn esta_saudavel(&self) -> bool {
        self.saudavel.load(Ordering::SeqCst)
    }

    fn marcar_morta(&self) {
        self.saudavel.store(false, Ordering::SeqCst);
    }

    /// Registra a chamada pendente e envia o frame; devolve o receiver da resposta.
    async fn enviar(&self, frame: Frame) -> Result<oneshot::Receiver<Frame>, TransportError> {
        let (resp_tx, resp_rx) = oneshot::channel();
        let corr_id = frame.corr_id;
        self.pendentes.lock().await.insert(corr_id, resp_tx);
        if self.tx.send(frame).await.is_err() {
            self.pendentes.lock().await.remove(&corr_id);
            self.marcar_morta();
            return Err(TransportError::Closed);
        }
        Ok(resp_rx)
    }

    async fn remover_pendente(&self, corr_id: u128) {
        self.pendentes.lock().await.remove(&corr_id);
    }
}

/// Dispara um ping periódico (PING→PONG) para detectar conexão morta de forma proativa.
/// Encerra-se sozinho quando a conexão é marcada como não saudável.
fn iniciar_keepalive(conexao: Arc<Conexao>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(KEEPALIVE_INTERVALO);
        ticker.tick().await; // descarta o primeiro tick imediato
        loop {
            ticker.tick().await;
            if !conexao.esta_saudavel() {
                break;
            }
            let corr_id = uuid::Uuid::now_v7().as_u128();
            let ping = Frame {
                flags: crate::framing::flags::PING,
                corr_id,
                body: Vec::new(),
            };
            let resp_rx = match conexao.enviar(ping).await {
                Ok(rx) => rx,
                Err(_) => break,
            };
            match timeout(KEEPALIVE_TIMEOUT, resp_rx).await {
                Ok(Ok(_)) => {} // PONG recebido: conexão viva
                _ => {
                    tracing::warn!("Keepalive sem PONG no prazo; marcando conexao como morta.");
                    conexao.remover_pendente(corr_id).await;
                    conexao.marcar_morta();
                    break;
                }
            }
        }
    });
}

/// Cliente resiliente que multiplexa várias chamadas na mesma conexão (o que o HTTP/2 dá ao
/// gRPC de graça) e reconecta com backoff exponencial + jitter quando a conexão cai, mantendo
/// keepalive ativo. O `codec` é independente da conexão e sobrevive às reconexões.
pub struct MuxClient {
    endpoint: Endpoint,
    codec: Box<dyn Codec>,
    conexao: Mutex<Option<Arc<Conexao>>>,
    disjuntor: Option<Arc<crate::disjuntor::Disjuntor>>,
}

impl MuxClient {
    /// Conecta a um endpoint estabelecendo já a primeira conexão (falha cedo se indisponível).
    pub async fn conectar(endpoint: Endpoint, codec: Box<dyn Codec>) -> anyhow::Result<Self> {
        let cliente = Self {
            endpoint,
            codec,
            conexao: Mutex::new(None),
            disjuntor: None,
        };
        let conexao = cliente.reconectar_com_backoff().await.map_err(|_| {
            anyhow::anyhow!(
                "Falha ao conectar ao endpoint {:?} apos multiplas tentativas",
                cliente.endpoint
            )
        })?;
        iniciar_keepalive(conexao.clone());
        *cliente.conexao.lock().await = Some(conexao);
        Ok(cliente)
    }

    /// Liga um disjuntor ao cliente: toda falha de transporte (prazo, conexão) e
    /// todo sucesso alimentam o disjuntor. O cliente NÃO rejeita chamadas com o
    /// disjuntor aberto — quem decide segurar o trabalho é o consumidor do bus
    /// (ver `bus::Consumer::com_disjuntor`).
    pub fn com_disjuntor(mut self, disjuntor: Arc<crate::disjuntor::Disjuntor>) -> Self {
        self.disjuntor = Some(disjuntor);
        self
    }

    pub fn disjuntor(&self) -> Option<&Arc<crate::disjuntor::Disjuntor>> {
        self.disjuntor.as_ref()
    }

    /// Disca o endpoint uma vez e monta a conexão multiplexada.
    async fn discar(&self) -> anyhow::Result<Arc<Conexao>> {
        match &self.endpoint {
            Endpoint::Uds(path) => {
                #[cfg(unix)]
                {
                    let stream = UnixStream::connect(path).await?;
                    Ok(Conexao::nova(stream))
                }
                #[cfg(not(unix))]
                {
                    anyhow::bail!(
                        "Unix Domain Sockets nao sao suportados em Windows. Endpoint: {:?}",
                        path
                    );
                }
            }
            Endpoint::Tcp(addr) => {
                let stream = tokio::net::TcpStream::connect(addr.as_str()).await?;
                Ok(Conexao::nova(stream))
            }
        }
    }

    /// Tenta reconectar com backoff exponencial e jitter, respeitando um teto de tentativas.
    async fn reconectar_com_backoff(&self) -> Result<Arc<Conexao>, TransportError> {
        let mut atraso = BACKOFF_INICIAL;
        for tentativa in 1..=MAX_TENTATIVAS_RECONEXAO {
            match self.discar().await {
                Ok(conexao) => {
                    if tentativa > 1 {
                        tracing::info!(tentativa, "Reconexao ao endpoint bem-sucedida.");
                    }
                    return Ok(conexao);
                }
                Err(e) => {
                    tracing::warn!(
                        tentativa,
                        atraso_ms = atraso.as_millis() as u64,
                        erro = %e,
                        "Falha ao conectar; aguardando backoff."
                    );
                    if tentativa == MAX_TENTATIVAS_RECONEXAO {
                        break;
                    }
                    sleep(atraso + jitter(atraso)).await;
                    atraso = (atraso * 2).min(BACKOFF_MAX);
                }
            }
        }
        Err(TransportError::Closed)
    }

    /// Garante uma conexão saudável, reconectando (sob lock) quando a atual caiu.
    async fn garantir_conexao(&self) -> Result<Arc<Conexao>, TransportError> {
        let mut guard = self.conexao.lock().await;
        if let Some(c) = guard.as_ref() {
            if c.esta_saudavel() {
                return Ok(c.clone());
            }
        }
        let nova = self.reconectar_com_backoff().await?;
        iniciar_keepalive(nova.clone());
        *guard = Some(nova.clone());
        Ok(nova)
    }

    async fn invalidar_conexao(&self) {
        *self.conexao.lock().await = None;
    }

    /// Executa uma chamada request/reply síncrona com timeout. Reconecta e repete uma vez
    /// quando a conexão cai durante o envio/espera; o timeout do chamador NÃO dispara reconexão.
    ///
    /// Falhas de transporte são contadas em `smartcore_rpc_cliente_falha_total`. O
    /// `smartcore_rpc_total` do servidor não as enxerga: no incidente de 2026-11-16 a
    /// resposta chegou depois do prazo e o servidor registrou a chamada como sucesso.
    pub async fn call(&self, env: Envelope, prazo: Duration) -> Result<Envelope, TransportError> {
        let method = env.method.clone();
        let resultado = self.call_interno(env, prazo).await;
        match &resultado {
            Ok(_) => {
                if let Some(d) = &self.disjuntor {
                    d.registrar_sucesso();
                }
            }
            Err(e) => {
                let motivo = match e {
                    TransportError::Timeout => Some("timeout"),
                    TransportError::Closed | TransportError::Io(_) => Some("conexao"),
                    _ => None,
                };
                if let Some(motivo) = motivo {
                    contar_falha_cliente(&method, motivo);
                    if let Some(d) = &self.disjuntor {
                        d.registrar_falha();
                    }
                }
            }
        }
        resultado
    }

    async fn call_interno(
        &self,
        mut env: Envelope,
        prazo: Duration,
    ) -> Result<Envelope, TransportError> {
        crate::origem::completar_origem(&mut env);
        let body = self.codec.encode(&env).to_vec();
        for _ in 0..2 {
            let conexao = self.garantir_conexao().await?;
            let corr_id = uuid::Uuid::now_v7().as_u128();
            let frame = Frame {
                flags: 0,
                corr_id,
                body: body.clone(),
            };

            let resp_rx = match conexao.enviar(frame).await {
                Ok(rx) => rx,
                Err(_) => {
                    self.invalidar_conexao().await;
                    continue;
                }
            };

            match timeout(prazo, resp_rx).await {
                Ok(Ok(f)) => return self.codec.decode(&f.body),
                Ok(Err(_)) => {
                    // Canal fechado pelo loop de leitura: a conexão caiu — reconectar e repetir.
                    self.invalidar_conexao().await;
                    continue;
                }
                Err(_) => {
                    conexao.remover_pendente(corr_id).await;
                    return Err(TransportError::Timeout);
                }
            }
        }
        Err(TransportError::Closed)
    }
}

fn contar_falha_cliente(method: &str, motivo: &'static str) {
    opentelemetry::global::meter("transport")
        .u64_counter("smartcore_rpc_cliente_falha_total")
        .with_description("Chamadas RPC que falharam no cliente (prazo expirado ou conexao caida)")
        .init()
        .add(
            1,
            &[
                opentelemetry::KeyValue::new("method", method.to_string()),
                opentelemetry::KeyValue::new("motivo", motivo),
            ],
        );
}

/// Jitter pseudo-aleatório de até ~1/3 do atraso base, sem dependência externa de RNG.
fn jitter(base: Duration) -> Duration {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0) as u64;
    let teto = (base.as_millis() as u64 / 3).max(1);
    Duration::from_millis(nanos % teto)
}

pub type Handler =
    Arc<dyn Fn(Envelope) -> futures_util::future::BoxFuture<'static, Envelope> + Send + Sync>;

/// O `accept` esgotou descritores de arquivo? Nesse caso a falha é transitória.
///
/// # Por que isto não pode ser fatal
///
/// Em 2026-09-08 13:15 o `data_postgres` derrubou o servidor RPC inteiro com
/// "Servidor RPC parou com erro crítico: Too many open files (os error 24)".
/// Uma rajada de webhooks (6829 em 11 minutos) encostou no limite de
/// descritores — que nos containers era o *soft* padrão de 1024 — e o `?` do
/// `listener.accept().await?` propagou o erro para fora do `run()`, matando o
/// processo.
///
/// Esgotar descritores é condição de PRESSÃO, não de corrupção: os handlers em
/// voo terminam, os sockets fecham e o `accept` volta a funcionar em
/// milissegundos. Derrubar o servidor é a pior reação possível — e foi o começo
/// de uma interrupção que durou três dias, porque no restart o serviço bateu em
/// outro problema e nunca mais subiu.
///
/// `raw_os_error` numérico porque a `std` não expõe EMFILE/ENFILE em
/// `ErrorKind` fora do nightly. 24/23 valem em Linux e macOS.
fn esgotou_descritores(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(24) | Some(23))
}

/// Pausa curta depois de um `accept` que esgotou descritores. Existe para o laço
/// não virar espera ocupada enquanto os handlers em voo devolvem seus sockets.
const PAUSA_APOS_ESGOTAR_DESCRITORES: std::time::Duration = std::time::Duration::from_millis(100);

pub struct Server {
    endpoint: Endpoint,
    handlers: Arc<HashMap<String, Handler>>,
    codec_name: String,
    semaforo: Arc<tokio::sync::Semaphore>, // P3: Admission control
}

impl Server {
    pub fn new(endpoint: Endpoint, codec_name: &str) -> Self {
        Self {
            endpoint,
            handlers: Arc::new(HashMap::new()),
            codec_name: codec_name.to_string(),
            semaforo: Arc::new(tokio::sync::Semaphore::new(64)), // Default 64 concorrentes
        }
    }

    pub fn from_env(svc_name: &str) -> Self {
        let env_key = format!("SMARTCORE_{}_ENDPOINT", svc_name.to_uppercase());
        let endpoint_str = std::env::var(&env_key)
            .unwrap_or_else(|_| format!("unix:///var/run/smartcore/{}.sock", svc_name));
        let endpoint = Endpoint::parse(&endpoint_str).unwrap_or_else(|_| {
            // Fallback para Windows usando caminho local
            Endpoint::Uds(PathBuf::from(format!(
                "c:/temp/smartcore_{}.sock",
                svc_name
            )))
        });

        let codec_key = format!("SMARTCORE_{}_CODEC", svc_name.to_uppercase());
        let codec_name = std::env::var(&codec_key).unwrap_or_else(|_| "flatbuffers".to_string());

        // P3: Lê o limite in-flight do serviço correspondente
        let max_inflight_key = format!("SMARTCORE_{}_MAX_INFLIGHT", svc_name.to_uppercase());
        let max_inflight = std::env::var(&max_inflight_key)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(64usize);

        Self {
            endpoint,
            handlers: Arc::new(HashMap::new()),
            codec_name,
            semaforo: Arc::new(tokio::sync::Semaphore::new(max_inflight)),
        }
    }

    pub fn route<F>(mut self, method: &str, handler: F) -> Self
    where
        F: Fn(Envelope) -> futures_util::future::BoxFuture<'static, Envelope>
            + Send
            + Sync
            + 'static,
    {
        let handlers = Arc::get_mut(&mut self.handlers).unwrap();
        handlers.insert(method.to_string(), Arc::new(handler));
        self
    }

    pub async fn run(self) -> anyhow::Result<()> {
        let handlers = self.handlers.clone();
        let codec_name = self.codec_name.clone();
        let semaforo = self.semaforo.clone(); // P3

        match self.endpoint {
            Endpoint::Uds(path) => {
                #[cfg(unix)]
                {
                    // Se o socket UDS ja existir, remove-o
                    if path.exists() {
                        let _ = std::fs::remove_file(&path);
                    }

                    // Garantir diretorio pai
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }

                    let listener = UnixListener::bind(&path)?;
                    tracing::info!("Servidor UDS rodando em {:?}", path);

                    loop {
                        let (stream, _) = match listener.accept().await {
                            Ok(par) => par,
                            // Ver `esgotou_descritores`: pressão, não corrupção.
                            Err(e) if esgotou_descritores(&e) => {
                                tracing::error!(
                                    erro = %e,
                                    "accept sem descritores disponíveis; pausando e seguindo"
                                );
                                tokio::time::sleep(PAUSA_APOS_ESGOTAR_DESCRITORES).await;
                                continue;
                            }
                            Err(e) => return Err(e.into()),
                        };
                        let handlers_clone = handlers.clone();
                        let codec_name_clone = codec_name.clone();
                        let semaforo_clone = semaforo.clone(); // P3
                        tokio::spawn(async move {
                            if let Err(e) = handle_connection(
                                stream,
                                handlers_clone,
                                codec_name_clone,
                                semaforo_clone,
                            )
                            .await
                            {
                                tracing::error!("Erro lidando com conexao UDS: {:?}", e);
                            }
                        });
                    }
                }
                #[cfg(not(unix))]
                {
                    anyhow::bail!("Unix Domain Sockets nao sao suportados em Windows. Endpoint solicitado: {:?}", path);
                }
            }
            Endpoint::Tcp(addr) => {
                let listener = TcpListener::bind(addr.as_str()).await?;
                let local = listener.local_addr().ok();
                tracing::info!(endpoint = %addr, local = ?local, "Servidor TCP rodando");

                loop {
                    let (stream, _) = match listener.accept().await {
                        Ok(par) => par,
                        // Ver `esgotou_descritores`: foi por aqui que o
                        // data_postgres morreu em 2026-09-08.
                        Err(e) if esgotou_descritores(&e) => {
                            tracing::error!(
                                erro = %e,
                                "accept sem descritores disponíveis; pausando e seguindo"
                            );
                            tokio::time::sleep(PAUSA_APOS_ESGOTAR_DESCRITORES).await;
                            continue;
                        }
                        Err(e) => return Err(e.into()),
                    };
                    let handlers_clone = handlers.clone();
                    let codec_name_clone = codec_name.clone();
                    let semaforo_clone = semaforo.clone(); // P3
                    tokio::spawn(async move {
                        if let Err(e) = handle_connection(
                            stream,
                            handlers_clone,
                            codec_name_clone,
                            semaforo_clone,
                        )
                        .await
                        {
                            tracing::error!("Erro lidando com conexao TCP: {:?}", e);
                        }
                    });
                }
            }
        }
    }
}

/// Span de um RPC recebido, filho do `traceparent` que veio no envelope.
///
/// Sem ele cada serviço de dados abria spans soltos, e o Tempo mostrava o
/// `mcp_server`, o `worker` e o `data_postgres` como traces independentes.
/// Os `#[tracing::instrument]` dos handlers ficam aninhados sob este span, e o
/// trace passa a atravessar a fronteira do UDS/TCP. `traceparent` vazio ou
/// inválido só produz um span raiz — nunca falha o RPC.
fn span_do_rpc(env: &Envelope) -> tracing::Span {
    use tracing_opentelemetry::OpenTelemetrySpanExt;

    let span = tracing::info_span!(
        "rpc",
        otel.name = %env.method,
        rpc = %env.method,
        tenant_id = %env.tenant_id
    );
    if !env.traceparent.is_empty() {
        let contexto = opentelemetry::global::get_text_map_propagator(|propagador| {
            propagador.extract(&TraceparentDoEnvelope(&env.traceparent))
        });
        span.set_parent(contexto);
    }
    span
}

/// Quantas vezes o limiar do log de lentidão um método pode levar.
///
/// Estes passam pela internet (R2 e WhatsApp) e levam 0,6 a 1 s num dia normal. Com
/// o limiar dos demais, eram 1.019 dos 1.637 avisos da dev em 30 dias, e
/// escondiam os que pedem ação. A métrica de duração segue medindo todos.
fn folga_do_metodo(metodo: &str) -> f64 {
    match metodo {
        "PutFile" | "DownloadWhatsappMedia" | "BaixarFotoDoContato" => 6.0,
        _ => 1.0,
    }
}

/// Carrier só com o `traceparent`, para o propagador W3C.
struct TraceparentDoEnvelope<'a>(&'a str);

impl opentelemetry::propagation::Extractor for TraceparentDoEnvelope<'_> {
    fn get(&self, chave: &str) -> Option<&str> {
        (chave == "traceparent").then_some(self.0)
    }

    fn keys(&self) -> Vec<&str> {
        vec!["traceparent"]
    }
}

async fn handle_connection<S>(
    stream: S,
    handlers: Arc<HashMap<String, Handler>>,
    codec_name: String,
    semaforo: Arc<tokio::sync::Semaphore>, // P3
) -> anyhow::Result<()>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let meter = opentelemetry::global::meter("transport");
    let h_dur = meter
        .f64_histogram("smartcore_rpc_duration_ms")
        .with_unit("ms")
        .init();
    let c_total = meter.u64_counter("smartcore_rpc_total").init();

    let (mut read_half, mut write_half) = tokio::io::split(stream);

    // Inicializar o canal de escrita uma única vez por conexão
    let (write_tx, mut write_rx) = mpsc::channel::<Frame>(100);

    // Spawnar a task de escrita em background que detém write_half
    tokio::spawn(async move {
        while let Some(f) = write_rx.recv().await {
            if let Err(e) = write_frame(&mut write_half, &f).await {
                tracing::error!("Erro ao responder frame de escrita: {:?}", e);
                break;
            }
        }
    });

    loop {
        // Ler proximo frame do cliente
        let frame = match read_frame(&mut read_half).await {
            Ok(f) => f,
            Err(e) => {
                // EOF ou erro de conexao
                if e.kind() != std::io::ErrorKind::UnexpectedEof {
                    tracing::debug!("Conexao terminada: {:?}", e);
                }
                break;
            }
        };

        // Keepalive: responde PING com PONG (mesmo corr_id, corpo vazio) sem passar pelos handlers.
        if frame.flags & crate::framing::flags::PING != 0 {
            let pong = Frame {
                flags: crate::framing::flags::PONG,
                corr_id: frame.corr_id,
                body: Vec::new(),
            };
            let _ = write_tx.send(pong).await;
            continue;
        }

        // P3: Adquire o permit antes do processamento concorrente do frame.
        // O permit é liberado de volta ao semáforo quando a task de processamento termina.
        let permit = match semaforo.clone().acquire_owned().await {
            Ok(p) => p,
            Err(_) => break, // Semáforo fechado -> encerra conexão
        };

        let handlers_clone = handlers.clone();
        let codec_clone = match codec_name.as_str() {
            "grpc" => Box::new(crate::codec::GrpcCodec) as Box<dyn Codec>,
            _ => Box::new(crate::codec::FlatbuffersCodec) as Box<dyn Codec>,
        };

        let write_tx_clone = write_tx.clone();
        let h_dur_clone = h_dur.clone();
        let c_total_clone = c_total.clone();

        tokio::spawn(async move {
            let _permit = permit; // Mantém o permit vivo durante a execução do handler (libera ao fim)
            let inicio = std::time::Instant::now();
            // Decodificar o envelope
            match codec_clone.decode(&frame.body) {
                Ok(env) => {
                    let method = env.method.clone();
                    let response_env = if let Some(handler) = handlers_clone.get(&method) {
                        let span = span_do_rpc(&env);
                        tracing::Instrument::instrument(handler(env), span).await
                    } else {
                        // Retornar erro de metodo nao encontrado
                        Envelope {
                            tenant_id: env.tenant_id.clone(),
                            schema_version: env.schema_version,
                            message_id: uuid::Uuid::now_v7().to_string(),
                            causation_id: env.message_id.clone(),
                            traceparent: env.traceparent.clone(),
                            occurred_at: chrono::Utc::now().timestamp_millis(),
                            kind: contracts::MessageKind::Error as i32,
                            method: env.method.clone(),
                            payload: vec![],
                            error: Some(contracts::ErrorEnvelope {
                                code: "METHOD_NOT_FOUND".to_string(),
                                category: contracts::ErrorCategory::NotFound as i32,
                                severity: contracts::Severity::Error as i32,
                                message: format!(
                                    "Metodo {} nao suportado por este servidor",
                                    method
                                ),
                                user_message: "errors.method_not_found".to_string(),
                                user_message_fallback: "Recurso solicitado nao encontrado."
                                    .to_string(),
                                retryable: false,
                                trace_id: env.traceparent.clone(),
                                source_svc: "transport_runtime".to_string(),
                                details: vec![],
                                occurred_at: chrono::Utc::now().timestamp_millis(),
                            }),
                            auth_user_id: 0,
                            auth_scopes: vec![],
                            auth_is_superuser: false,
                            flow_permissions: vec![],
                            user_agent: String::new(),
                        }
                    };

                    let dur_ms = inicio.elapsed().as_secs_f64() * 1000.0;
                    let erro = response_env.kind == contracts::MessageKind::Error as i32;
                    let attrs = [
                        opentelemetry::KeyValue::new("method", method.clone()),
                        opentelemetry::KeyValue::new("error", erro.to_string()),
                    ];
                    h_dur_clone.record(dur_ms, &attrs);
                    c_total_clone.add(1, &attrs);

                    // SLOW LOG: emite alerta se a chamada passar do limiar configurado
                    let limiar = std::env::var("SMARTCORE_SLOW_REQUEST_MS")
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(500.0_f64)
                        * folga_do_metodo(&method);
                    if dur_ms > limiar {
                        tracing::warn!(
                            target: "slowlog",
                            method = %method,
                            dur_ms,
                            tenant_id = %response_env.tenant_id,
                            traceparent = %response_env.traceparent,
                            "requisicao lenta"
                        );
                    }

                    let resp_body = codec_clone.encode(&response_env).to_vec();
                    let resp_frame = Frame {
                        flags: if response_env.kind == contracts::MessageKind::Error as i32 {
                            crate::framing::flags::IS_ERROR
                        } else {
                            0
                        },
                        corr_id: frame.corr_id,
                        body: resp_body,
                    };

                    let _ = write_tx_clone.send(resp_frame).await;
                }
                Err(e) => {
                    tracing::error!("Erro de decodificacao de frame: {:?}", e);
                }
            }
        });
    }

    Ok(())
}

/// Sonda de liveness: disca o endpoint UMA vez, troca PING→PONG e desliga.
///
/// Deliberadamente não reaproveita o [`MuxClient`]: ele tenta reconectar seis
/// vezes com backoff, o que é o comportamento certo para uma chamada de negócio
/// e o errado para uma sonda — um healthcheck que insiste por 20 segundos
/// esconde exatamente a indisponibilidade que deveria denunciar.
///
/// Sonda o **caminho completo** (aceitar conexão, ler frame, responder), não só
/// a porta aberta: um processo com o loop de accept travado ainda deixa o
/// listener do SO aceitando conexões, e um teste de TCP puro passaria.
pub async fn sondar_endpoint(endpoint: &Endpoint, prazo: Duration) -> anyhow::Result<()> {
    let corr_id = uuid::Uuid::now_v7().as_u128();
    let ping = Frame {
        flags: crate::framing::flags::PING,
        corr_id,
        body: Vec::new(),
    };

    let troca = async {
        match endpoint {
            Endpoint::Uds(path) => {
                #[cfg(unix)]
                {
                    let mut stream = UnixStream::connect(path).await?;
                    trocar_ping(&mut stream, ping, corr_id).await
                }
                #[cfg(not(unix))]
                {
                    anyhow::bail!(
                        "Unix Domain Sockets nao sao suportados em Windows. Endpoint: {:?}",
                        path
                    );
                }
            }
            Endpoint::Tcp(addr) => {
                let mut stream = tokio::net::TcpStream::connect(addr.as_str()).await?;
                trocar_ping(&mut stream, ping, corr_id).await
            }
        }
    };

    match timeout(prazo, troca).await {
        Ok(resultado) => resultado,
        Err(_) => anyhow::bail!("sonda excedeu o prazo de {} ms", prazo.as_millis()),
    }
}

async fn trocar_ping<S>(stream: &mut S, ping: Frame, corr_id: u128) -> anyhow::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    write_frame(stream, &ping).await?;
    let resposta = read_frame(stream).await?;

    if resposta.flags & crate::framing::flags::PONG == 0 {
        anyhow::bail!(
            "resposta da sonda nao e um PONG (flags={:#010b})",
            resposta.flags
        );
    }
    // O corr_id casado descarta lixo de uma conexão reaproveitada ou resposta
    // fora de ordem — sem isso, qualquer frame recebido passaria por PONG.
    if resposta.corr_id != corr_id {
        anyhow::bail!("PONG com corr_id divergente do PING enviado");
    }
    Ok(())
}

/// Sonda um serviço pelo nome, lendo o endpoint das mesmas variáveis que o
/// próprio serviço usa para servir — assim a sonda nunca aponta para lugar
/// diferente do que o serviço abriu.
pub async fn sondar_servico(svc_name: &str, prazo: Duration) -> anyhow::Result<()> {
    let env_key = format!("SMARTCORE_{}_ENDPOINT", svc_name.to_uppercase());
    let endpoint_str = std::env::var(&env_key)
        .unwrap_or_else(|_| format!("unix:///var/run/smartcore/{}.sock", svc_name));
    let endpoint = Endpoint::parse(&endpoint_str)?;
    sondar_endpoint(&endpoint, prazo).await
}

/// Conecta a um microsserviço com base em suas variáveis de ambiente de endpoint e codec.
pub async fn conectar_cliente(svc_name: &str) -> anyhow::Result<MuxClient> {
    let env_key = format!("SMARTCORE_{}_ENDPOINT", svc_name.to_uppercase());
    let endpoint_str = std::env::var(&env_key)
        .unwrap_or_else(|_| format!("unix:///var/run/smartcore/{}.sock", svc_name));
    let endpoint = Endpoint::parse(&endpoint_str)?;

    let codec_key = format!("SMARTCORE_{}_CODEC", svc_name.to_uppercase());
    let codec_name = std::env::var(&codec_key).unwrap_or_else(|_| "flatbuffers".to_string());
    let codec: Box<dyn Codec> = match codec_name.as_str() {
        "grpc" => Box::new(crate::codec::GrpcCodec),
        _ => Box::new(crate::codec::FlatbuffersCodec),
    };

    // Cliente resiliente: estabelece a conexão inicial e passa a manter keepalive +
    // reconexão automática com backoff a cada `call`.
    MuxClient::conectar(endpoint, codec).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_metodo_que_passa_pela_internet_tem_folga_no_log_de_lentidao() {
        assert_eq!(folga_do_metodo("PutFile"), 6.0);
        assert_eq!(folga_do_metodo("ListarMidiasExpiradas"), 1.0);
    }

    #[test]
    fn parses_unix_domain_socket_endpoint_correctly() {
        // Arrange
        let endpoint_str = "unix:///var/run/test.sock";

        // Act
        let parsed = Endpoint::parse(endpoint_str);

        // Assert
        assert!(parsed.is_ok());
        match parsed.unwrap() {
            Endpoint::Uds(path) => {
                assert_eq!(path.to_str().unwrap(), "/var/run/test.sock");
            }
            _ => panic!("Esperava Endpoint::Uds"),
        }
    }

    #[test]
    fn parses_tcp_socket_endpoint_correctly() {
        // Arrange
        let endpoint_str = "tcp://127.0.0.1:8080";

        // Act
        let parsed = Endpoint::parse(endpoint_str);

        // Assert
        assert!(parsed.is_ok());
        match parsed.unwrap() {
            Endpoint::Tcp(addr) => {
                assert_eq!(addr, "127.0.0.1:8080");
            }
            _ => panic!("Esperava Endpoint::Tcp"),
        }
    }

    #[test]
    fn parses_tcp_endpoint_com_hostname() {
        // Arrange
        let endpoint_str = "tcp://data_postgres:9101";

        // Act
        let parsed = Endpoint::parse(endpoint_str);

        // Assert
        assert!(parsed.is_ok());
        match parsed.unwrap() {
            Endpoint::Tcp(addr) => {
                assert_eq!(addr, "data_postgres:9101");
            }
            _ => panic!("Esperava Endpoint::Tcp com hostname"),
        }
    }

    #[test]
    fn fails_to_parse_endpoint_with_invalid_protocol() {
        // Arrange
        let endpoint_str = "invalid://var/run/test.sock";

        // Act
        let parsed = Endpoint::parse(endpoint_str);

        // Assert
        assert!(parsed.is_err());
    }

    /// Sobe um servidor sem rota nenhuma numa porta livre. A sonda não chama
    /// método algum — ela vive na camada de frame —, então servidor vazio basta.
    async fn subir_servidor_de_teste(porta: u16) {
        let endpoint = Endpoint::parse(&format!("tcp://127.0.0.1:{porta}")).unwrap();
        let server = Server::new(endpoint, "flatbuffers");
        tokio::spawn(async move {
            let _ = server.run().await;
        });
        // Espaço para o listener ligar antes de a sonda discar.
        sleep(Duration::from_millis(150)).await;
    }

    #[tokio::test]
    async fn sonda_aprova_servidor_que_responde_pong() {
        let porta = 29401;
        subir_servidor_de_teste(porta).await;
        let endpoint = Endpoint::parse(&format!("tcp://127.0.0.1:{porta}")).unwrap();

        let resultado = sondar_endpoint(&endpoint, Duration::from_secs(2)).await;

        assert!(resultado.is_ok(), "erro: {:?}", resultado.err());
    }

    #[tokio::test]
    async fn sonda_reprova_porta_sem_ninguem_ouvindo() {
        // O caso base do healthcheck: serviço caiu, ninguém aceita a conexão.
        let endpoint = Endpoint::parse("tcp://127.0.0.1:29402").unwrap();

        let resultado = sondar_endpoint(&endpoint, Duration::from_secs(2)).await;

        assert!(resultado.is_err());
    }

    #[tokio::test]
    async fn sonda_reprova_porta_aberta_que_nao_responde() {
        // Este é o caso que motiva a sonda existir. Um listener do SO aceita a
        // conexão mesmo com a aplicação travada — um teste de TCP puro passaria
        // e o serviço continuaria marcado como saudável. Aqui o listener aceita
        // e nunca responde ao PING, e a sonda tem de reprovar pelo prazo.
        let listener = TcpListener::bind("127.0.0.1:29403").await.unwrap();
        tokio::spawn(async move {
            // Os sockets aceitos precisam ficar VIVOS: descartá-los fecharia a
            // conexão, e aí a sonda falharia por conexão perdida em vez de por
            // prazo — que é justamente o cenário que este teste distingue.
            let mut abertos = Vec::new();
            loop {
                if let Ok((stream, _)) = listener.accept().await {
                    abertos.push(stream);
                }
            }
        });
        sleep(Duration::from_millis(150)).await;
        let endpoint = Endpoint::parse("tcp://127.0.0.1:29403").unwrap();

        let resultado = sondar_endpoint(&endpoint, Duration::from_millis(400)).await;

        let erro = resultado
            .expect_err("porta muda deveria reprovar")
            .to_string();
        assert!(
            erro.contains("prazo"),
            "esperava erro de prazo, veio: {erro}"
        );
    }

    #[tokio::test]
    async fn sonda_por_nome_le_o_endpoint_do_mesmo_lugar_que_o_servico() {
        // A sonda tem de resolver o endereço pela MESMA variável que o serviço
        // usa para servir; apontar para outro lugar daria falso negativo.
        let porta = 29404;
        subir_servidor_de_teste(porta).await;
        std::env::set_var(
            "SMARTCORE_SERVICO_DE_TESTE_ENDPOINT",
            format!("tcp://127.0.0.1:{porta}"),
        );

        let resultado = sondar_servico("servico_de_teste", Duration::from_secs(2)).await;

        assert!(resultado.is_ok(), "erro: {:?}", resultado.err());
        std::env::remove_var("SMARTCORE_SERVICO_DE_TESTE_ENDPOINT");
    }

    #[test]
    fn esgotar_descritores_e_transitorio_e_o_resto_nao_e() {
        use std::io::{Error, ErrorKind};

        // EMFILE (24) e ENFILE (23): pressão de descritores, o laço de accept
        // pausa e segue. Foi o EMFILE que derrubou o data_postgres em
        // 2026-09-08 e começou uma interrupção de três dias.
        assert!(esgotou_descritores(&Error::from_raw_os_error(24)));
        assert!(esgotou_descritores(&Error::from_raw_os_error(23)));

        // Qualquer outra coisa continua fatal de propósito: um listener que
        // perdeu o socket ou um bind inválido não melhora com nova tentativa, e
        // mascarar isso viraria um servidor de pé que não aceita ninguém.
        // ECONNABORTED (103 no Linux) e EPERM (1): erros de accept que NÃO são
        // pressão de descritores.
        assert!(!esgotou_descritores(&Error::from_raw_os_error(103)));
        assert!(!esgotou_descritores(&Error::from_raw_os_error(1)));
        assert!(!esgotou_descritores(&Error::new(
            ErrorKind::InvalidInput,
            "sem código de OS"
        )));
    }

    fn envelope_lento() -> Envelope {
        Envelope {
            tenant_id: "tenant-teste".to_string(),
            schema_version: 1,
            message_id: "m-1".to_string(),
            causation_id: String::new(),
            traceparent: String::new(),
            occurred_at: 0,
            kind: contracts::MessageKind::Request as i32,
            method: "Lento".to_string(),
            payload: vec![],
            error: None,
            auth_user_id: 0,
            auth_scopes: vec![],
            auth_is_superuser: false,
            flow_permissions: vec![],
            user_agent: String::new(),
        }
    }

    /// Reproduz o incidente de 2026-11-16 em escala: o servidor responde, mas depois
    /// do prazo do cliente. Cinco prazos expirados abrem o disjuntor; o cliente segue
    /// aceitando chamadas (quem segura o trabalho é o consumidor do bus).
    #[tokio::test]
    async fn cinco_prazos_expirados_abrem_o_disjuntor_do_cliente() {
        let porta = 29405;
        let endpoint = Endpoint::parse(&format!("tcp://127.0.0.1:{porta}")).unwrap();
        let server = Server::new(endpoint, "flatbuffers").route("Lento", |env| {
            Box::pin(async move {
                sleep(Duration::from_millis(300)).await;
                env
            })
        });
        tokio::spawn(async move {
            let _ = server.run().await;
        });
        sleep(Duration::from_millis(150)).await;

        let disjuntor = Arc::new(crate::disjuntor::Disjuntor::novo(
            "teste_lento",
            crate::disjuntor::ConfigDisjuntor::default(),
        ));
        let endpoint = Endpoint::parse(&format!("tcp://127.0.0.1:{porta}")).unwrap();
        let cliente = MuxClient::conectar(endpoint, Box::new(crate::codec::FlatbuffersCodec))
            .await
            .unwrap()
            .com_disjuntor(disjuntor.clone());

        for n in 1..=5 {
            assert!(disjuntor.permite(), "aberto cedo demais, na falha {n}");
            let r = cliente
                .call(envelope_lento(), Duration::from_millis(50))
                .await;
            assert!(
                matches!(r, Err(TransportError::Timeout)),
                "esperava timeout: {r:?}"
            );
        }
        assert_eq!(disjuntor.estado(), crate::disjuntor::Estado::Aberto);

        let r = cliente.call(envelope_lento(), Duration::from_secs(2)).await;
        assert!(r.is_ok(), "o cliente não deve rejeitar chamadas: {r:?}");
        assert_eq!(disjuntor.estado(), crate::disjuntor::Estado::Aberto);
    }
}
