use contracts::grpc::queries::AtendimentoEvent;
use futures_util::StreamExt;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, Mutex};
use uuid::Uuid;

/// Primeiro evento de todo `StreamAtendimentos`: confirma ao cliente que a
/// assinatura está de pé. Sem ele, num tenant sem movimento a tela ficava em
/// "Conectando…" até o primeiro evento de negócio — que podia nunca chegar.
pub const EVENTO_CONECTADO: &str = "stream.conectado";

/// Batimento periódico do stream. Mantém a conexão com tráfego (proxy e NAT
/// derrubam conexão ociosa) e faz o servidor perceber cliente que já saiu.
pub const EVENTO_PING: &str = "stream.ping";

/// Intervalo do [`EVENTO_PING`]. Abaixo dos 60 s de ociosidade que proxies e
/// NAT costumam tolerar; o cliente considera o stream morto após 3 intervalos
/// sem batimento.
pub const INTERVALO_PING: Duration = Duration::from_secs(25);

/// Evento de controle do stream (não é de negócio): leva o intervalo do
/// batimento para o cliente armar o vigia de silêncio.
pub fn evento_de_controle(tipo: &str, tenant_id: Uuid, intervalo: Duration) -> AtendimentoEvent {
    AtendimentoEvent {
        event_type: tipo.to_string(),
        tenant_id: tenant_id.to_string(),
        payload: serde_json::json!({ "intervalo_s": intervalo.as_secs() }).to_string(),
    }
}

/// Encaminha os eventos do tenant para um assinante do `StreamAtendimentos`.
///
/// Abre com [`EVENTO_CONECTADO`], intercala [`EVENTO_PING`] a cada
/// `intervalo_ping` e termina assim que o cliente fecha o stream. Antes o laço
/// só notava a saída do cliente quando chegava o próximo evento de negócio: num
/// tenant parado, a tarefa e o receiver do broadcast ficavam vivos à toa.
pub async fn encaminhar_eventos(
    mut origem: broadcast::Receiver<AtendimentoEvent>,
    destino: mpsc::Sender<Result<AtendimentoEvent, tonic::Status>>,
    tenant_id: Uuid,
    intervalo_ping: Duration,
) {
    let conectado = evento_de_controle(EVENTO_CONECTADO, tenant_id, intervalo_ping);
    if destino.send(Ok(conectado)).await.is_err() {
        return;
    }

    // O primeiro batimento vem um intervalo depois da confirmação, não junto.
    let mut ping =
        tokio::time::interval_at(tokio::time::Instant::now() + intervalo_ping, intervalo_ping);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = destino.closed() => break,
            _ = ping.tick() => {
                let batimento = evento_de_controle(EVENTO_PING, tenant_id, intervalo_ping);
                if destino.send(Ok(batimento)).await.is_err() {
                    break;
                }
            }
            recebido = origem.recv() => match recebido {
                Ok(ev) => {
                    if destino.send(Ok(ev)).await.is_err() {
                        break;
                    }
                }
                // P1.1-B — Lagged não derruba o stream: avisa o cliente para
                // recarregar uma vez em vez de encerrar a conexão.
                Err(broadcast::error::RecvError::Lagged(perdidos)) => {
                    tracing::warn!(
                        tenant_id = %tenant_id,
                        perdidos = perdidos,
                        "stream realtime defasado"
                    );
                    let aviso = AtendimentoEvent {
                        event_type: "stream.defasado".into(),
                        tenant_id: tenant_id.to_string(),
                        payload: serde_json::json!({ "perdidos": perdidos }).to_string(),
                    };
                    if destino.send(Ok(aviso)).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
}

#[derive(Clone)]
pub struct RealtimeManager {
    redis_client: redis::Client,
    tenants: Arc<Mutex<HashMap<Uuid, broadcast::Sender<AtendimentoEvent>>>>,
}

impl RealtimeManager {
    pub fn new(redis_url: &str) -> anyhow::Result<Self> {
        let redis_client = redis::Client::open(redis_url)?;
        Ok(Self {
            redis_client,
            tenants: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub async fn obter_stream(
        &self,
        tenant_id: Uuid,
    ) -> Result<broadcast::Receiver<AtendimentoEvent>, tonic::Status> {
        let mut map = self.tenants.lock().await;

        if let Some(sender) = map.get(&tenant_id) {
            return Ok(sender.subscribe());
        }

        // Criar canal de broadcast
        let (tx, rx) = broadcast::channel(100);
        map.insert(tenant_id, tx.clone());

        // Iniciar subscriber em background
        let tenants_clone = self.tenants.clone();
        let client = self.redis_client.clone();
        tokio::spawn(async move {
            tracing::info!(tenant_id = %tenant_id, "Iniciando Redis Pub/Sub para tenant");
            // Antes, falha ao conectar (Redis fora) saía sem tirar o canal do
            // mapa: os streams seguintes reaproveitavam um canal sem fonte e,
            // com o batimento, pareciam conectados sem receber nada. Agora o
            // subscriber tenta de novo enquanto houver assinante e, ao voltar,
            // avisa `stream.defasado` (o que foi publicado na queda se perdeu).
            let mut houve_falha = false;
            let mut espera = INTERVALO_MIN_RETRY;
            loop {
                let resultado = rodar_subscriber(&client, tenant_id, &tx, houve_falha).await;
                if let Err(e) = &resultado {
                    tracing::error!(tenant_id = %tenant_id, "Erro no Redis Pub/Sub subscriber: {:?}", e);
                    houve_falha = true;
                }
                // Sob a trava do mapa: um `obter_stream` concorrente ou já
                // pegou este canal (e o subscriber continua) ou vai criar outro.
                if remover_canal_se_ocioso(&tenants_clone, tenant_id, &tx).await {
                    break;
                }
                match resultado {
                    Ok(()) => espera = INTERVALO_MIN_RETRY,
                    Err(_) => {
                        tokio::time::sleep(espera).await;
                        espera = (espera * 2).min(INTERVALO_MAX_RETRY);
                    }
                }
            }
        });

        Ok(rx)
    }
}

/// Espera entre tentativas de reassinar o Redis (dobra a cada falha).
const INTERVALO_MIN_RETRY: Duration = Duration::from_secs(1);
const INTERVALO_MAX_RETRY: Duration = Duration::from_secs(30);

/// De quanto em quanto tempo o subscriber confere se ainda há assinante num
/// tenant sem movimento (antes só conferia quando chegava mensagem).
const INTERVALO_CONFERE_ASSINANTES: Duration = Duration::from_secs(30);

/// Tira o canal do tenant do mapa se ninguém mais o assina. A conferência é
/// feita sob a trava do mapa, a mesma do `obter_stream`, então não há corrida
/// com um assinante novo. Devolve `true` quando o subscriber deve parar.
async fn remover_canal_se_ocioso(
    tenants: &Mutex<HashMap<Uuid, broadcast::Sender<AtendimentoEvent>>>,
    tenant_id: Uuid,
    sender: &broadcast::Sender<AtendimentoEvent>,
) -> bool {
    let mut map = tenants.lock().await;
    if sender.receiver_count() > 0 {
        return false;
    }
    // Um canal recriado depois não é deste subscriber.
    if map
        .get(&tenant_id)
        .is_some_and(|atual| atual.same_channel(sender))
    {
        map.remove(&tenant_id);
    }
    true
}

/// Assina `tenant:<id>:events` e repassa ao broadcast. `Ok(())` quando não há
/// mais assinante; `Err` quando a conexão com o Redis falha ou cai.
#[allow(deprecated)]
async fn rodar_subscriber(
    client: &redis::Client,
    tenant_id: Uuid,
    tx: &broadcast::Sender<AtendimentoEvent>,
    avisar_defasagem: bool,
) -> anyhow::Result<()> {
    let con = client.get_async_connection().await?;
    let mut pubsub = con.into_pubsub();
    let channel = format!("tenant:{}:events", tenant_id);
    pubsub.subscribe(&channel).await?;

    if avisar_defasagem {
        // Os clientes seguiram recebendo batimento durante a queda e não têm
        // como saber que perderam eventos: recarregam uma vez.
        tracing::info!(tenant_id = %tenant_id, "Redis Pub/Sub reassinado após falha");
        let _ = tx.send(AtendimentoEvent {
            event_type: "stream.defasado".into(),
            tenant_id: tenant_id.to_string(),
            payload: serde_json::json!({ "motivo": "redis_reconectado" }).to_string(),
        });
    }

    let mut confere = tokio::time::interval(INTERVALO_CONFERE_ASSINANTES);
    confere.tick().await;
    let mut stream = pubsub.on_message();
    loop {
        let msg = tokio::select! {
            msg = stream.next() => match msg {
                Some(m) => m,
                None => anyhow::bail!("Pub/Sub do Redis encerrado"),
            },
            _ = confere.tick() => {
                if tx.receiver_count() == 0 {
                    tracing::info!(tenant_id = %tenant_id, "Nenhum receiver gRPC ativo para tenant, encerrando subscriber");
                    return Ok(());
                }
                continue;
            }
        };

        // Se não houver mais receivers ativos no broadcast, podemos parar o loop
        if tx.receiver_count() == 0 {
            tracing::info!(tenant_id = %tenant_id, "Nenhum receiver gRPC ativo para tenant, encerrando subscriber");
            return Ok(());
        }

        let payload_str: String = match msg.get_payload() {
            Ok(p) => p,
            Err(e) => {
                tracing::error!("Falha ao ler payload do Pub/Sub: {:?}", e);
                continue;
            }
        };

        // Parse do JSON para extrair event_type, tenant_id e payload
        let val: serde_json::Value = match serde_json::from_str(&payload_str) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let event_type = val
            .get("event_type")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let t_id = val
            .get("tenant_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let payload = val
            .get("payload")
            .map(|v| v.to_string())
            .unwrap_or_default();

        let event = AtendimentoEvent {
            event_type,
            tenant_id: t_id,
            payload,
        };

        let _ = tx.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper de arranjo: monta um evento de atendimento simples para asserções.
    fn evento(tipo: &str) -> AtendimentoEvent {
        AtendimentoEvent {
            event_type: tipo.to_string(),
            tenant_id: "t".to_string(),
            payload: "{}".to_string(),
        }
    }

    #[test]
    fn new_with_valid_redis_url_succeeds() {
        // O construtor só faz `Client::open` (não conecta), então uma URL válida basta.
        assert!(RealtimeManager::new("redis://127.0.0.1:6379").is_ok());
    }

    #[test]
    fn new_with_invalid_url_returns_error() {
        // Esquema não-redis é rejeitado já no parsing do ConnectionInfo.
        assert!(RealtimeManager::new("http://invalid-scheme").is_err());
    }

    #[tokio::test]
    async fn obter_stream_reuses_broadcast_channel_for_same_tenant() {
        // Arrange
        let manager = RealtimeManager::new("redis://127.0.0.1:6379").expect("client");
        let tenant = Uuid::now_v7();

        // Act — duas assinaturas do mesmo tenant
        let mut rx1 = manager.obter_stream(tenant).await.expect("stream 1");
        let mut rx2 = manager.obter_stream(tenant).await.expect("stream 2");

        // Assert — há um único sender no mapa e ambos os receivers o compartilham
        let evt = evento("atendimento_criado");
        {
            let map = manager.tenants.lock().await;
            assert_eq!(map.len(), 1, "mesmo tenant não deve duplicar o canal");
            let sender = map.get(&tenant).expect("sender do tenant");
            let entregues = sender.send(evt.clone()).expect("send");
            // rx1, rx2 (o subscriber em background não é receiver do broadcast).
            assert_eq!(entregues, 2);
        }

        assert_eq!(rx1.recv().await.expect("rx1"), evt);
        assert_eq!(rx2.recv().await.expect("rx2"), evt);
    }

    #[tokio::test]
    async fn obter_stream_isolates_channels_between_tenants() {
        // Arrange
        let manager = RealtimeManager::new("redis://127.0.0.1:6379").expect("client");
        let tenant_a = Uuid::now_v7();
        let tenant_b = Uuid::now_v7();

        // Act
        let mut rx_a = manager.obter_stream(tenant_a).await.expect("stream a");
        let mut rx_b = manager.obter_stream(tenant_b).await.expect("stream b");

        let evt = evento("apenas_para_a");
        {
            let map = manager.tenants.lock().await;
            assert_eq!(map.len(), 2, "tenants distintos têm canais isolados");
            map.get(&tenant_a)
                .expect("sender a")
                .send(evt.clone())
                .expect("send a");
        }

        // Assert — o evento chega em A, mas B não enxerga nada
        assert_eq!(rx_a.recv().await.expect("rx_a"), evt);
        assert!(matches!(
            rx_b.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ));
    }

    #[tokio::test]
    async fn obter_stream_lagged_receiver_reports_lag() {
        // Arrange — canal de broadcast tem capacidade 100; estourá-la produz Lagged.
        let manager = RealtimeManager::new("redis://127.0.0.1:6379").expect("client");
        let tenant = Uuid::now_v7();
        let mut rx = manager.obter_stream(tenant).await.expect("stream");

        // Act — envia mais eventos do que a capacidade sem consumir
        {
            let map = manager.tenants.lock().await;
            let sender = map.get(&tenant).expect("sender");
            for i in 0..150 {
                let _ = sender.send(evento(&format!("e{i}")));
            }
        }

        // Assert — o primeiro recv sinaliza perda (Lagged), não silencia mensagens.
        assert!(matches!(
            rx.try_recv(),
            Err(broadcast::error::TryRecvError::Lagged(_))
        ));
    }

    #[tokio::test]
    async fn remover_canal_se_ocioso_so_tira_canal_sem_assinante() {
        // Arrange
        let tenants = Mutex::new(HashMap::new());
        let tenant = Uuid::now_v7();
        let (tx, rx) = broadcast::channel::<AtendimentoEvent>(10);
        tenants.lock().await.insert(tenant, tx.clone());

        // Act + Assert — com assinante, o subscriber continua e o canal fica
        assert!(!remover_canal_se_ocioso(&tenants, tenant, &tx).await);
        assert!(tenants.lock().await.contains_key(&tenant));

        // ...sem assinante, para e o canal sai do mapa
        drop(rx);
        assert!(remover_canal_se_ocioso(&tenants, tenant, &tx).await);
        assert!(!tenants.lock().await.contains_key(&tenant));
    }

    #[tokio::test]
    async fn remover_canal_se_ocioso_nao_tira_canal_recriado() {
        // Arrange — o mapa já aponta para um canal novo do mesmo tenant
        let tenants = Mutex::new(HashMap::new());
        let tenant = Uuid::now_v7();
        let (antigo, _) = broadcast::channel::<AtendimentoEvent>(10);
        let (novo, _rx_novo) = broadcast::channel::<AtendimentoEvent>(10);
        tenants.lock().await.insert(tenant, novo);

        // Act
        let parar = remover_canal_se_ocioso(&tenants, tenant, &antigo).await;

        // Assert — o subscriber antigo para, mas o canal novo continua
        assert!(parar);
        assert!(tenants.lock().await.contains_key(&tenant));
    }

    /// Recebe o próximo evento encaminhado, com teto para o teste não travar.
    async fn proximo(
        rx: &mut mpsc::Receiver<Result<AtendimentoEvent, tonic::Status>>,
    ) -> AtendimentoEvent {
        tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("evento dentro do prazo")
            .expect("canal aberto")
            .expect("evento sem erro")
    }

    #[tokio::test]
    async fn encaminhar_eventos_abre_com_confirmacao_antes_de_qualquer_negocio() {
        // Arrange — tenant sem movimento nenhum
        let (_origem_tx, origem_rx) = broadcast::channel::<AtendimentoEvent>(10);
        let (tx, mut rx) = mpsc::channel(10);
        let tenant = Uuid::now_v7();

        // Act
        tokio::spawn(encaminhar_eventos(
            origem_rx,
            tx,
            tenant,
            Duration::from_secs(60),
        ));

        // Assert — a confirmação chega sem depender de evento de negócio
        let primeiro = proximo(&mut rx).await;
        assert_eq!(primeiro.event_type, EVENTO_CONECTADO);
        assert_eq!(primeiro.tenant_id, tenant.to_string());
        let payload: serde_json::Value = serde_json::from_str(&primeiro.payload).expect("json");
        assert_eq!(payload["intervalo_s"], 60);
    }

    #[tokio::test]
    async fn encaminhar_eventos_bate_ping_e_repassa_negocio() {
        // Arrange
        let (origem_tx, origem_rx) = broadcast::channel::<AtendimentoEvent>(10);
        let (tx, mut rx) = mpsc::channel(10);
        let tenant = Uuid::now_v7();
        tokio::spawn(encaminhar_eventos(
            origem_rx,
            tx,
            tenant,
            Duration::from_millis(50),
        ));
        assert_eq!(proximo(&mut rx).await.event_type, EVENTO_CONECTADO);

        // Act + Assert — sem movimento, o batimento chega sozinho
        assert_eq!(proximo(&mut rx).await.event_type, EVENTO_PING);

        // ...e o evento de negócio continua passando como antes
        origem_tx.send(evento("mensagem.recebida")).expect("send");
        // (algum batimento pode chegar antes dele; batimento é o único extra aceito)
        let mut ev = proximo(&mut rx).await;
        while ev.event_type == EVENTO_PING {
            ev = proximo(&mut rx).await;
        }
        assert_eq!(ev.event_type, "mensagem.recebida");
    }

    #[tokio::test]
    async fn encaminhar_eventos_termina_quando_o_cliente_fecha_mesmo_sem_eventos() {
        // Arrange — intervalo longo: só o fechamento pode encerrar a tarefa
        let (origem_tx, origem_rx) = broadcast::channel::<AtendimentoEvent>(10);
        let (tx, mut rx) = mpsc::channel(10);
        let tarefa = tokio::spawn(encaminhar_eventos(
            origem_rx,
            tx,
            Uuid::now_v7(),
            Duration::from_secs(3600),
        ));
        assert_eq!(proximo(&mut rx).await.event_type, EVENTO_CONECTADO);

        // Act — o cliente vai embora (o tonic solta o ReceiverStream)
        drop(rx);

        // Assert — a tarefa acaba e solta o receiver do broadcast
        tokio::time::timeout(Duration::from_secs(2), tarefa)
            .await
            .expect("tarefa encerrada sem esperar evento")
            .expect("sem panic");
        assert_eq!(origem_tx.receiver_count(), 0);
    }

    #[tokio::test]
    async fn encaminhar_eventos_defasado_avisa_e_segue() {
        // Arrange — capacidade 1 e destino ainda sem leitura: o broadcast estoura
        let (origem_tx, origem_rx) = broadcast::channel::<AtendimentoEvent>(1);
        let (tx, mut rx) = mpsc::channel(10);
        for i in 0..3 {
            let _ = origem_tx.send(evento(&format!("e{i}")));
        }

        // Act
        tokio::spawn(encaminhar_eventos(
            origem_rx,
            tx,
            Uuid::now_v7(),
            Duration::from_secs(3600),
        ));

        // Assert — confirmação, aviso de perda e o evento que sobrou
        assert_eq!(proximo(&mut rx).await.event_type, EVENTO_CONECTADO);
        assert_eq!(proximo(&mut rx).await.event_type, "stream.defasado");
        assert_eq!(proximo(&mut rx).await.event_type, "e2");
    }
}
