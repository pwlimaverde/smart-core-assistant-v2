use infrastructure_evolution::EvolutionProvider;
#[allow(unused_imports)]
use infrastructure_messaging::{
    AdvancedSettings, AdvancedSettingsControl, ConnectionState, CreateInstanceResult,
    InstanceManager, MediaDownloadResult, MediaDownloader, MediaType, MessageSender,
    MessagingProvider, MessagingProviderError, PresenceControl, PresenceState, ProfileQuery,
    QrPairing, Reactions, ReadReceipts, SendMessageResult, WebhookConfig,
};
use secrecy::SecretString;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn setup() -> (MockServer, EvolutionProvider) {
    let mock_server = MockServer::start().await;
    let provider = EvolutionProvider::new(
        mock_server.uri(),
        SecretString::from("global-key".to_string()),
    );
    (mock_server, provider)
}

#[tokio::test]
async fn test_provider_name() {
    let (_, provider) = setup().await;
    assert_eq!(provider.provider_name(), "evolution");
}

#[tokio::test]
async fn test_create_instance_success() {
    let (server, provider) = setup().await;

    Mock::given(method("POST"))
        .and(path("/instance/create"))
        .and(header("apikey", "global-key"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "instance": {
                "instanceName": "instancia-1",
                "token": "token-123"
            }
        })))
        .mount(&server)
        .await;

    let res = provider.create_instance("instancia-1", None).await.unwrap();
    assert_eq!(res.provider_instance_id, "instancia-1");
    assert_eq!(res.instance_token, "token-123");
}

#[tokio::test]
async fn test_create_instance_with_custom_token() {
    let (server, provider) = setup().await;

    Mock::given(method("POST"))
        .and(path("/instance/create"))
        .and(body_json(serde_json::json!({
            "name": "instancia-1",
            "token": "custom-token-val"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "instance": {
                "instanceName": "instancia-1",
                "token": "custom-token-val"
            }
        })))
        .mount(&server)
        .await;

    let custom_sec = SecretString::from("custom-token-val".to_string());
    let res = provider
        .create_instance("instancia-1", Some(&custom_sec))
        .await
        .unwrap();
    assert_eq!(res.provider_instance_id, "instancia-1");
    assert_eq!(res.instance_token, "custom-token-val");
}

#[tokio::test]
async fn test_delete_instance() {
    let (server, provider) = setup().await;

    Mock::given(method("DELETE"))
        .and(path("/instance/delete/instancia-1"))
        .and(header("apikey", "global-key"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let res = provider.delete_instance("instancia-1").await;
    assert!(res.is_ok());
}

/// A `evolution-go` remove por UUID e responde 500 ("invalid UUID format")
/// quando recebe o nome. Sem traduzir, o rollback do `create_instance` falhava
/// em silencio e deixava a instancia orfa no provedor — com o nome ocupado para
/// a proxima tentativa de quem estava conectando o WhatsApp.
#[tokio::test]
async fn test_delete_instance_traduz_nome_para_uuid() {
    let (server, provider) = setup().await;
    let uuid = "47b63c55-ed20-402d-99d4-67a88ef36378";

    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [
                { "id": "outra-id", "name": "outra" },
                { "id": uuid, "name": "atendimento" }
            ],
            "message": "success"
        })))
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path(format!("/instance/delete/{uuid}")))
        .and(header("apikey", "global-key"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    // So passa se a remocao tiver ido pela URL com UUID: o mock do DELETE por
    // nome nao existe.
    assert!(provider.delete_instance("atendimento").await.is_ok());
}

/// Ja recebendo UUID, nada a traduzir — e nenhuma consulta a mais.
#[tokio::test]
async fn test_delete_instance_com_uuid_nao_consulta_a_lista() {
    let (server, provider) = setup().await;
    let uuid = "47b63c55-ed20-402d-99d4-67a88ef36378";

    Mock::given(method("DELETE"))
        .and(path(format!("/instance/delete/{uuid}")))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    assert!(provider.delete_instance(uuid).await.is_ok());
}

/// Provedor que nao responde a listagem nao pode transformar um caminho de erro
/// em dois: cai para o nome, que e o comportamento da Evolution v2.
#[tokio::test]
async fn test_delete_instance_sem_listagem_usa_o_nome() {
    let (server, provider) = setup().await;

    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/instance/delete/instancia-1"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    assert!(provider.delete_instance("instancia-1").await.is_ok());
}

/// Depois do pareamento a evolution-go continua dizendo `LoggedIn: false` no
/// `/instance/status` — mesmo tendo anotado "Client successfully validated" no
/// proprio log. Quem desempata e o `/instance/all`: aparelho vinculado (`jid`)
/// E instancia dada por conectada (`connected`).
///
/// Nao e detalhe: enquanto o estado nao for `Connected` o handler segue pedindo
/// o QR, e pedir o QR reinicia o cliente. Ao fim de cinco codigos a Evolution
/// forca logout e derruba a sessao recem-pareada — o usuario conectava e via o
/// QR reaparecer.
#[tokio::test]
async fn test_status_com_jid_e_conectado_e_tratado_como_conectado() {
    let (server, provider) = setup().await;

    Mock::given(method("GET"))
        .and(path("/instance/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": { "Connected": true, "LoggedIn": false, "Name": "" },
            "message": "success"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "id": "47b63c55-ed20-402d-99d4-67a88ef36378",
                "name": "atendimento",
                "jid": "558881061874:75@s.whatsapp.net",
                "connected": true
            }],
            "message": "success"
        })))
        .mount(&server)
        .await;

    let estado = provider
        .get_connection_state("atendimento", &SecretString::from("tok".to_string()))
        .await
        .unwrap();
    assert_eq!(estado, ConnectionState::Connected);
}

/// O `jid` sozinho NAO prova conexao: ele continua no registro depois que o
/// WhatsApp desvincula o aparelho.
///
/// Retrato do que aconteceu em producao: o socket reabre a cada `connect`
/// (`/instance/status` responde `Connected: true`), o `jid` antigo segue la, e
/// mesmo assim o `/instance/all` diz `connected: false` com
/// `disconnect_reason: "websocket is closed by the server"` — sessao recusada.
/// Tratar isso como conectado deixava a instancia morta reportada como no ar
/// para sempre: nada religava, o painel mentia, e ao fim de ~14 dias offline o
/// vinculo expirava de vez.
#[tokio::test]
async fn test_status_com_jid_mas_sessao_recusada_nao_e_conectado() {
    let (server, provider) = setup().await;

    Mock::given(method("GET"))
        .and(path("/instance/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": { "Connected": true, "LoggedIn": false, "Name": "" },
            "message": "success"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "id": "47b63c55-ed20-402d-99d4-67a88ef36378",
                "name": "atendimento",
                "jid": "558881061874:75@s.whatsapp.net",
                "connected": false,
                "disconnect_reason": "Disconnected emitted because the websocket is closed by the server."
            }],
            "message": "success"
        })))
        .mount(&server)
        .await;

    let estado = provider
        .get_connection_state("atendimento", &SecretString::from("tok".to_string()))
        .await
        .unwrap();
    assert_eq!(
        estado,
        ConnectionState::Connecting,
        "sessao recusada nao pode passar por conectada — e o que trava a religada automatica"
    );
}

/// Sem aparelho vinculado, `jid` vazio: segue `Connecting` e o QR continua
/// sendo pedido — que e o caso de quem ainda nao leu o codigo.
#[tokio::test]
async fn test_status_sem_jid_continua_conectando() {
    let (server, provider) = setup().await;

    Mock::given(method("GET"))
        .and(path("/instance/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": { "Connected": true, "LoggedIn": false },
            "message": "success"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{ "id": "abc", "name": "atendimento", "jid": "" }],
            "message": "success"
        })))
        .mount(&server)
        .await;

    let estado = provider
        .get_connection_state("atendimento", &SecretString::from("tok".to_string()))
        .await
        .unwrap();
    assert_eq!(estado, ConnectionState::Connecting);
}

#[tokio::test]
async fn test_connect_instance() {
    let (server, provider) = setup().await;

    Mock::given(method("POST"))
        .and(path("/instance/connect"))
        .and(header("apikey", "inst-token"))
        .and(body_json(serde_json::json!({
            "instanceName": "instancia-1",
            "webhookUrl": "http://webhook.url",
            "subscribe": ["MESSAGE", "CONNECTION"],
            "immediate": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let token = SecretString::from("inst-token".to_string());
    let webhook = WebhookConfig {
        url: "http://webhook.url".to_string(),
        subscribe: vec!["MESSAGE".to_string(), "CONNECTION".to_string()],
    };
    let res = provider
        .connect_instance("instancia-1", &token, &webhook)
        .await;
    assert!(res.is_ok());
}

#[tokio::test]
async fn test_disconnect_instance() {
    let (server, provider) = setup().await;

    Mock::given(method("DELETE"))
        .and(path("/instance/logout"))
        .and(header("apikey", "inst-token"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let token = SecretString::from("inst-token".to_string());
    let res = provider.disconnect_instance("instancia-1", &token).await;
    assert!(res.is_ok());
}

#[tokio::test]
async fn test_reconnect_instance() {
    let (server, provider) = setup().await;

    Mock::given(method("POST"))
        .and(path("/instance/reconnect"))
        .and(header("apikey", "inst-token"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let token = SecretString::from("inst-token".to_string());
    let res = provider.reconnect_instance("instancia-1", &token).await;
    assert!(res.is_ok());
}

#[tokio::test]
async fn test_get_qr_code() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    // Cenário 1: QR code direto na raiz na chave "code"
    Mock::given(method("GET"))
        .and(path("/instance/qr"))
        .and(header("apikey", "inst-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "code": "qr-code-direct"
        })))
        .mount(&server)
        .await;

    let qr = provider.get_qr_code("instancia-1", &token).await.unwrap();
    assert_eq!(qr, "qr-code-direct");

    // Cenário 2: QR code aninhado em "qrcode.code"
    server.reset().await;
    Mock::given(method("GET"))
        .and(path("/instance/qr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "qrcode": {
                "code": "qr-code-nested"
            }
        })))
        .mount(&server)
        .await;

    let qr = provider.get_qr_code("instancia-1", &token).await.unwrap();
    assert_eq!(qr, "qr-code-nested");
}

#[tokio::test]
async fn test_get_connection_state() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    // Conectado ("open" -> Connected)
    Mock::given(method("GET"))
        .and(path("/instance/status"))
        .and(header("apikey", "inst-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "state": "open"
        })))
        .mount(&server)
        .await;

    let state = provider
        .get_connection_state("instancia-1", &token)
        .await
        .unwrap();
    assert_eq!(state, ConnectionState::Connected);

    // Desconectado ("close" -> Disconnected)
    server.reset().await;
    Mock::given(method("GET"))
        .and(path("/instance/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "state": "close"
        })))
        .mount(&server)
        .await;

    let state = provider
        .get_connection_state("instancia-1", &token)
        .await
        .unwrap();
    assert_eq!(state, ConnectionState::Disconnected);
}

#[tokio::test]
async fn test_list_all_instances() {
    let (server, provider) = setup().await;

    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .and(header("apikey", "global-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [
                { "instanceName": "inst-1" },
                { "name": "inst-2" }
            ]
        })))
        .mount(&server)
        .await;

    let instances = provider.list_all_instances().await.unwrap();
    assert_eq!(instances, vec!["inst-1".to_string(), "inst-2".to_string()]);
}

#[tokio::test]
async fn test_send_text() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/send/text"))
        .and(header("apikey", "inst-token"))
        .and(body_json(serde_json::json!({
            "number": "5511999998888",
            "text": "Olá Mundo"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "key": {
                "id": "msg-id-123"
            }
        })))
        .mount(&server)
        .await;

    let res = provider
        .send_text("instancia-1", &token, "5511999998888", "Olá Mundo", false)
        .await
        .unwrap();
    assert_eq!(res.message_id, "msg-id-123");
}

#[tokio::test]
async fn test_send_media() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/send/media"))
        .and(header("apikey", "inst-token"))
        .and(body_json(serde_json::json!({
            "number": "5511999998888",
            "type": "image",
            "url": "http://media.url/image.png",
            "caption": "Minha imagem"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "key": {
                "id": "media-id-123"
            }
        })))
        .mount(&server)
        .await;

    let res = provider
        .send_media(
            "instancia-1",
            &token,
            "5511999998888",
            MediaType::Image,
            "http://media.url/image.png",
            Some("Minha imagem"),
            // P2b: nome do arquivo só vai no corpo para documento; o
            // `body_json` exato acima prova que imagem não o leva.
            Some("image.png"),
            false,
        )
        .await
        .unwrap();
    assert_eq!(res.message_id, "media-id-123");
}

#[tokio::test]
async fn test_presence_control() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/message/presence"))
        .and(header("apikey", "inst-token"))
        .and(body_json(serde_json::json!({
            "number": "5511999998888",
            "state": "recording",
            "isAudio": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let presence = provider.presence().unwrap();
    let res = presence
        .set_presence(
            "instancia-1",
            &token,
            "5511999998888",
            PresenceState::Recording,
            true,
        )
        .await;
    assert!(res.is_ok());
}

#[tokio::test]
async fn test_read_receipts() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/message/markread"))
        .and(header("apikey", "inst-token"))
        .and(body_json(serde_json::json!({
            "number": "5511999998888",
            "id": ["msg-1", "msg-2"]
        })))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let receipts = provider.read_receipts().unwrap();
    let res = receipts
        .mark_read(
            "instancia-1",
            &token,
            "5511999998888",
            &["msg-1".to_string(), "msg-2".to_string()],
        )
        .await;
    assert!(res.is_ok());
}

#[tokio::test]
async fn test_reactions() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/message/react"))
        .and(header("apikey", "inst-token"))
        .and(body_json(serde_json::json!({
            "number": "5511999998888",
            "reaction": "❤️",
            "id": "msg-123",
            "fromMe": false
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "msg-123"
        })))
        .mount(&server)
        .await;

    let reactions = provider.reactions().unwrap();
    let res = reactions
        .send_reaction(
            "instancia-1",
            &token,
            "5511999998888",
            "msg-123",
            "❤️",
            false,
        )
        .await
        .unwrap();
    assert_eq!(res.message_id, "msg-123");
}

#[tokio::test]
async fn test_media_downloader() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/message/downloadmedia"))
        .and(header("apikey", "inst-token"))
        .and(body_json(serde_json::json!({
            "message": { "imageMessage": { "url": "http://media" } }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "base64": "SGVsbG8=",
            "mimetype": "image/png"
        })))
        .mount(&server)
        .await;

    let downloader = provider.media_downloader().unwrap();
    let res = downloader
        .download_media(
            "instancia-1",
            &token,
            &serde_json::json!({ "imageMessage": { "url": "http://media" } }),
        )
        .await
        .unwrap();
    assert_eq!(res.base64, "SGVsbG8=");
    assert_eq!(res.mime_type, Some("image/png".to_string()));
}

#[tokio::test]
async fn test_profile_query() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/user/avatar"))
        .and(header("apikey", "inst-token"))
        // JID completo: só dígitos, a evolution-go prefixa `+` e o IQ estoura.
        .and(body_json(serde_json::json!({
            "number": "5511999998888@s.whatsapp.net",
            "preview": false
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "url": "http://profile-pic"
        })))
        .mount(&server)
        .await;

    let profiles = provider.profiles().unwrap();
    let res = profiles
        .get_profile_picture("instancia-1", &token, "5511999998888")
        .await
        .unwrap();
    assert_eq!(res, Some("http://profile-pic".to_string()));
}

/// P13 — a resposta REAL da evolution-go vem embrulhada em `{"data": …}`.
/// O teste de cima usa a forma sem envelope, e foi assim que a foto voltava
/// sempre vazia em produção sem nenhum teste falhar.
#[tokio::test]
async fn test_profile_query_com_envelope() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/user/avatar"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": { "profilePictureUrl": "https://pps.whatsapp.net/foto" },
            "message": "success"
        })))
        .mount(&server)
        .await;

    let profiles = provider.profiles().unwrap();
    let res = profiles
        .get_profile_picture("instancia-1", &token, "5511999998888")
        .await
        .unwrap();
    assert_eq!(res, Some("https://pps.whatsapp.net/foto".to_string()));
}

/// P13 — URL vazia é "sem foto", não uma foto de endereço vazio.
#[tokio::test]
async fn test_profile_query_url_vazia_e_sem_foto() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("POST"))
        .and(path("/user/avatar"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": { "url": "" }
        })))
        .mount(&server)
        .await;

    let profiles = provider.profiles().unwrap();
    let res = profiles
        .get_profile_picture("instancia-1", &token, "5511999998888")
        .await
        .unwrap();
    assert_eq!(res, None);
}

#[tokio::test]
async fn test_set_advanced_settings() {
    let (server, provider) = setup().await;
    let token = SecretString::from("inst-token".to_string());

    Mock::given(method("PUT"))
        .and(path("/instance/inst-uuid-1/advanced-settings"))
        .and(header("apikey", "inst-token"))
        .and(body_json(serde_json::json!({
            "alwaysOnline": true,
            "readMessages": false,
            "rejectCall": true,
            "msgRejectCall": "Desculpe, não aceito chamadas.",
            "ignoreGroups": false,
            "ignoreStatus": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let adv = provider.advanced_settings().unwrap();
    let settings = AdvancedSettings {
        always_online: true,
        read_messages: false,
        reject_call: true,
        msg_reject_call: "Desculpe, não aceito chamadas.".to_string(),
        ignore_groups: false,
        ignore_status: true,
    };
    let res = adv
        .set_advanced_settings("inst-uuid-1", &token, settings)
        .await;
    assert!(res.is_ok());
}

// ---------------------------------------------------------------------------
// Ramos de fallback/erro/retry — cobrem os caminhos secundários do provider que
// os testes de caminho feliz acima não exercitam.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_create_instance_token_no_campo_raiz() {
    // Sem `instance.token`; o token vem do campo `token` na raiz da resposta.
    let (server, provider) = setup().await;
    Mock::given(method("POST"))
        .and(path("/instance/create"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "instance": { "instanceName": "inst-x" },
            "token": "token-raiz"
        })))
        .mount(&server)
        .await;

    let res = provider.create_instance("inst-x", None).await.unwrap();
    assert_eq!(res.instance_token, "token-raiz");
}

#[tokio::test]
async fn test_create_instance_token_no_hash_string() {
    // `hash` como string simples é usado quando não há `token`.
    let (server, provider) = setup().await;
    Mock::given(method("POST"))
        .and(path("/instance/create"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "instance": { "instanceName": "inst-x" },
            "hash": "hash-como-string"
        })))
        .mount(&server)
        .await;

    let res = provider.create_instance("inst-x", None).await.unwrap();
    assert_eq!(res.instance_token, "hash-como-string");
}

#[tokio::test]
async fn test_create_instance_token_no_hash_objeto_apikey() {
    // `hash` como objeto `{ "apikey": ... }` (formato de versões novas da Evolution).
    let (server, provider) = setup().await;
    Mock::given(method("POST"))
        .and(path("/instance/create"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "instance": { "instanceName": "inst-x" },
            "hash": { "apikey": "apikey-do-hash" }
        })))
        .mount(&server)
        .await;

    let res = provider.create_instance("inst-x", None).await.unwrap();
    assert_eq!(res.instance_token, "apikey-do-hash");
}

#[tokio::test]
async fn test_create_instance_fallback_para_token_gerado() {
    // Sem token/hash na resposta: cai no token gerado localmente (custom_token aqui).
    let (server, provider) = setup().await;
    Mock::given(method("POST"))
        .and(path("/instance/create"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "instance": { "instanceName": "inst-x" }
        })))
        .mount(&server)
        .await;

    let custom = SecretString::from("token-local".to_string());
    let res = provider
        .create_instance("inst-x", Some(&custom))
        .await
        .unwrap();
    assert_eq!(res.instance_token, "token-local");
}

#[tokio::test]
async fn test_create_instance_erro_api() {
    // Status != 2xx → ok_or_api devolve ProviderApi.
    let (server, provider) = setup().await;
    Mock::given(method("POST"))
        .and(path("/instance/create"))
        .respond_with(ResponseTemplate::new(500).set_body_string("erro interno"))
        .mount(&server)
        .await;

    let err = provider.create_instance("inst-x", None).await.unwrap_err();
    assert!(matches!(
        err,
        MessagingProviderError::ProviderApi { status: 500, .. }
    ));
}

#[tokio::test]
async fn test_get_qr_code_base64_na_raiz() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("GET"))
        .and(path("/instance/qr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "base64": "b64-raiz"
        })))
        .mount(&server)
        .await;

    let qr = provider.get_qr_code("inst", &token).await.unwrap();
    assert_eq!(qr, "b64-raiz");
}

#[tokio::test]
async fn test_get_qr_code_base64_aninhado() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("GET"))
        .and(path("/instance/qr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "qrcode": { "base64": "b64-aninhado" }
        })))
        .mount(&server)
        .await;

    let qr = provider.get_qr_code("inst", &token).await.unwrap();
    assert_eq!(qr, "b64-aninhado");
}

#[tokio::test]
async fn test_get_qr_code_sem_codigo_retorna_erro() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("GET"))
        .and(path("/instance/qr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .mount(&server)
        .await;

    let err = provider.get_qr_code("inst", &token).await.unwrap_err();
    assert!(matches!(err, MessagingProviderError::Deserialization(_)));
}

#[tokio::test]
async fn test_get_connection_state_connecting_e_unknown() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());

    Mock::given(method("GET"))
        .and(path("/instance/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "state": "connecting"
        })))
        .mount(&server)
        .await;
    assert_eq!(
        provider.get_connection_state("i", &token).await.unwrap(),
        ConnectionState::Connecting
    );

    server.reset().await;
    Mock::given(method("GET"))
        .and(path("/instance/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "state": "estado-esquisito"
        })))
        .mount(&server)
        .await;
    assert_eq!(
        provider.get_connection_state("i", &token).await.unwrap(),
        ConnectionState::Unknown
    );
}

#[tokio::test]
async fn test_list_all_instances_array_na_raiz_e_vazio() {
    let (server, provider) = setup().await;

    // Array direto na raiz (sem envelope "data").
    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            { "name": "somente-name" }
        ])))
        .mount(&server)
        .await;
    let nomes = provider.list_all_instances().await.unwrap();
    assert_eq!(nomes, vec!["somente-name".to_string()]);

    // Resposta sem array → lista vazia.
    server.reset().await;
    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "outro": 1 })))
        .mount(&server)
        .await;
    assert!(provider.list_all_instances().await.unwrap().is_empty());
}

#[tokio::test]
async fn test_send_text_id_na_raiz() {
    // Resposta com `id` na raiz (sem `key`).
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": "id-raiz" })),
        )
        .mount(&server)
        .await;

    let res = provider
        .send_text("i", &token, "5511", "oi", false)
        .await
        .unwrap();
    assert_eq!(res.message_id, "id-raiz");
}

#[tokio::test]
async fn test_send_text_retry_apos_5xx_e_sucesso() {
    // Primeiro 503 (server error → retentável), depois 200 com sucesso.
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "key": { "id": "apos-retry" }
        })))
        .mount(&server)
        .await;

    let res = provider
        .send_text("i", &token, "5511", "oi", false)
        .await
        .unwrap();
    assert_eq!(res.message_id, "apos-retry");
}

#[tokio::test]
async fn test_send_text_esgota_retries_retorna_erro() {
    // Todas as tentativas retornam 503 → esgota e devolve erro de rede.
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;

    let err = provider
        .send_text("i", &token, "5511", "oi", false)
        .await
        .unwrap_err();
    assert!(matches!(err, MessagingProviderError::Network(_)));
}

#[tokio::test]
async fn test_send_text_erro_4xx_nao_retenta() {
    // 400 não é server_error nem 429 → vai direto ao ok_or_api → ProviderApi.
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .respond_with(ResponseTemplate::new(400).set_body_string("numero invalido"))
        .mount(&server)
        .await;

    let err = provider
        .send_text("i", &token, "5511", "oi", false)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        MessagingProviderError::ProviderApi { status: 400, .. }
    ));
}

#[tokio::test]
async fn test_send_media_id_na_raiz() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/media"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": "media-raiz" })),
        )
        .mount(&server)
        .await;

    let res = provider
        .send_media(
            "i",
            &token,
            "5511",
            MediaType::Document,
            "http://u/doc.pdf",
            None,
            None,
            false,
        )
        .await
        .unwrap();
    assert_eq!(res.message_id, "media-raiz");
}

/// P2b — documento leva `filename` no corpo; sem legenda, nada de `caption`.
#[tokio::test]
async fn test_send_media_documento_leva_filename() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/media"))
        .and(body_json(serde_json::json!({
            "number": "5511",
            "type": "document",
            "url": "http://u/doc.pdf",
            "filename": "contrato.pdf"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": "doc-1" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let res = provider
        .send_media(
            "i",
            &token,
            "5511",
            MediaType::Document,
            "http://u/doc.pdf",
            None,
            Some("contrato.pdf"),
            false,
        )
        .await
        .unwrap();
    assert_eq!(res.message_id, "doc-1");
}

/// P2b — áudio não leva `filename` nem `caption` quando não há legenda.
#[tokio::test]
async fn test_send_media_audio_sem_filename() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/media"))
        .and(body_json(serde_json::json!({
            "number": "5511",
            "type": "audio",
            "url": "http://u/a.m4a"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": "aud-1" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let res = provider
        .send_media(
            "i",
            &token,
            "5511",
            MediaType::Audio,
            "http://u/a.m4a",
            None,
            Some("audio.m4a"),
            false,
        )
        .await
        .unwrap();
    assert_eq!(res.message_id, "aud-1");
}

#[tokio::test]
async fn test_send_media_esgota_retries_retorna_erro() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/media"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let err = provider
        .send_media(
            "i",
            &token,
            "5511",
            MediaType::Video,
            "http://u/v.mp4",
            None,
            None,
            false,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, MessagingProviderError::Network(_)));
}

#[tokio::test]
async fn test_get_profile_picture_prioriza_profile_picture_url() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/user/avatar"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "profilePictureUrl": "http://foto-principal",
            "url": "http://foto-alternativa"
        })))
        .mount(&server)
        .await;

    let res = provider
        .get_profile_picture("i", &token, "5511")
        .await
        .unwrap();
    assert_eq!(res, Some("http://foto-principal".to_string()));
}

#[tokio::test]
async fn test_get_profile_picture_status_nao_sucesso_retorna_none() {
    // Erro do cliente (4xx) no endpoint de avatar: não há foto a buscar.
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/user/avatar"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let res = provider
        .get_profile_picture("i", &token, "5511")
        .await
        .unwrap();
    assert_eq!(res, None);
}

/// Monta o `/user/avatar` com a resposta dada e consulta a foto.
async fn avatar_com_resposta(
    resposta: ResponseTemplate,
) -> Result<Option<String>, MessagingProviderError> {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/user/avatar"))
        .respond_with(resposta)
        .mount(&server)
        .await;
    provider.get_profile_picture("i", &token, "5511").await
}

/// A resposta REAL da evolution-go 0.7.3: o `types.ProfilePictureInfo` do
/// whatsmeow (tag `json:"url"`) dentro do envelope `{"message", "data"}`.
#[tokio::test]
async fn test_avatar_resposta_real_da_evolution_go() {
    let res = avatar_com_resposta(ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "message": "success",
        "data": {
            "url": "https://pps.whatsapp.net/v/t61.24694-24/foto.jpg?oh=x&oe=y",
            "id": "1712345678",
            "type": "image",
            "direct_path": "/v/t61.24694-24/foto.jpg",
            "hash": null
        }
    })))
    .await
    .unwrap();
    assert_eq!(
        res,
        Some("https://pps.whatsapp.net/v/t61.24694-24/foto.jpg?oh=x&oe=y".to_string())
    );
}

/// A documentação pública mostra o campo com o nome Go (`URL`): aceito também.
#[tokio::test]
async fn test_avatar_aceita_url_maiuscula_da_documentacao() {
    let res = avatar_com_resposta(ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "message": "success",
        "data": { "URL": "https://pps.whatsapp.net/foto", "ID": "1", "Type": "image" }
    })))
    .await
    .unwrap();
    assert_eq!(res, Some("https://pps.whatsapp.net/foto".to_string()));
}

/// `profilePictureUrl` vazio não esconde a `url` preenchida.
#[tokio::test]
async fn test_avatar_profile_picture_url_vazia_cai_na_url() {
    let res = avatar_com_resposta(ResponseTemplate::new(200).set_body_json(
        serde_json::json!({ "data": { "profilePictureUrl": "", "url": "https://pps.whatsapp.net/f" } }),
    ))
    .await
    .unwrap();
    assert_eq!(res, Some("https://pps.whatsapp.net/f".to_string()));
}

/// `data: null` é "sem foto", não erro.
#[tokio::test]
async fn test_avatar_data_nula_e_sem_foto() {
    let res = avatar_com_resposta(
        ResponseTemplate::new(200)
            .set_body_json(serde_json::json!({ "message": "success", "data": null })),
    )
    .await
    .unwrap();
    assert_eq!(res, None);
}

/// Contato sem foto ou com a foto oculta: a evolution-go responde 500 com a
/// mensagem do whatsmeow — é "sem foto", não falha.
#[tokio::test]
async fn test_avatar_500_sem_foto_ou_oculta_e_sem_foto() {
    for mensagem in [
        "that user or group does not have a profile picture",
        "the user has hidden their profile picture from you",
        "no profile picture found",
    ] {
        let res = avatar_com_resposta(
            ResponseTemplate::new(500).set_body_json(serde_json::json!({ "error": mensagem })),
        )
        .await
        .unwrap();
        assert_eq!(res, None, "{mensagem}");
    }
}

/// Instância desconectada ou IQ estourado: falha passageira, devolve erro para
/// o worker NÃO carimbar o contato como verificado.
#[tokio::test]
async fn test_avatar_500_transitorio_e_erro() {
    for mensagem in [
        "client is not connected to WhatsApp",
        "client is not logged in to WhatsApp",
        "info query timed out",
    ] {
        let err = avatar_com_resposta(
            ResponseTemplate::new(500).set_body_json(serde_json::json!({ "error": mensagem })),
        )
        .await
        .unwrap_err();
        match err {
            MessagingProviderError::ProviderApi { status, body } => {
                assert_eq!(status, 500);
                // O corpo do provedor (que pode citar o número) não vaza.
                assert!(!body.contains("5511"));
            }
            outro => panic!("esperava ProviderApi para '{mensagem}', veio {outro:?}"),
        }
    }
}

/// 4xx que não fala da foto (limite de taxa, prazo, chave recusada): erro,
/// para o worker NÃO carimbar o contato como verificado.
#[tokio::test]
async fn test_avatar_4xx_passageiro_ou_de_chave_e_erro() {
    for status in [401u16, 403, 408, 429] {
        let err = avatar_com_resposta(
            ResponseTemplate::new(status).set_body_json(serde_json::json!({ "error": "x" })),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, MessagingProviderError::ProviderApi { status: s, .. } if s == status),
            "{status}: {err:?}"
        );
    }
}

/// O `/user/avatar` recebe o JID completo: só dígitos, a evolution-go prefixa
/// `+` e o IQ estoura em 75 s.
#[tokio::test]
async fn test_avatar_envia_jid_completo() {
    for numero in [
        "5511999998888",
        "+5511999998888",
        "5511999998888@s.whatsapp.net",
    ] {
        let (server, provider) = setup().await;
        let token = SecretString::from("t".to_string());
        Mock::given(method("POST"))
            .and(path("/user/avatar"))
            .and(body_json(serde_json::json!({
                "number": "5511999998888@s.whatsapp.net",
                "preview": false
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": "success",
                "data": { "url": "https://pps.whatsapp.net/v/foto.jpg" }
            })))
            .expect(1)
            .mount(&server)
            .await;
        let res = provider
            .get_profile_picture("i", &token, numero)
            .await
            .unwrap();
        assert_eq!(
            res.as_deref(),
            Some("https://pps.whatsapp.net/v/foto.jpg"),
            "{numero}"
        );
    }
}

/// Provedor fora do ar: erro de rede, não "sem foto".
#[tokio::test]
async fn test_avatar_provedor_fora_do_ar_e_erro_de_rede() {
    // Não dá para usar `drop(MockServer)`: o wiremock devolve o servidor ao
    // pool, que continua escutando e responde 404 (viraria "sem foto"). Uma
    // porta reservada e liberada em seguida garante conexão recusada.
    let porta = {
        let ouvinte = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        ouvinte.local_addr().unwrap().port()
    };
    let provider = EvolutionProvider::new(
        format!("http://127.0.0.1:{porta}"),
        SecretString::from("global-key".to_string()),
    );
    let token = SecretString::from("t".to_string());
    let err = provider
        .get_profile_picture("i", &token, "5511")
        .await
        .unwrap_err();
    assert!(matches!(err, MessagingProviderError::Network(_)));
}

#[tokio::test]
async fn test_send_reaction_fallback_para_message_id() {
    // Resposta sem id/key → usa o próprio message_id enviado como resultado.
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/message/react"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .mount(&server)
        .await;

    let reactions = provider.reactions().unwrap();
    let res = reactions
        .send_reaction("i", &token, "5511", "msg-original", "👍", true)
        .await
        .unwrap();
    assert_eq!(res.message_id, "msg-original");
}

/// Uma Evolution que aceita a conexão e NUNCA responde não pode pendurar o
/// chamador para sempre: sem timeout no cliente HTTP, o handler RPC do
/// `data_whatsapp` ficaria preso indefinidamente (e as tasks se acumulariam a cada
/// reenvio do worker, que desiste em 5s). O teste cobra o teto de tempo.
#[tokio::test]
async fn envio_com_provedor_pendurado_falha_por_timeout() {
    // Arrange: teto curto para o teste não esperar os 60s de produção.
    std::env::set_var("SMARTCORE_EVOLUTION_HTTP_TIMEOUT_SECS", "1");
    let server = MockServer::start().await;
    let provider =
        EvolutionProvider::new(server.uri(), SecretString::from("global-key".to_string()));
    std::env::remove_var("SMARTCORE_EVOLUTION_HTTP_TIMEOUT_SECS");

    // Provedor que demora MUITO mais que o teto configurado.
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(std::time::Duration::from_secs(30))
                .set_body_json(serde_json::json!({})),
        )
        .mount(&server)
        .await;

    let token = SecretString::from("t".to_string());
    let inicio = std::time::Instant::now();

    // Act
    let err = provider
        .send_text("i", &token, "5511999998888", "oi", false)
        .await
        .unwrap_err();

    // Assert: erro de rede (timeout) e não espera de 30s.
    assert!(
        matches!(err, MessagingProviderError::Network(_)),
        "esperado Network(timeout), obteve: {err:?}"
    );
    assert!(
        inicio.elapsed() < std::time::Duration::from_secs(15),
        "a chamada deveria ter sido cortada pelo timeout, levou {:?}",
        inicio.elapsed()
    );
}

#[tokio::test]
async fn test_delete_instance_erro_api() {
    let (server, provider) = setup().await;
    Mock::given(method("DELETE"))
        .and(path("/instance/delete/inst"))
        .respond_with(ResponseTemplate::new(404).set_body_string("nao existe"))
        .mount(&server)
        .await;

    let err = provider.delete_instance("inst").await.unwrap_err();
    assert!(matches!(
        err,
        MessagingProviderError::ProviderApi { status: 404, .. }
    ));
}

#[tokio::test]
async fn test_send_text_formato_da_evolution_go() {
    // O formato real: envelope `data` com o `MessageInfo` do whatsmeow.
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": "success",
            "data": {
                "Info": { "ID": "3EB0C767D82B6A9E2A1F", "Chat": "558897141275@s.whatsapp.net" },
                "Message": { "conversation": "oi" }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let res = provider
        .send_text("i", &token, "5511", "oi", false)
        .await
        .unwrap();
    assert_eq!(res.message_id, "3EB0C767D82B6A9E2A1F");
}

#[tokio::test]
async fn test_send_text_aceito_sem_id_nao_falha_nem_reenvia() {
    // 2xx sem id: a mensagem saiu. Falhar aqui fazia o worker reenviar, e o
    // cliente recebia a mesma mensagem quatro vezes.
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "message": "success", "data": {} })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let res = provider
        .send_text("i", &token, "5511", "oi", false)
        .await
        .unwrap();
    assert_eq!(res.message_id, "");
}

#[tokio::test]
async fn test_send_media_formato_da_evolution_go() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/media"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": "success",
            "data": { "Info": { "ID": "MIDIA-1" } }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let res = provider
        .send_media(
            "i",
            &token,
            "5511",
            MediaType::Image,
            "https://exemplo/x.png",
            None,
            None,
            false,
        )
        .await
        .unwrap();
    assert_eq!(res.message_id, "MIDIA-1");
}

/// O selo só vai no corpo quando pedido; o `body_json` exato de
/// `test_send_media` prova que o envio comum não o leva.
#[tokio::test]
async fn test_send_media_encaminhada_leva_forwarding_score() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/media"))
        .and(body_json(serde_json::json!({
            "number": "5511",
            "type": "image",
            "url": "https://exemplo/x.png",
            "forwardingScore": 1
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": "success",
            "data": { "Info": { "ID": "MIDIA-2" } }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let res = provider
        .send_media(
            "i",
            &token,
            "5511",
            MediaType::Image,
            "https://exemplo/x.png",
            None,
            None,
            true,
        )
        .await
        .unwrap();
    assert_eq!(res.message_id, "MIDIA-2");
}

/// O `body_json` exato de `test_send_text` prova que o texto comum não o leva.
#[tokio::test]
async fn test_send_text_encaminhado_leva_forwarding_score() {
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/send/text"))
        .and(body_json(serde_json::json!({
            "number": "5511",
            "text": "oi",
            "forwardingScore": 1
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": "success",
            "data": { "Info": { "ID": "TEXTO-1" } }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let res = provider
        .send_text("i", &token, "5511", "oi", true)
        .await
        .unwrap();
    assert_eq!(res.message_id, "TEXTO-1");
}

#[tokio::test]
async fn test_media_downloader_formato_da_evolution_go() {
    // Envelope `data` com data URL no lugar do base64 puro.
    let (server, provider) = setup().await;
    let token = SecretString::from("t".to_string());
    Mock::given(method("POST"))
        .and(path("/message/downloadmedia"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": "success",
            "data": { "base64": "data:audio/ogg; codecs=opus;base64,T2xh", "timestamp": "" }
        })))
        .mount(&server)
        .await;

    let res = provider
        .media_downloader()
        .unwrap()
        .download_media(
            "i",
            &token,
            &serde_json::json!({ "audioMessage": { "URL": "u" } }),
        )
        .await
        .unwrap();
    assert_eq!(res.base64, "T2xh");
    assert_eq!(res.mime_type.as_deref(), Some("audio/ogg"));
}

/// `aparelho_vinculado` lê o `jid` do `/instance/all`: é o que separa uma sessão
/// pareada em reconexão de um QR que nunca foi lido. A reconciliação só apaga
/// instância SEM aparelho vinculado.
#[tokio::test]
async fn test_aparelho_vinculado_le_o_jid_da_listagem() {
    let (server, provider) = setup().await;

    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [
                {
                    "id": "47b63c55-ed20-402d-99d4-67a88ef36378",
                    "name": "pareada",
                    "jid": "5500000000000:1@s.whatsapp.net",
                    "connected": false
                },
                { "id": "outra-id", "name": "nunca-pareada", "jid": "", "connected": true }
            ],
            "message": "success"
        })))
        .mount(&server)
        .await;

    assert_eq!(provider.aparelho_vinculado("pareada").await, Some(true));
    assert_eq!(
        provider.aparelho_vinculado("nunca-pareada").await,
        Some(false)
    );
    // Fora da listagem é "não sei", e quem chama trata como pareada.
    assert_eq!(provider.aparelho_vinculado("inexistente").await, None);
}

/// Listagem indisponível também é "não sei": nunca vira "sem aparelho", que
/// liberaria o cancelamento de um pareamento.
#[tokio::test]
async fn test_aparelho_vinculado_sem_listagem_e_desconhecido() {
    let (server, provider) = setup().await;

    Mock::given(method("GET"))
        .and(path("/instance/all"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    assert_eq!(provider.aparelho_vinculado("qualquer").await, None);
}
