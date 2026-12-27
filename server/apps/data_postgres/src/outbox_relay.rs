//! Relay de Outbox: escuta notificações do banco via LISTEN/NOTIFY e publica
//! os eventos pendentes no Redis Streams para replicação assíncrona.
//!
//! Evento com `disponivel_em` no futuro (encaminhamento de mídia) espera a hora:
//! além do NOTIFY, um despertador drena a cada segundo. Ele também recupera
//! notificação perdida numa queda do listener.
//!
//! A lógica de drenagem depende da port [`OutboxStore`] (DIP): os acessos ao
//! datastore (busca de pendentes, marcação de publicados) e ao barramento ficam
//! no adapter [`PgOutboxStore`], tornando `drenar` testável com mock, sem banco.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::{postgres::PgListener, PgPool};
use std::time::Duration;
use uuid::Uuid;

/// Período do despertador que publica os eventos agendados.
const PERIODO_DESPERTADOR: Duration = Duration::from_secs(1);
/// Espera do despertador depois de uma falha, para não inundar o log com o
/// mesmo erro a cada segundo enquanto o banco estiver fora.
const ESPERA_APOS_FALHA: Duration = Duration::from_secs(10);

/// Evento pendente lido da tabela `outbox`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OutboxEvent {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub event_type: String,
    pub payload: Vec<u8>,
    pub traceparent: String,
    pub occurred_at: DateTime<Utc>,
}

/// Port de drenagem do outbox (abstração): isola o datastore e o barramento.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait OutboxStore: Send + Sync {
    /// Busca até `limit` eventos ainda não publicados e já na hora de sair, mais
    /// antigos primeiro. Eventos da mesma transação empatam em `occurred_at`: o
    /// horário agendado desempata, para um lote atrasado não sair embaralhado.
    async fn fetch_pending(&self, limit: i64) -> anyhow::Result<Vec<OutboxEvent>>;

    /// Publica um envelope de evento no barramento (Redis Streams).
    async fn publish_event(
        &self,
        envelope: &contracts::TenantEnvelope<serde_json::Value>,
    ) -> anyhow::Result<()>;

    /// Marca como publicados os eventos cujos ids são informados.
    async fn mark_published(&self, ids: &[Uuid]) -> anyhow::Result<()>;
}

/// Adapter Postgres+Redis da port de drenagem do outbox.
#[derive(Clone)]
pub struct PgOutboxStore {
    pool: PgPool,
    redis_conn: ConnectionManager,
}

impl PgOutboxStore {
    pub fn new(pool: PgPool, redis_conn: ConnectionManager) -> Self {
        Self { pool, redis_conn }
    }
}

#[async_trait]
impl OutboxStore for PgOutboxStore {
    async fn fetch_pending(&self, limit: i64) -> anyhow::Result<Vec<OutboxEvent>> {
        let rows = sqlx::query_as::<_, OutboxEvent>(
            r#"SELECT id, tenant_id, event_type, payload, traceparent, occurred_at
               FROM outbox
               WHERE published_at IS NULL
                 AND (disponivel_em IS NULL OR disponivel_em <= NOW())
               ORDER BY occurred_at ASC, disponivel_em ASC NULLS FIRST
               LIMIT $1"#,
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    async fn publish_event(
        &self,
        envelope: &contracts::TenantEnvelope<serde_json::Value>,
    ) -> anyhow::Result<()> {
        let mut conn = self.redis_conn.clone();
        transport::bus::publicar_evento(&mut conn, envelope)
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        Ok(())
    }

    async fn mark_published(&self, ids: &[Uuid]) -> anyhow::Result<()> {
        sqlx::query("UPDATE outbox SET published_at = NOW() WHERE id = ANY($1)")
            .bind(ids)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// Drena os eventos pendentes do outbox via port (testável com mock).
/// Publica cada evento no barramento e, ao final, marca os publicados. Em caso de
/// falha de publicação, interrompe o lote (os não publicados ficam para a próxima).
async fn drenar(store: &dyn OutboxStore) -> anyhow::Result<()> {
    let rows = store.fetch_pending(100).await?;
    if rows.is_empty() {
        return Ok(());
    }

    tracing::debug!("Drenando {} eventos do outbox.", rows.len());

    let mut publicados: Vec<Uuid> = Vec::with_capacity(rows.len());
    // Linhas com payload corrompido são marcadas como drenadas junto com as
    // publicadas. Antes eram apenas puladas (`continue`) e voltavam em toda
    // drenagem: como `fetch_pending` ordena por `occurred_at` e limita o lote,
    // 100 linhas corrompidas bastariam para ocupar o lote inteiro e travar
    // indefinidamente a publicação dos eventos válidos que vieram depois
    // (bloqueio de cabeça de fila). A linha permanece na tabela para perícia; o
    // ERROR abaixo é o registro de que ela nunca chegou ao barramento.
    let mut descartados: Vec<Uuid> = Vec::new();
    for row in rows {
        let payload_str = match String::from_utf8(row.payload) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(
                    "Payload do outbox id {} não é UTF-8 válido, descartado: {:?}",
                    row.id,
                    e
                );
                descartados.push(row.id);
                continue;
            }
        };

        let payload_json: serde_json::Value = match serde_json::from_str(&payload_str) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!(
                    "Payload do outbox id {} não é JSON válido, descartado: {:?}",
                    row.id,
                    e
                );
                descartados.push(row.id);
                continue;
            }
        };

        let envelope = contracts::TenantEnvelope {
            tenant_id: row.tenant_id,
            event_id: row.id, // ID da linha garante idempotência no barramento
            event_type: row.event_type.clone(),
            timestamp: row.occurred_at.with_timezone(&Utc),
            // Propaga o traceparent persistido no outbox, mantendo o trace distribuído
            // vivo no salto assíncrono persistência → relay → barramento.
            traceparent: row.traceparent.clone(),
            payload: payload_json,
        };

        match store.publish_event(&envelope).await {
            Ok(_) => publicados.push(row.id),
            Err(e) => {
                tracing::error!(
                    "Falha ao publicar evento do outbox {} no Redis: {:?}",
                    row.id,
                    e
                );
                break;
            }
        }
    }

    // Descartados vão no mesmo UPDATE: sair da fila é justamente o objetivo.
    publicados.extend(descartados);
    if !publicados.is_empty() {
        store.mark_published(&publicados).await?;
    }

    Ok(())
}

/// Drena segurando a trava, para que duas drenagens nunca leiam os mesmos eventos.
async fn drenar_exclusivo(
    trava: &tokio::sync::Mutex<()>,
    store: &dyn OutboxStore,
) -> anyhow::Result<()> {
    let _exclusiva = trava.lock().await;
    drenar(store).await
}

/// Relay que consome a tabela `outbox` do Postgres e envia para o Redis Streams.
pub struct OutboxRelay {
    pool: PgPool,
    store: PgOutboxStore,
    /// Uma drenagem por vez: o NOTIFY e o despertador leem a mesma fila, e duas
    /// leituras simultâneas publicariam o mesmo evento duas vezes.
    drenagem: tokio::sync::Mutex<()>,
}

impl OutboxRelay {
    /// Cria uma nova instância do OutboxRelay.
    ///
    /// `pool` só escuta o canal (prende uma conexão). `pool_global` lê e marca a
    /// fila, que é de todos os tenants: a `outbox` tem RLS com `FORCE`, e com a
    /// role de runtime a drenagem veria zero linhas, sem erro nenhum — nenhuma
    /// mensagem chegaria ao barramento.
    pub fn new(pool: PgPool, pool_global: PgPool, redis_conn: ConnectionManager) -> Self {
        let store = PgOutboxStore::new(pool_global, redis_conn);
        Self {
            pool,
            store,
            drenagem: tokio::sync::Mutex::new(()),
        }
    }

    async fn drenar_com_trava(&self) -> anyhow::Result<()> {
        drenar_exclusivo(&self.drenagem, &self.store).await
    }

    /// Executa o listener e o despertador juntos; a falha de qualquer um encerra
    /// o relay, e o supervisor sobe os dois de novo.
    pub async fn run(&self) -> anyhow::Result<()> {
        tokio::try_join!(self.escutar(), self.despertar())?;
        Ok(())
    }

    /// Publica os eventos agendados cuja hora chegou.
    async fn despertar(&self) -> anyhow::Result<()> {
        let mut relogio = tokio::time::interval(PERIODO_DESPERTADOR);
        relogio.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            relogio.tick().await;
            if let Err(e) = self.drenar_com_trava().await {
                tracing::error!("Erro ao drenar outbox pelo despertador: {:?}", e);
                tokio::time::sleep(ESPERA_APOS_FALHA).await;
            }
        }
    }

    /// Drena a cada notificação do banco.
    async fn escutar(&self) -> anyhow::Result<()> {
        let mut listener = PgListener::connect_with(&self.pool).await?;
        listener.listen("outbox_new").await?;

        tracing::info!("Outbox Relay iniciado e escutando canal 'outbox_new' no Postgres.");

        // Drenagem inicial ao subir para processar pendências anteriores
        if let Err(e) = self.drenar_com_trava().await {
            tracing::error!("Erro na drenagem inicial do outbox: {:?}", e);
        }

        loop {
            match listener.recv().await {
                Ok(_) => {
                    if let Err(e) = self.drenar_com_trava().await {
                        tracing::error!("Erro ao drenar outbox após notificação: {:?}", e);
                    }
                }
                Err(e) => {
                    tracing::error!(
                        "Erro na conexão do PgListener: {:?}. Tentando reconectar...",
                        e
                    );
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    if let Ok(mut new_listener) = PgListener::connect_with(&self.pool).await {
                        if new_listener.listen("outbox_new").await.is_ok() {
                            listener = new_listener;
                            tracing::info!("PgListener reconectado com sucesso.");
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    /// Teste UNITÁRIO da drenagem: sem banco/Redis, via `MockOutboxStore`.
    /// Verifica que os eventos pendentes são publicados e marcados como publicados.
    #[tokio::test]
    async fn drenar_publishes_and_marks_pending_events() {
        // Arrange: um evento pendente; publish OK; espera-se mark_published com o id.
        let event_id = Uuid::now_v7();
        let mut store = MockOutboxStore::new();
        store.expect_fetch_pending().times(1).returning(move |_| {
            Ok(vec![OutboxEvent {
                id: event_id,
                tenant_id: Uuid::nil(),
                event_type: "outbox.test".to_string(),
                payload: serde_json::to_vec(&serde_json::json!({ "teste": "outbox" })).unwrap(),
                traceparent: "00-trace-1-span-1-01".to_string(),
                occurred_at: Utc::now(),
            }])
        });
        store.expect_publish_event().times(1).returning(|_| Ok(()));
        store
            .expect_mark_published()
            .withf(move |ids| ids == [event_id])
            .times(1)
            .returning(|_| Ok(()));

        // Act
        let res = drenar(&store).await;

        // Assert
        assert!(res.is_ok(), "drenar falhou: {:?}", res.err());
    }

    /// Payload corrompido não vai ao barramento, MAS sai da fila: se ficasse
    /// pendente, voltaria em toda drenagem e — no limite do lote — impediria os
    /// eventos válidos seguintes de serem publicados.
    #[tokio::test]
    async fn drenar_descarta_payload_invalido_e_o_tira_da_fila() {
        // Arrange: payload inválido (não-JSON) → nenhum publish, mas mark do id.
        let id_corrompido = Uuid::now_v7();
        let mut store = MockOutboxStore::new();
        store.expect_fetch_pending().times(1).returning(move |_| {
            Ok(vec![OutboxEvent {
                id: id_corrompido,
                tenant_id: Uuid::nil(),
                event_type: "outbox.test".to_string(),
                payload: b"\xff\xfe-nao-json".to_vec(),
                traceparent: "00-t-s-01".to_string(),
                occurred_at: Utc::now(),
            }])
        });
        store.expect_publish_event().never();
        store
            .expect_mark_published()
            .withf(move |ids| ids == [id_corrompido])
            .times(1)
            .returning(|_| Ok(()));

        // Act
        let res = drenar(&store).await;

        // Assert
        assert!(res.is_ok());
    }

    /// Um payload corrompido no meio do lote não impede a publicação dos válidos,
    /// e os dois saem da fila na mesma marcação.
    #[tokio::test]
    async fn drenar_publica_validos_mesmo_com_corrompido_no_lote() {
        // Arrange
        let id_ruim = Uuid::now_v7();
        let id_bom = Uuid::now_v7();
        let mut store = MockOutboxStore::new();
        store.expect_fetch_pending().times(1).returning(move |_| {
            Ok(vec![
                OutboxEvent {
                    id: id_ruim,
                    tenant_id: Uuid::nil(),
                    event_type: "outbox.test".to_string(),
                    payload: b"{nao-json".to_vec(),
                    traceparent: "00-t-s-01".to_string(),
                    occurred_at: Utc::now(),
                },
                OutboxEvent {
                    id: id_bom,
                    tenant_id: Uuid::nil(),
                    event_type: "message.persisted".to_string(),
                    payload: serde_json::to_vec(&serde_json::json!({ "ok": true })).unwrap(),
                    traceparent: "00-t-s-01".to_string(),
                    occurred_at: Utc::now(),
                },
            ])
        });
        store.expect_publish_event().times(1).returning(|_| Ok(()));
        store
            .expect_mark_published()
            .withf(move |ids| ids.contains(&id_bom) && ids.contains(&id_ruim))
            .times(1)
            .returning(|_| Ok(()));

        // Act
        let res = drenar(&store).await;

        // Assert
        assert!(res.is_ok());
    }

    /// Fila em memória com a mesma semântica do banco: o evento sai de "pendente"
    /// só ao ser marcado. A pausa na publicação abre a janela da corrida.
    #[derive(Default)]
    struct FilaLenta {
        pendentes: std::sync::Mutex<Vec<OutboxEvent>>,
        publicados: std::sync::Mutex<Vec<Uuid>>,
    }

    #[async_trait]
    impl OutboxStore for FilaLenta {
        async fn fetch_pending(&self, _limit: i64) -> anyhow::Result<Vec<OutboxEvent>> {
            Ok(self.pendentes.lock().unwrap().clone())
        }
        async fn publish_event(
            &self,
            envelope: &contracts::TenantEnvelope<serde_json::Value>,
        ) -> anyhow::Result<()> {
            tokio::time::sleep(Duration::from_millis(20)).await;
            self.publicados.lock().unwrap().push(envelope.event_id);
            Ok(())
        }
        async fn mark_published(&self, ids: &[Uuid]) -> anyhow::Result<()> {
            self.pendentes
                .lock()
                .unwrap()
                .retain(|e| !ids.contains(&e.id));
            Ok(())
        }
    }

    #[tokio::test]
    async fn duas_drenagens_simultaneas_nao_publicam_em_dobro() {
        let id = Uuid::now_v7();
        let fila = FilaLenta::default();
        fila.pendentes.lock().unwrap().push(OutboxEvent {
            id,
            tenant_id: Uuid::nil(),
            event_type: "message.persisted".to_string(),
            payload: b"{}".to_vec(),
            traceparent: String::new(),
            occurred_at: Utc::now(),
        });
        let trava = tokio::sync::Mutex::new(());

        let (a, b) = tokio::join!(
            drenar_exclusivo(&trava, &fila),
            drenar_exclusivo(&trava, &fila)
        );

        assert!(a.is_ok() && b.is_ok());
        assert_eq!(*fila.publicados.lock().unwrap(), vec![id]);
    }

    /// Contra o banco: o evento agendado para o futuro não aparece para o relay,
    /// o que já chegou na hora e o sem agendamento aparecem.
    #[tokio::test]
    async fn evento_agendado_so_fica_pendente_na_hora() {
        test_support::ensure_tunnel();
        let pool = PgPool::connect(
            &std::env::var("DATABASE_ADMIN_URL").expect("DATABASE_ADMIN_URL ausente"),
        )
        .await
        .expect("banco de teste");
        infrastructure_postgres::inicializar_banco_dados(&pool)
            .await
            .expect("migrations");
        let bus_url = std::env::var("REDIS_BUS_URL")
            .or_else(|_| std::env::var("REDIS_URL"))
            .expect("REDIS_BUS_URL ausente");
        let redis = ConnectionManager::new(redis::Client::open(bus_url).expect("cliente redis"))
            .await
            .expect("redis de teste");

        sqlx::query(
            "INSERT INTO auth_user (id, username, email, is_active, is_staff, is_superuser) \
             VALUES (1, 'test_admin', 'test@test.com', true, false, false) \
             ON CONFLICT (id) DO NOTHING",
        )
        .execute(&pool)
        .await
        .expect("dono do tenant");
        let tenant_id: Uuid = sqlx::query_scalar(
            "INSERT INTO tenants_tenant (name, slug, api_key, owner_id) \
             VALUES ('Relay', $1, $1, 1) RETURNING id",
        )
        .bind(format!("relay-{}", Uuid::new_v4()))
        .fetch_one(&pool)
        .await
        .expect("tenant");
        let mut ids = Vec::new();
        for atraso in [None, Some(-1.0_f64), Some(60.0)] {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO outbox (tenant_id, event_type, payload, disponivel_em) \
                 VALUES ($1, 'relay.teste', '{}'::bytea, NOW() + make_interval(secs => $2)) \
                 RETURNING id",
            )
            .bind(tenant_id)
            .bind(atraso)
            .fetch_one(&pool)
            .await
            .expect("evento");
            ids.push(id);
        }

        let pendentes: Vec<Uuid> = PgOutboxStore::new(pool.clone(), redis)
            .fetch_pending(100_000)
            .await
            .expect("pendentes")
            .into_iter()
            .filter(|e| e.tenant_id == tenant_id)
            .map(|e| e.id)
            .collect();

        sqlx::query("DELETE FROM tenants_tenant WHERE id = $1")
            .bind(tenant_id)
            .execute(&pool)
            .await
            .expect("limpeza");
        assert_eq!(pendentes.len(), 2);
        assert!(pendentes.contains(&ids[0]) && pendentes.contains(&ids[1]));
    }
}
