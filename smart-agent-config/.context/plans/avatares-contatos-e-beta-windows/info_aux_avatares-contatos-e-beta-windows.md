# Documentação Auxiliar — Fotos de perfil dos contatos e beta do app Windows

Coletada em 2026-12-10, **direto da fonte** (não de documentação de terceiros):
código da evolution-go na tag `0.7.3` (a base da imagem em uso,
`ghcr.io/pwlimaverde/evolution-go-wa:0.7.3-wa2`), o swagger embutido no binário
dessa imagem e o whatsmeow no commit fixado pela 0.7.3 (`54038813c47f`).

## Libs Rust (central local `doc_dev/libs/rust/`, classificação USAR LOCAL)

### reqwest (0.12.28 no lock)
- `RequestBuilder::timeout(Duration)` define o teto de UMA requisição e
  sobrepõe o `timeout` do `Client`. Usado para dar ao `/user/avatar` um prazo
  menor que o teto geral de 60 s do cliente da Evolution.
- `reqwest::Error::is_timeout()` / `is_connect()` distinguem falha de transporte.

### tokio (1.38+)
- `tokio::sync::Semaphore` em `OnceLock` (mesmo padrão de
  `semaforo_transferencia_midia` no worker): `try_acquire()` para admissão sem
  espera e `acquire().await` para a vaga de execução. Com `&'static Semaphore`
  a permissão é `'static` e pode entrar num `tokio::spawn`.

### serde
- `#[serde(alias = "URL")]` aceita a grafia alternativa do campo sem mudar a
  serialização.

## Libs Flutter
- Nenhuma API nova: o app reaproveita o `AvatarDoContato` (operacional_module),
  que já usa `Image.network` com `errorBuilder` e cai nas iniciais.

## Serviços externos

### Evolution Go 0.7.3 — `POST /user/avatar`
- Header `apikey: <token da instância>`; body `{"number": "<telefone>", "preview": false}`.
- Handler (`pkg/user/handler/user_handler.go`): sucesso →
  `200 {"message":"success","data": <types.ProfilePictureInfo>}`; erro do
  serviço → `500 {"error": "<mensagem>"}`; validação → `400`.
- `types.ProfilePictureInfo` (whatsmeow `types/user.go`):
  `{"url": "...", "id": "...", "type": "image", "direct_path": "...", "hash": null}`
  — a tag JSON é **`url` minúscula**. A documentação pública mostra `URL`
  (nome do campo Go); o parser aceita as duas.
- Serviço (`pkg/user/service/user_service.go`): espera até **80 s** pelo IQ
  (`context.WithTimeout(80s)`); erros possíveis em `{"error": ...}`:
  - sem foto: `that user or group does not have a profile picture`,
    `the user has hidden their profile picture from you`, `no profile picture found`;
  - transitórios: `client is not connected to WhatsApp`,
    `client is not logged in to WhatsApp`, `info query timed out`,
    `websocket not connected`.
- Histórico: na 0.7.2 o pedido travava (issue upstream #176) e por isso a
  sincronização foi desligada (commits `16c51978` e `2a083e7d`). A 0.7.3 traz o
  whatsmeow novo e o prazo de 80 s no serviço.

### Evolution Go 0.7.3 — eventos de webhook
- Assinatura por lista `subscribe` (nomes em maiúscula): `PICTURE` entrega o
  evento `Picture`; `CONTACT` entrega `Contact` **e** `PushName`.
- Envelope: `{"event": "<Nome>", "data": <evento do whatsmeow serializado>, ...}`.
- `events.Picture`: `{"JID": "...@s.whatsapp.net", "Author": "...", "Timestamp": "...", "Remove": false, "PictureID": "..."}`.
- `events.Contact` (agenda do aparelho): `{"JID", "Timestamp", "Action": {"fullName", "firstName", ...}, "FromFullSync": bool}`.
  Na sincronia completa do pareamento chega um POST por item da agenda.
- `events.PushName`: `{"JID", "JIDAlt", "Message", "OldPushName", "NewPushName"}`.

### Cloudflare R2 (via `data_storage`)
- Sem mudança: `PutFile` com `content_type` e `PresignFiles` (TTL 3600 s), já
  usados pelo P6. Nenhum recurso novo (sem bucket novo).

### GitHub Actions
- `release-windows.yml`: tag `win-vX.Y.Z-beta.N` → build DEV, canal beta,
  pré-release e upload no `releases_server`. Última beta: `win-v0.2.4-beta.4`.

## Notas gerais (observabilidade e auditoria)
- Spans existentes: `contato.foto.sincronizar` (worker, campos `tenant_id`,
  `contato_id`, `resultado`, `error_code`), `BaixarFotoDoContato`
  (data_whatsapp, `resultado`), `runtime.fotos_do_quadro`.
- Métrica: `observability::usage_metrics::registrar_contato_foto(resultado)`.
- Nem a URL do CDN (carrega token) nem o telefone entram em log ou span.
- Foto de perfil não é estado crítico do 08 §4.2: sem evento de `audit_log`.
