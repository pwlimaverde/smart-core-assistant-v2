//! O endpoint de autorização e o de token por HTTP, com Redis real e um
//! `data_postgres` de mentira: PKCE, uso único do código, rotação do refresh.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use contracts::{Envelope, MessageKind};
use error_core::AppError;
use redis::AsyncCommands;
use serde_json::{json, Value};
use transport::codec::FlatbuffersCodec;
use transport::{Endpoint, MuxClient, Server};
use uuid::Uuid;

use super::{cimd::ClientMetadata, store, tokens, OauthConfig, OauthState};

const CLIENTE: &str = "https://cliente.exemplo/mcp-client";
const RETORNO: &str = "https://cliente.exemplo/retorno";
const VERIFIER: &str = "verifier-de-teste-com-mais-de-quarenta-e-tres-caracteres";
/// Segredo do par (`servico_secreto`); não é credencial de ambiente nenhum.
const SERVICO: &str = "servico-de-teste";

/// O que o `data_postgres` sabe do consentimento.
#[derive(Default)]
struct Banco {
    hash: String,
    revogado: bool,
    fora_do_ar: bool,
}

struct Fluxo {
    base: String,
    http: reqwest::Client,
    redis: redis::aio::ConnectionManager,
    banco: Arc<Mutex<Banco>>,
    grant: Uuid,
    tenant: Uuid,
}

fn responder(banco: &Mutex<Banco>, grant: Uuid, tenant: Uuid, env: Envelope) -> Envelope {
    let pedido: Value = serde_json::from_slice(&env.payload).unwrap_or_default();
    let mut b = banco.lock().unwrap();
    let resultado = if b.fora_do_ar {
        Err(AppError::Database("banco indisponível".into()))
    } else {
        match env.method.as_str() {
            "GetMcpGrantComSegredo"
                if b.revogado || pedido["grant_id"] != json!(grant.to_string()) =>
            {
                Err(AppError::Validation("consentimento não encontrado".into()))
            }
            "GetMcpGrantComSegredo" => Ok(json!({
                "grant": {
                    "tenant_id": tenant.to_string(),
                    "user_id": 7,
                    "client_id": CLIENTE,
                    "scopes": ["atendimentos:read"],
                    "created_at": chrono::Utc::now().timestamp_millis(),
                },
                "refresh_token_hash": b.hash,
            })),
            "SetMcpGrantRefreshHash" => {
                b.hash = pedido["refresh_token_hash"].as_str().unwrap().to_string();
                Ok(json!({}))
            }
            "RevokeMcpGrantPorReuso" => {
                b.revogado = true;
                Ok(json!({}))
            }
            "GetUserIdentity" => Ok(json!({
                "is_active": true,
                "is_superuser": false,
                "module_permissions": ["atendimentos:read"],
            })),
            outro => Err(AppError::Internal(format!("RPC inesperado: {outro}"))),
        }
    };
    match resultado {
        Ok(corpo) => Envelope {
            kind: MessageKind::Reply as i32,
            payload: serde_json::to_vec(&corpo).unwrap(),
            ..env
        },
        Err(e) => Envelope {
            kind: MessageKind::Error as i32,
            error: Some(e.to_error_envelope("", "data_postgres")),
            ..env
        },
    }
}

/// Par RSA gerado na hora: chave privada de teste no repositório seria
/// confundida com vazamento.
fn chaves() -> tokens::ChavesMcp {
    let openssl = |args: &[&str], entrada: &[u8]| {
        use std::io::Write;
        let mut p = std::process::Command::new("openssl")
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("openssl no PATH");
        p.stdin.take().unwrap().write_all(entrada).unwrap();
        let saida = p.wait_with_output().unwrap();
        assert!(saida.status.success(), "openssl falhou");
        String::from_utf8(saida.stdout).unwrap()
    };
    let privada = openssl(
        &[
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
        ],
        b"",
    );
    let publica = openssl(&["pkey", "-pubout"], privada.as_bytes());
    tokens::ChavesMcp::carregar(&privada, &publica).expect("par RSA de teste")
}

async fn conectar(endpoint: &Endpoint) -> MuxClient {
    for _ in 0..50 {
        if let Ok(c) = MuxClient::conectar(endpoint.clone(), Box::new(FlatbuffersCodec)).await {
            return c;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("o data_postgres de teste não subiu");
}

async fn fluxo() -> Fluxo {
    let (grant, tenant) = (Uuid::new_v4(), Uuid::new_v4());
    let banco = Arc::new(Mutex::new(Banco::default()));

    let porta = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let endpoint = Endpoint::parse(&format!("tcp://127.0.0.1:{porta}")).unwrap();
    let mut servidor = Server::new(endpoint.clone(), "flatbuffers");
    for metodo in [
        "GetMcpGrantComSegredo",
        "SetMcpGrantRefreshHash",
        "RevokeMcpGrantPorReuso",
        "GetUserIdentity",
    ] {
        let banco = banco.clone();
        servidor = servidor.route(metodo, move |env| {
            let banco = banco.clone();
            Box::pin(async move { responder(&banco, grant, tenant, env) })
        });
    }
    tokio::spawn(servidor.run());

    let url = std::env::var("REDIS_URL").expect("REDIS_URL ausente");
    let redis = redis::aio::ConnectionManager::new(redis::Client::open(url).unwrap())
        .await
        .expect("redis de teste");
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let estado = OauthState {
        config: Arc::new(OauthConfig {
            issuer: "https://auth.exemplo".into(),
            resource: "https://mcp.exemplo".into(),
            access_ttl_s: 900,
            refresh_ttl_s: 3600,
            token_interno_ttl_s: 300,
            servico_secreto: SERVICO.into(),
        }),
        chaves: Arc::new(chaves()),
        redis: redis.clone(),
        http: http.clone(),
        auth: Arc::new(application::auth::login::AuthDeps {
            pg: conectar(&endpoint).await,
            redis: conectar(&endpoint).await,
            storage: None,
            access_ttl_s: 900,
            refresh_ttl_s: 3600,
            login_rate_max: 5,
            login_rate_window_s: 60,
        }),
        pg: Arc::new(conectar(&endpoint).await),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, super::rotas(estado)).await });

    Fluxo {
        base,
        http,
        redis,
        banco,
        grant,
        tenant,
    }
}

impl Fluxo {
    /// Grava um código de autorização pronto para a troca.
    async fn codigo(&mut self) -> String {
        use base64::Engine;
        use sha2::Digest;
        let codigo = store::novo_identificador();
        let desafio = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(sha2::Sha256::digest(VERIFIER.as_bytes()));
        store::gravar_codigo(
            &mut self.redis,
            &codigo,
            &store::CodigoAutorizacao {
                grant_id: self.grant,
                user_id: 7,
                tenant_id: self.tenant,
                client_id: CLIENTE.into(),
                redirect_uri: RETORNO.into(),
                code_challenge: desafio,
                resource: "https://mcp.exemplo".into(),
                escopos: vec!["atendimentos:read".into()],
            },
        )
        .await
        .unwrap();
        codigo
    }

    async fn token(&self, campos: &[(&str, &str)]) -> (u16, Value) {
        let r = self
            .http
            .post(format!("{}/oauth/token", self.base))
            .form(campos)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    async fn trocar(&self, codigo: &str, verifier: Option<&str>) -> (u16, Value) {
        let mut campos = vec![("grant_type", "authorization_code"), ("code", codigo)];
        if let Some(v) = verifier {
            campos.push(("code_verifier", v));
        }
        self.token(&campos).await
    }

    async fn renovar(&self, refresh: &str) -> (u16, Value) {
        self.token(&[("grant_type", "refresh_token"), ("refresh_token", refresh)])
            .await
    }
}

fn refresh_de(corpo: &Value) -> String {
    corpo["refresh_token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn autorizacao_sem_pkce_volta_ao_cliente_com_erro() {
    let mut f = fluxo().await;
    store::cachear_cimd(
        &mut f.redis,
        CLIENTE,
        &ClientMetadata {
            client_id: CLIENTE.into(),
            client_name: "Cliente".into(),
            redirect_uris: vec![RETORNO.into()],
            client_uri: None,
        },
    )
    .await;
    let desafio = "x".repeat(43);

    for (caso, extra) in [
        ("sem PKCE", vec![]),
        ("sem método", vec![("code_challenge", desafio.as_str())]),
        (
            "método plain",
            vec![
                ("code_challenge", desafio.as_str()),
                ("code_challenge_method", "plain"),
            ],
        ),
        ("sem desafio", vec![("code_challenge_method", "S256")]),
    ] {
        let mut campos = vec![
            ("response_type", "code"),
            ("client_id", CLIENTE),
            ("redirect_uri", RETORNO),
            ("state", "s1"),
        ];
        campos.extend(extra);
        let r = f
            .http
            .get(format!("{}/oauth/authorize", f.base))
            .query(&campos)
            .send()
            .await
            .unwrap();
        assert!(r.status().is_redirection(), "{caso}: {}", r.status());
        let destino = url::Url::parse(r.headers()["location"].to_str().unwrap()).unwrap();
        assert!(destino.as_str().starts_with(RETORNO), "{caso}");
        let q: std::collections::HashMap<_, _> = destino.query_pairs().into_owned().collect();
        assert_eq!(q["error"], "invalid_request", "{caso}");
        assert_eq!(q["state"], "s1", "{caso}");
        assert!(!q.contains_key("code"), "{caso}");
    }
}

#[tokio::test]
async fn codigo_exige_verifier_e_so_vale_uma_vez() {
    let mut f = fluxo().await;
    let codigo = f.codigo().await;

    // Sem verifier a recusa vem antes de gastar o código: o cliente corrige.
    let (status, corpo) = f.trocar(&codigo, None).await;
    assert_eq!((status, &corpo["error"]), (400, &json!("invalid_request")));

    let (status, corpo) = f.trocar(&codigo, Some(VERIFIER)).await;
    assert_eq!(status, 200, "{}", corpo["error"]);
    assert_eq!(corpo["scope"], "atendimentos:read");
    assert_eq!(corpo["resource"], "https://mcp.exemplo");

    let (status, corpo) = f.trocar(&codigo, Some(VERIFIER)).await;
    assert_eq!((status, &corpo["error"]), (400, &json!("invalid_grant")));

    // Verifier errado queima o código: quem o interceptou não tenta de novo.
    let outro = f.codigo().await;
    let errado = "y".repeat(50);
    for verifier in [errado.as_str(), VERIFIER] {
        let (status, corpo) = f.trocar(&outro, Some(verifier)).await;
        assert_eq!((status, &corpo["error"]), (400, &json!("invalid_grant")));
    }
}

#[tokio::test]
async fn codigo_expira_em_um_minuto() {
    let mut f = fluxo().await;
    let codigo = f.codigo().await;
    let chave = format!("mcp:oauth:code:{codigo}");
    let ttl: i64 = f.redis.ttl(&chave).await.unwrap();
    assert!((1..=60).contains(&ttl), "validade do código: {ttl}s");

    let _: () = f.redis.pexpire(&chave, 1).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (status, corpo) = f.trocar(&codigo, Some(VERIFIER)).await;
    assert_eq!((status, &corpo["error"]), (400, &json!("invalid_grant")));
}

#[tokio::test]
async fn refresh_reutilizado_encerra_a_autorizacao() {
    let mut f = fluxo().await;
    let codigo = f.codigo().await;
    let (_, corpo) = f.trocar(&codigo, Some(VERIFIER)).await;
    let primeiro = refresh_de(&corpo);

    let (status, corpo) = f.renovar(&primeiro).await;
    assert_eq!(status, 200, "{}", corpo["error"]);
    let segundo = refresh_de(&corpo);
    assert_ne!(primeiro, segundo, "cada emissão troca o refresh");
    assert!(!f.banco.lock().unwrap().revogado);

    let (status, corpo) = f.renovar(&primeiro).await;
    assert_eq!((status, &corpo["error"]), (400, &json!("invalid_grant")));
    assert!(f.banco.lock().unwrap().revogado);

    // O token legítimo também cai: não dá para saber qual das partes é a dona.
    let (status, corpo) = f.renovar(&segundo).await;
    assert_eq!((status, &corpo["error"]), (400, &json!("invalid_grant")));
}

/// Banco fora do ar é falha passageira: `invalid_grant` faria o aplicativo
/// descartar uma autorização que continua valendo.
#[tokio::test]
async fn queda_do_banco_nao_derruba_a_autorizacao() {
    let mut f = fluxo().await;
    let codigo = f.codigo().await;
    let (_, corpo) = f.trocar(&codigo, Some(VERIFIER)).await;
    let refresh = refresh_de(&corpo);
    let acesso = corpo["access_token"].as_str().unwrap().to_string();
    let troca_interna = || {
        f.http
            .post(format!("{}/internal/mcp/token-exchange", f.base))
            .header("x-servico-secreto", SERVICO)
            .json(&json!({ "access_token": acesso }))
            .send()
    };

    f.banco.lock().unwrap().fora_do_ar = true;
    let (status, corpo) = f.renovar(&refresh).await;
    assert_eq!(
        (status, &corpo["error"]),
        (503, &json!("temporarily_unavailable"))
    );
    assert_eq!(troca_interna().await.unwrap().status(), 503);

    f.banco.lock().unwrap().fora_do_ar = false;
    let (status, corpo) = f.renovar(&refresh).await;
    assert_eq!(status, 200, "{}", corpo["error"]);

    f.banco.lock().unwrap().revogado = true;
    assert_eq!(troca_interna().await.unwrap().status(), 401);
}
