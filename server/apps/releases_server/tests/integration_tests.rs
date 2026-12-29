//! Matriz V1–V14 do releases_server contra o roteador REAL (`releases_server::app`),
//! via `tower::ServiceExt::oneshot` — sem porta de rede e sem reimplementar handler.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use release_ticket::{Claims, TTL_SEGUNDOS, VERSAO_FORMATO};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::TempDir;
use tower::ServiceExt;

const SEGREDO: &str = "segredo-de-download-de-teste-32b!";
const TOKEN: &str = "token-de-upload-do-canal-beta-de-teste";
const TOKEN_STABLE: &str = "token-de-upload-do-canal-estavel-de-teste";
const VERSAO: &str = "0.2.0-beta.1";
const SETUP: &str = "SmartCoreTenant-beta-Setup.exe";
const CONTEUDO_SETUP: &[u8] = b"MZ conteudo de teste do instalador";

fn agora() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn config(dir: &TempDir, segredo: &str, token_stable: &str) -> releases_server::Config {
    releases_server::Config {
        dir: dir.path().to_path_buf(),
        segredo_download: segredo.to_string(),
        token_upload: TOKEN.to_string(),
        token_upload_stable: token_stable.to_string(),
        limite_upload_bytes: 10 * 1024 * 1024,
    }
}

fn montar(dir: &TempDir, segredo: &str) -> Router {
    releases_server::app(config(dir, segredo, TOKEN_STABLE)).expect("config válida")
}

/// Cria um instalador publicado direto no disco (sem passar pelo upload).
fn semear_instalador(dir: &TempDir) {
    let pasta = dir.path().join("beta/installers").join(VERSAO);
    std::fs::create_dir_all(&pasta).unwrap();
    std::fs::write(pasta.join(SETUP), CONTEUDO_SETUP).unwrap();
}

fn ticket(segredo: &str, ver: &str, file: &str, iat: i64) -> String {
    let claims = Claims {
        v: VERSAO_FORMATO,
        kid: "teste".into(),
        jti: "jti-teste".into(),
        sub: 1,
        ver: ver.into(),
        file: file.into(),
        ch: "beta".into(),
        iat,
        exp: iat + TTL_SEGUNDOS,
    };
    release_ticket::assinar(&claims, segredo.as_bytes()).unwrap()
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Vec<u8>) {
    let resp = app
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let corpo = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, corpo)
}

const FRONTEIRA: &str = "----fronteira-de-teste";

/// Monta um corpo multipart/form-data: campos de texto + arquivos.
fn multipart(campos: &[(&str, &str)], arquivos: &[(&str, &[u8])]) -> Vec<u8> {
    let mut corpo = Vec::new();
    for (nome, valor) in campos {
        corpo.extend_from_slice(
            format!(
                "--{FRONTEIRA}\r\nContent-Disposition: form-data; name=\"{nome}\"\r\n\r\n{valor}\r\n"
            )
            .as_bytes(),
        );
    }
    for (nome, dados) in arquivos {
        corpo.extend_from_slice(
            format!(
                "--{FRONTEIRA}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{nome}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        corpo.extend_from_slice(dados);
        corpo.extend_from_slice(b"\r\n");
    }
    corpo.extend_from_slice(format!("--{FRONTEIRA}--\r\n").as_bytes());
    corpo
}

async fn upload(app: &Router, token: Option<&str>, corpo: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::post("/upload").header(
        "content-type",
        format!("multipart/form-data; boundary={FRONTEIRA}"),
    );
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(corpo)).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let corpo = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, corpo)
}

const PACOTE: &[u8] = b"PK pacote";

/// `releases.{canal}.json` como o Velopack gera, com o hash real do pacote.
fn indice(versao: &str, arquivo: &str, pacote: &[u8]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "Assets": [{
        "PackageId": "SmartCore", "Version": versao, "Type": "Full", "FileName": arquivo,
        "SHA256": hex::encode_upper(Sha256::digest(pacote)), "Size": pacote.len(),
    }]}))
    .unwrap()
}

fn nome_pacote(versao: &str) -> String {
    format!("SmartCoreTenant-{versao}-beta-full.nupkg")
}

/// Upload da `versao` no beta, com o índice informado.
fn corpo_beta(versao: &str, indice: &[u8]) -> Vec<u8> {
    multipart(
        &[
            ("channel", "beta"),
            ("version", versao),
            ("notes", "Primeira beta"),
        ],
        &[
            (&nome_pacote(versao), PACOTE),
            ("RELEASES-beta", b"indice legado"),
            ("releases.beta.json", indice),
            (SETUP, CONTEUDO_SETUP),
        ],
    )
}

fn corpo_upload_completo() -> Vec<u8> {
    corpo_beta(VERSAO, &indice(VERSAO, &nome_pacote(VERSAO), PACOTE))
}

#[tokio::test]
async fn v1_health_responde_200() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    assert_eq!(get(&app, "/health").await.0, StatusCode::OK);
}

#[tokio::test]
async fn v2_manifesto_de_canal_vazio_e_canal_invalido() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    let (status, corpo) = get(&app, "/api/installers/beta").await;
    assert_eq!(status, StatusCode::OK);
    let v: serde_json::Value = serde_json::from_slice(&corpo).unwrap();
    assert_eq!(v["installers"].as_array().unwrap().len(), 0);
    assert_eq!(
        get(&app, "/api/installers/nightly").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn v3_download_com_ticket_valido_devolve_o_arquivo() {
    let dir = TempDir::new().unwrap();
    semear_instalador(&dir);
    let app = montar(&dir, SEGREDO);
    let t = ticket(SEGREDO, VERSAO, SETUP, agora());
    let (status, corpo) = get(&app, &format!("/download/{VERSAO}/{SETUP}?t={t}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(corpo, CONTEUDO_SETUP);
}

#[tokio::test]
async fn v4_ticket_expirado_recusa_401() {
    let dir = TempDir::new().unwrap();
    semear_instalador(&dir);
    let app = montar(&dir, SEGREDO);
    let t = ticket(SEGREDO, VERSAO, SETUP, agora() - TTL_SEGUNDOS - 5);
    let (status, _) = get(&app, &format!("/download/{VERSAO}/{SETUP}?t={t}")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn v5_ticket_assinado_com_outro_segredo_recusa_401() {
    let dir = TempDir::new().unwrap();
    semear_instalador(&dir);
    let app = montar(&dir, SEGREDO);
    let t = ticket("segredo-de-atacante", VERSAO, SETUP, agora());
    let (status, _) = get(&app, &format!("/download/{VERSAO}/{SETUP}?t={t}")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn v6_sem_ticket_recusa_401() {
    let dir = TempDir::new().unwrap();
    semear_instalador(&dir);
    let app = montar(&dir, SEGREDO);
    let (status, _) = get(&app, &format!("/download/{VERSAO}/{SETUP}")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn v7_ticket_de_outro_arquivo_nao_serve_401() {
    let dir = TempDir::new().unwrap();
    semear_instalador(&dir);
    let app = montar(&dir, SEGREDO);
    let t = ticket(SEGREDO, "0.1.0", SETUP, agora());
    let (status, _) = get(&app, &format!("/download/{VERSAO}/{SETUP}?t={t}")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn v8_path_traversal_codificado_nao_escapa() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("segredo.txt"), b"nao pode sair").unwrap();
    let app = montar(&dir, SEGREDO);
    let t = ticket(SEGREDO, "..", "segredo.txt", agora());
    for uri in [
        format!("/download/%2e%2e/segredo.txt?t={t}"),
        format!("/download/..%2F..%2F/{SETUP}?t={t}"),
        "/feed/beta/..%2F..%2Fsegredo.txt".to_string(),
    ] {
        let (status, corpo) = get(&app, &uri).await;
        assert_ne!(status, StatusCode::OK, "{uri}");
        assert!(!corpo.starts_with(b"nao pode sair"), "{uri}");
    }
}

#[tokio::test]
async fn v9_feed_nao_publica_arquivos_fora_da_allowlist() {
    let dir = TempDir::new().unwrap();
    let feed = dir.path().join("beta/feed");
    std::fs::create_dir_all(&feed).unwrap();
    std::fs::write(feed.join(".env"), b"RELEASES_UPLOAD_TOKEN=x").unwrap();
    std::fs::write(feed.join("server.log"), b"log").unwrap();
    std::fs::write(feed.join("releases.beta.json"), br#"{"Assets":[]}"#).unwrap();
    let app = montar(&dir, SEGREDO);
    assert_eq!(get(&app, "/feed/beta/.env").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        get(&app, "/feed/beta/server.log").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, "/feed/beta/releases.beta.json").await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn v10_rate_limit_de_download_em_30_por_minuto() {
    let dir = TempDir::new().unwrap();
    semear_instalador(&dir);
    let app = montar(&dir, SEGREDO);
    let t = ticket(SEGREDO, VERSAO, SETUP, agora());
    let uri = format!("/download/{VERSAO}/{SETUP}?t={t}");
    for i in 0..30 {
        assert_eq!(get(&app, &uri).await.0, StatusCode::OK, "requisição {i}");
    }
    assert_eq!(get(&app, &uri).await.0, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn v11_upload_sem_token_ou_com_token_errado_recusa_401() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    assert_eq!(
        upload(&app, None, corpo_upload_completo()).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        upload(&app, Some("errado"), corpo_upload_completo())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert!(!dir.path().join("beta").exists(), "nada pode ser gravado");
}

#[tokio::test]
async fn v12_upload_valido_publica_feed_instalador_e_manifesto() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    let (status, corpo) = upload(&app, Some(TOKEN), corpo_upload_completo()).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&corpo)
    );

    // feed do Velopack
    assert_eq!(
        get(&app, "/feed/beta/releases.beta.json").await.1,
        indice(VERSAO, &nome_pacote(VERSAO), PACOTE)
    );
    assert_eq!(
        get(&app, &format!("/feed/beta/{}", nome_pacote(VERSAO)))
            .await
            .0,
        StatusCode::OK
    );

    // manifesto com o hash calculado pelo servidor
    let (_, corpo) = get(&app, "/api/installers/beta").await;
    let v: serde_json::Value = serde_json::from_slice(&corpo).unwrap();
    let inst = &v["installers"][0];
    assert_eq!(inst["version"], VERSAO);
    assert_eq!(inst["file_name"], SETUP);
    assert_eq!(inst["size_bytes"], CONTEUDO_SETUP.len() as i64);
    assert_eq!(inst["release_notes_md"], "Primeira beta");
    assert_eq!(inst["sha256"].as_str().unwrap().len(), 64);

    // e o instalador sai com ticket
    let t = ticket(SEGREDO, VERSAO, SETUP, agora());
    let (status, corpo) = get(&app, &format!("/download/{VERSAO}/{SETUP}?t={t}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(corpo, CONTEUDO_SETUP);

    // republicar a mesma versão não duplica a entrada; staging foi limpo
    assert_eq!(
        upload(&app, Some(TOKEN), corpo_upload_completo()).await.0,
        StatusCode::OK
    );
    let (_, corpo) = get(&app, "/api/installers/beta").await;
    let v: serde_json::Value = serde_json::from_slice(&corpo).unwrap();
    assert_eq!(v["installers"].as_array().unwrap().len(), 1);
    let staging = dir.path().join(".staging");
    assert_eq!(std::fs::read_dir(staging).unwrap().count(), 0);
}

#[tokio::test]
async fn v13_upload_incompleto_ou_com_nome_proibido_recusa_400() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    let sem_feed = multipart(
        &[("channel", "beta"), ("version", VERSAO)],
        &[(SETUP, CONTEUDO_SETUP)],
    );
    assert_eq!(
        upload(&app, Some(TOKEN), sem_feed).await.0,
        StatusCode::BAD_REQUEST
    );
    let nome_proibido = multipart(
        &[("channel", "beta"), ("version", VERSAO)],
        &[(".env", b"x"), (SETUP, CONTEUDO_SETUP)],
    );
    assert_eq!(
        upload(&app, Some(TOKEN), nome_proibido).await.0,
        StatusCode::BAD_REQUEST
    );
    let canal_ruim = multipart(
        &[("channel", "nightly"), ("version", VERSAO)],
        &[("releases.nightly.json", b"{}"), (SETUP, CONTEUDO_SETUP)],
    );
    assert_eq!(
        upload(&app, Some(TOKEN), canal_ruim).await.0,
        StatusCode::BAD_REQUEST
    );
    assert!(!dir.path().join("beta/installers").exists());
}

#[tokio::test]
async fn v14_sem_segredo_de_download_o_download_fica_fechado() {
    let dir = TempDir::new().unwrap();
    semear_instalador(&dir);
    let app = montar(&dir, "");
    let t = ticket(SEGREDO, VERSAO, SETUP, agora());
    let (status, _) = get(&app, &format!("/download/{VERSAO}/{SETUP}?t={t}")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[test]
fn token_de_upload_vazio_impede_a_subida() {
    let dir = TempDir::new().unwrap();
    let r = releases_server::app(releases_server::Config {
        dir: dir.path().to_path_buf(),
        segredo_download: SEGREDO.into(),
        token_upload: "  ".into(),
        token_upload_stable: String::new(),
        limite_upload_bytes: 1024,
    });
    assert!(r.is_err());
}

/// Upload mínimo do canal estável, com o packId próprio dele.
fn corpo_upload_estavel() -> Vec<u8> {
    let pacote = "SmartCoreAssistant-0.2.6-stable-full.nupkg";
    multipart(
        &[("channel", "stable"), ("version", "0.2.6")],
        &[
            (pacote, PACOTE),
            ("releases.stable.json", &indice("0.2.6", pacote, PACOTE)),
            ("SmartCoreAssistant-stable-Setup.exe", CONTEUDO_SETUP),
        ],
    )
}

#[tokio::test]
async fn v15_token_do_beta_nao_publica_no_estavel() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    assert_eq!(
        upload(&app, Some(TOKEN), corpo_upload_estavel()).await.0,
        StatusCode::FORBIDDEN
    );
    assert!(!dir.path().join("stable").exists(), "nada pode ser gravado");
}

#[tokio::test]
async fn v16_token_do_estavel_publica_no_estavel_e_nao_no_beta() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    assert_eq!(
        upload(&app, Some(TOKEN_STABLE), corpo_upload_completo())
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert!(!dir.path().join("beta").exists(), "nada pode ser gravado");
    assert_eq!(
        upload(&app, Some(TOKEN_STABLE), corpo_upload_estavel())
            .await
            .0,
        StatusCode::OK
    );
    let (status, corpo) = get(&app, "/api/installers/stable").await;
    assert_eq!(status, StatusCode::OK);
    assert!(String::from_utf8(corpo).unwrap().contains("0.2.6"));
}

#[tokio::test]
async fn v17_sem_token_do_estavel_o_canal_fica_fechado() {
    let dir = TempDir::new().unwrap();
    let app = releases_server::app(config(&dir, SEGREDO, "")).expect("config válida");
    for token in ["", TOKEN_STABLE] {
        assert_eq!(
            upload(&app, Some(token), corpo_upload_estavel()).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        upload(&app, Some(TOKEN), corpo_upload_estavel()).await.0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn v19_pacote_que_nao_confere_com_o_indice_e_recusado() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    let nome = nome_pacote(VERSAO);
    let casos: [(&str, Vec<u8>); 4] = [
        ("hash trocado", indice(VERSAO, &nome, b"PK pacotE")),
        ("outra versão", indice("0.2.0-beta.2", &nome, PACOTE)),
        (
            "pacote fora do índice",
            indice(VERSAO, "outro-full.nupkg", PACOTE),
        ),
        ("índice que não é JSON", b"indice".to_vec()),
    ];
    for (caso, ind) in casos {
        assert_eq!(
            upload(&app, Some(TOKEN), corpo_beta(VERSAO, &ind)).await.0,
            StatusCode::BAD_REQUEST,
            "{caso}"
        );
    }
    assert!(!dir.path().join("beta").exists(), "nada pode ser gravado");
}

#[tokio::test]
async fn v20_hash_do_instalador_informado_e_conferido() {
    let certo = hex::encode(Sha256::digest(CONTEUDO_SETUP));
    for (sha, esperado) in [
        (certo.as_str(), StatusCode::OK),
        ("0".repeat(64).as_str(), StatusCode::BAD_REQUEST),
        ("curto", StatusCode::BAD_REQUEST),
    ] {
        let dir = TempDir::new().unwrap();
        let req = Request::post("/upload")
            .header(
                "content-type",
                format!("multipart/form-data; boundary={FRONTEIRA}"),
            )
            .header("authorization", format!("Bearer {TOKEN}"))
            .header("x-setup-sha256", sha)
            .body(Body::from(corpo_upload_completo()))
            .unwrap();
        let resp = montar(&dir, SEGREDO).oneshot(req).await.unwrap();
        assert_eq!(resp.status(), esperado, "{sha}");
        assert_eq!(dir.path().join("beta").exists(), esperado == StatusCode::OK);
    }
}

#[tokio::test]
async fn v21_versao_fora_do_padrao_do_canal_e_recusada() {
    let dir = TempDir::new().unwrap();
    let app = montar(&dir, SEGREDO);
    for versao in ["0.2.0", "0.2.0-rc.1", "0.2", "0.2.0-beta.1+x"] {
        let ind = indice(versao, &nome_pacote(versao), PACOTE);
        assert_eq!(
            upload(&app, Some(TOKEN), corpo_beta(versao, &ind)).await.0,
            StatusCode::BAD_REQUEST,
            "{versao}"
        );
    }
    assert!(!dir.path().join("beta").exists(), "nada pode ser gravado");
}

#[tokio::test]
async fn v22_guarda_as_cinco_ultimas_publicacoes() {
    let dir = TempDir::new().unwrap();
    // beta.10 a beta.12: `-beta.1-` não pode ser confundida com elas.
    let versoes = [1, 2, 3, 9, 10, 11, 12].map(|n| format!("0.2.0-beta.{n}"));
    std::fs::create_dir_all(dir.path().join("beta/installers/anotacoes")).unwrap();
    for (i, v) in versoes.iter().enumerate() {
        // Roteador novo a cada publicação: o limite é de 5 envios por minuto.
        let app = montar(&dir, SEGREDO);
        let ind = indice(v, &nome_pacote(v), PACOTE);
        let (status, _) = upload(&app, Some(TOKEN), corpo_beta(v, &ind)).await;
        assert_eq!(status, StatusCode::OK, "publicação {i}");
    }
    let (_, corpo) = get(&montar(&dir, SEGREDO), "/api/installers/beta").await;
    let v: serde_json::Value = serde_json::from_slice(&corpo).unwrap();
    let no_manifesto: Vec<_> = v["installers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["version"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(no_manifesto, versoes[2..]);
    for (i, v) in versoes.iter().enumerate() {
        let guardada = i >= 2;
        let beta = dir.path().join("beta");
        assert_eq!(beta.join("installers").join(v).exists(), guardada, "{v}");
        let pacote = beta.join("feed").join(nome_pacote(v));
        assert_eq!(pacote.exists(), guardada, "{v}");
    }
    assert!(dir.path().join("beta/installers/anotacoes").exists());
}

#[test]
fn v23_token_curto_impede_a_subida() {
    let dir = TempDir::new().unwrap();
    assert!(releases_server::app(config(&dir, SEGREDO, &"x".repeat(31))).is_err());
    assert!(releases_server::app(config(&dir, SEGREDO, &"x".repeat(32))).is_ok());
    let mut curta = config(&dir, SEGREDO, TOKEN_STABLE);
    curta.token_upload = "y".repeat(31);
    assert!(releases_server::app(curta).is_err());
}

#[test]
fn v18_tokens_iguais_nos_dois_canais_impedem_a_subida() {
    let dir = TempDir::new().unwrap();
    assert!(releases_server::app(config(&dir, SEGREDO, TOKEN)).is_err());
}
