use crate::common::TEST_MUTEX;
use application::auth::login::AuthDeps;
use application::auth::refresh::refresh;
use contracts::{Envelope, ErrorEnvelope, MessageKind};
use error_core::AppError;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use transport::runtime::{Endpoint, Server};
use uuid::Uuid;

/// O que uma rota falsa responde: um corpo de sucesso ou um erro `(código, mensagem)`.
type Resposta = Result<serde_json::Value, (&'static str, &'static str)>;

/// Serviços de dados falsos, com o registro das RPCs na ordem em que chegaram.
///
/// A ordem é o que estes testes protegem: o token só pode ser gasto
/// (`ValidateAndRotate`) depois de o usuário ser confirmado e o token novo, guardado.
struct Cenario {
    deps: AuthDeps,
    chamadas: Arc<Mutex<Vec<String>>>,
    servidores: Vec<tokio::task::JoinHandle<()>>,
}

impl Cenario {
    async fn montar(
        porta: u16,
        identidade: Resposta,
        inspecao: Resposta,
        gravacao: Resposta,
        rotacao: Resposta,
    ) -> Self {
        let _ =
            application::jwt::inicializar_chaves("segredo_de_teste_de_pelo_menos_32_bytes_longo");
        let pg_addr = format!("tcp://127.0.0.1:{porta}");
        let redis_addr = format!("tcp://127.0.0.1:{}", porta + 1);
        std::env::set_var("SMARTCORE_DATA_POSTGRES_ENDPOINT", &pg_addr);
        std::env::set_var("SMARTCORE_DATA_REDIS_ENDPOINT", &redis_addr);

        let chamadas = Arc::new(Mutex::new(Vec::new()));
        let pg = com_rota(
            Server::new(Endpoint::parse(&pg_addr).unwrap(), "flatbuffers"),
            "GetUserIdentity",
            identidade,
            &chamadas,
        );
        let mut redis = Server::new(Endpoint::parse(&redis_addr).unwrap(), "flatbuffers");
        for (metodo, resposta) in [
            ("InspectRefreshToken", inspecao),
            ("StoreRefreshToken", gravacao),
            ("ValidateAndRotate", rotacao),
        ] {
            redis = com_rota(redis, metodo, resposta, &chamadas);
        }
        let servidores = vec![
            tokio::spawn(async move { pg.run().await.unwrap() }),
            tokio::spawn(async move { redis.run().await.unwrap() }),
        ];
        tokio::time::sleep(Duration::from_millis(200)).await;

        let deps = AuthDeps {
            pg: transport::conectar_cliente("data_postgres").await.unwrap(),
            redis: transport::conectar_cliente("data_redis").await.unwrap(),
            access_ttl_s: 900,
            refresh_ttl_s: 604800,
            login_rate_max: 5,
            login_rate_window_s: 60,
            storage: None,
        };
        Self {
            deps,
            chamadas,
            servidores,
        }
    }

    async fn renovar(&self) -> Result<serde_json::Value, AppError> {
        refresh(&self.deps, "00-trace-refresh-span-01", "meu_refresh_token").await
    }

    fn chamadas(&self) -> Vec<String> {
        self.chamadas.lock().unwrap().clone()
    }
}

impl Drop for Cenario {
    fn drop(&mut self) {
        for servidor in &self.servidores {
            servidor.abort();
        }
    }
}

fn com_rota(
    servidor: Server,
    metodo: &'static str,
    resposta: Resposta,
    chamadas: &Arc<Mutex<Vec<String>>>,
) -> Server {
    let chamadas = chamadas.clone();
    servidor.route(metodo, move |env| {
        chamadas.lock().unwrap().push(metodo.to_string());
        let resposta = resposta.clone();
        Box::pin(async move {
            match resposta {
                Ok(corpo) => Envelope {
                    kind: MessageKind::Reply as i32,
                    method: format!("{metodo}Reply"),
                    payload: serde_json::to_vec(&corpo).unwrap(),
                    ..env
                },
                Err((code, message)) => Envelope {
                    kind: MessageKind::Error as i32,
                    method: format!("{metodo}Reply"),
                    error: Some(ErrorEnvelope {
                        code: code.to_string(),
                        message: message.to_string(),
                        ..Default::default()
                    }),
                    ..env
                },
            }
        })
    })
}

fn identidade(tenant: &str, ativo: bool) -> Resposta {
    Ok(serde_json::json!({
        "id": 42,
        "username": "usuario_teste",
        "email": "test@domain.com",
        "is_active": ativo,
        "is_superuser": false,
        "tenant_id": tenant,
        "module_permissions": ["atendimentos:read"]
    }))
}

fn registro(tenant: &str) -> Resposta {
    Ok(serde_json::json!({
        "user_id": 42,
        "tenant_id": tenant,
        "family_id": "fam-1",
        "rotacionado": false
    }))
}

fn gravado() -> Resposta {
    Ok(serde_json::json!({ "status": "success" }))
}

const REUSO: Resposta = Err(("AUTH_INVALID_TOKEN", "token_reuse_detected"));

#[tokio::test]
async fn test_refresh_flow_feliz_gasta_o_token_por_ultimo() {
    let _guard = TEST_MUTEX.lock().await;
    let t = Uuid::new_v4().to_string();
    let c = Cenario::montar(
        29121,
        identidade(&t, true),
        registro(&t),
        gravado(),
        registro(&t),
    )
    .await;

    let tokens = c.renovar().await.expect("a renovação deveria funcionar");

    assert!(tokens.get("access_token").is_some());
    assert!(tokens.get("refresh_token").is_some());
    assert_eq!(
        c.chamadas(),
        [
            "InspectRefreshToken",
            "GetUserIdentity",
            "StoreRefreshToken",
            "ValidateAndRotate"
        ]
    );
}

/// Token já gastado: para na inspeção, sem consultar usuário nem gravar nada.
#[tokio::test]
async fn test_refresh_flow_reuso_token_rotacionado() {
    let _guard = TEST_MUTEX.lock().await;
    let t = Uuid::new_v4().to_string();
    let c = Cenario::montar(29123, identidade(&t, true), REUSO, gravado(), REUSO).await;

    let err = c.renovar().await.unwrap_err();

    assert!(
        matches!(&err, AppError::Auth(m) if m == "token_reuse_detected"),
        "{err:?}"
    );
    assert_eq!(c.chamadas(), ["InspectRefreshToken"]);
}

/// Duas renovações ao mesmo tempo: quem perde a corrida só descobre ao gastar, e
/// sai como reuso, sem receber os tokens que chegou a montar.
#[tokio::test]
async fn test_refresh_flow_reuso_detectado_ao_gastar() {
    let _guard = TEST_MUTEX.lock().await;
    let t = Uuid::new_v4().to_string();
    let c = Cenario::montar(29125, identidade(&t, true), registro(&t), gravado(), REUSO).await;

    let err = c.renovar().await.unwrap_err();

    assert!(
        matches!(&err, AppError::Auth(m) if m == "token_reuse_detected"),
        "{err:?}"
    );
}

/// Recusas de autenticação: o motivo chega ao chamador e nada é gravado.
#[tokio::test]
async fn test_refresh_flow_recusas_do_usuario() {
    let _guard = TEST_MUTEX.lock().await;
    let t = Uuid::new_v4().to_string();
    let outro = Uuid::new_v4().to_string();
    let nil = Uuid::nil().to_string();
    let casos: [(Resposta, Resposta, &str); 4] = [
        (identidade(&t, false), registro(&t), "usuário desativado"),
        (
            identidade("", true),
            registro(&nil),
            "usuário sem tenant associado",
        ),
        (
            identidade(&outro, true),
            registro(&t),
            "sessão de um tenant diferente do vínculo atual",
        ),
        (
            Err(("AUTH_INVALID_TOKEN", "vínculo inativo com o tenant")),
            registro(&t),
            "vínculo inativo com o tenant",
        ),
    ];
    for (i, (identidade, inspecao, motivo)) in casos.into_iter().enumerate() {
        let porta = 29127 + 2 * i as u16;
        let c = Cenario::montar(porta, identidade, inspecao, gravado(), registro(&t)).await;

        let err = c.renovar().await.unwrap_err();

        assert!(
            matches!(&err, AppError::Auth(m) if m == motivo),
            "esperava {motivo:?}, veio {err:?}"
        );
        assert_eq!(c.chamadas(), ["InspectRefreshToken", "GetUserIdentity"]);
    }
}

/// O defeito corrigido: o banco falha no meio da renovação. O erro chega como
/// indisponibilidade (e não como sessão inválida) e o token continua inteiro.
#[tokio::test]
async fn test_refresh_flow_falha_do_banco_nao_gasta_o_token() {
    let _guard = TEST_MUTEX.lock().await;
    let t = Uuid::new_v4().to_string();
    let c = Cenario::montar(
        29135,
        Err(("DB_CONNECTION_FAILED", "falha de conexão")),
        registro(&t),
        gravado(),
        registro(&t),
    )
    .await;

    let err = c.renovar().await.unwrap_err();

    assert!(matches!(err, AppError::Database(_)), "{err:?}");
    assert_eq!(c.chamadas(), ["InspectRefreshToken", "GetUserIdentity"]);
}

/// O mesmo para o Redis: sem o token novo guardado, o atual não é gasto.
#[tokio::test]
async fn test_refresh_flow_falha_ao_guardar_nao_gasta_o_token() {
    let _guard = TEST_MUTEX.lock().await;
    let t = Uuid::new_v4().to_string();
    let c = Cenario::montar(
        29137,
        identidade(&t, true),
        registro(&t),
        Err(("CACHE_UNAVAILABLE", "cache indisponível")),
        registro(&t),
    )
    .await;

    let err = c.renovar().await.unwrap_err();

    assert!(matches!(err, AppError::Cache(_)), "{err:?}");
    assert!(!c.chamadas().contains(&"ValidateAndRotate".to_string()));
}
