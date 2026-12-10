# Documentação Auxiliar — Atualização do app Windows em tempo real

> Gerado em: 2026-12-09
> Plano canônico: `.context/plans/atualizacao-em-tempo-real.md`
> Plano completo: `.context/plans/atualizacao-em-tempo-real/plano_completo_atualizacao-em-tempo-real.md`

Referência permanente para a implementação. Cada item diz de onde veio: central local
(`doc_dev/libs/…`, com data), código do repositório (caminho e linha) ou pesquisa externa.

---

## 0. Triagem da central local (etapa 2a)

| Lib | Stack | Versão no projeto | Doc local | Estado | Motivo |
|---|---|---|---|---|---|
| velopack (crate) | rust | 1.2.0 (`clients/plugins/velopack_flutter/rust/Cargo.lock`) | `doc_dev/libs/rust/velopack.md` (2026-12-08) | **ATUALIZADO** nesta sessão (2026-12-09) | Faltavam download em 2º plano, lock global e auto-apply. Fatos vieram da pesquisa já feita (fonte abaixo); Context7 não foi usado |
| flutter_rust_bridge | flutter | 2.12.0 (fixada) | `doc_dev/libs/flutter/flutter_rust_bridge.md` (2026-05-31, dizia 2.0.0) | **ATUALIZADO** nesta sessão (seção 2.5) | Versão divergente e faltava o comportamento de `StreamSink` + `Result` |
| reqwest | rust | 0.12.28 (transitiva) | `doc_dev/libs/rust/reqwest.md` (2026-09-06) | USAR LOCAL | Só `Client::builder().timeout`, `get().send()`, `json()` — o mesmo uso que já existe em `releases.rs`. Verificação de 94 dias, dentro da tolerância para APIs estáveis |
| tokio | rust | 1.x | `doc_dev/libs/rust/tokio.md` (2026-10-01) | USAR LOCAL | `tokio::sync::Mutex` e `tokio::time::Instant` |
| axum | rust | 0.7.5 / 0.8 | `doc_dev/libs/rust/axum.md` (2026-06-20) | USAR LOCAL (não muda) | O `releases_server` (axum) **não é alterado**; só lido como referência |
| grpc (Dart) | flutter | ^5.x | `doc_dev/libs/flutter/grpc.md` (2026-06-18) | USAR LOCAL, com ressalva | Só chamada unária com `CallOptions(timeout:)`, já usada em dezenas de pontos. Verificação vencida (> 90 dias): atualizar na próxima tarefa que mexer em canal ou interceptor |
| flutter (embedder Windows) | flutter | estável do projeto | `doc_dev/libs/flutter/flutter.md`, seção "Embedder Windows: lifecycle e MethodChannel C++" (2026-12-09) | USAR LOCAL | Mapeamento `WM_SIZE`/`WM_SHOWWINDOW` → `AppLifecycleState` |

Context7 não foi chamado: as duas libs que precisavam de atualização tinham os fatos levantados pela
pesquisa da sessão, e a central foi corrigida à mão com a fonte.

---

## Libs Rust

### velopack 1.2.0 (crate) — `doc_dev/libs/rust/velopack.md` (2026-12-09)

Fonte: leitura do código do `UpdateManager` na tag 1.2.161 do repositório `velopack/velopack`
(`src/lib-rust/src/manager.rs`, `src/lib-rust/src/app.rs`). O `Cargo.lock` do plugin resolve a crate
**1.2.0**, então o ensaio `ci/release-windows-*` precisa confirmar o mesmo comportamento.

- **`download_updates` pula o download se `packages/{FileName}` já existe** (manager.rs ~l.414).
  O checksum só é verificado no arquivo `.partial`, antes do rename. Chamar de novo para uma versão
  já baixada custa só a checagem do feed.
- **`download_updates` pega lock exclusivo global** da instalação. Duas chamadas concorrentes no
  mesmo processo (checagem do boot e vigia) disputam o lock, então o Dart precisa serializar
  (single-flight).
- **`apply_updates_and_restart(&UpdateInfo)`** só precisa do pacote em `packages/`. Dispara o
  `Update.exe` esperando o PID e chama `exit(0)` (no Windows, `ExitProcess`): destrutores do runner
  não rodam.
- **`VelopackApp::build().run()` com `auto_apply = true`** (padrão, é o que o plugin usa em
  `init_app`) aplica um pacote pendente na próxima abertura (app.rs ~l.180), exceto quando o
  processo foi reaberto pelo próprio Velopack (`VELOPACK_RESTART`). Se a pessoa baixou e saiu pelo
  menu "Sair", a versão nova entra na próxima abertura, sem rede.
- **API do plugin vendorizado** (`clients/plugins/velopack_flutter/rust/src/api/velopack.rs`):
  - `is_update_available(channel, allow_downgrade) -> Result<bool>`
  - `get_latest_update_info(...) -> Result<Option<UpdateInfo>>`
  - `current_version() -> Result<String>`
  - `check_and_download_updates_with_progress(StreamSink<i16>, ...) -> Result<Option<UpdateInfo>>`.
    **Inadequada** para download em segundo plano com tratamento de erro (ver frb abaixo).
  - `update_and_restart(...)`: checa, baixa (pula se já baixado) e aplica.
  - Não existe função "só baixar, sem sink". O plano cria uma.

Esboço da função nova (Rust, plugin vendorizado):

```rust
/// Baixa a versão nova, se houver, sem aplicar. Devolve a versão baixada
/// (`None` = em dia). Sem StreamSink: o `Err` chega ao Dart como exceção do Future.
pub fn download_update(
    channel: Option<String>,
    allow_downgrade: Option<bool>,
) -> Result<Option<String>> {
    let um = get_update_manager(channel, allow_downgrade)?;
    match um.check_for_updates()? {
        UpdateCheck::UpdateAvailable(updates) => {
            um.download_updates(&updates, None)?;
            Ok(Some(updates.TargetFullRelease.Version.clone()))
        }
        _ => Ok(None),
    }
}
```

> Conferir o nome do campo (`TargetFullRelease.Version`) no `UpdateInfo` da 1.2.0 ao implementar:
> o `velopack` expõe os campos em PascalCase (espelho do .NET).

Depois de mudar a API Rust, regerar os bindings com `flutter_rust_bridge_codegen generate` (2.12.0)
na pasta do plugin, como manda o `pubspec.yaml` dele. O codegen só lê o código e não compila. A
compilação do crate acontece no ensaio do CI.

### reqwest 0.12.28 — `doc_dev/libs/rust/reqwest.md` (2026-09-06)

Uso já existente em `server/apps/control_plane/src/releases.rs` (reaproveitar como está):

```rust
static CLIENTE: OnceLock<reqwest::Client> = OnceLock::new();
CLIENTE.get_or_init(|| reqwest::Client::builder().timeout(Duration::from_secs(5)).build().unwrap_or_default());
let resp = cliente_http().get(&url).send().await?;      // erro de rede
if !resp.status().is_success() { /* 4xx/5xx, inclusive 429 do rate limit */ }
let m: ManifestoInstaladores = resp.json().await?;       // feature "json"
```

### tokio 1.x — `doc_dev/libs/rust/tokio.md` (2026-10-01)

Cache com single-flight por canal: um `tokio::sync::Mutex` segurado **durante** o refresh faz os
pedidos concorrentes esperarem o mesmo GET em vez de dispararem vários.

```rust
use std::collections::HashMap;
use std::sync::OnceLock;
use tokio::sync::Mutex;
use tokio::time::{Duration, Instant};

struct Entrada { lida_em: Instant, versao: VersaoPublicada }
static CACHE: OnceLock<Mutex<HashMap<String, Entrada>>> = OnceLock::new();

// Segurar o guard pelo await do GET serializa os refreshes. Com 2 canais e
// TTL de 60 s, a contenção é desprezível.
let mut cache = CACHE.get_or_init(Default::default).lock().await;
if let Some(e) = cache.get(canal) { if e.lida_em.elapsed() < Duration::from_secs(60) { return Ok(e.versao.clone()); } }
```

Para teste sem rede, a lógica de decisão (fresco / buscar / devolver velho / erro) fica numa função
que recebe o resultado da busca e o instante. Usar `tokio::time::pause()` em `#[tokio::test]` se
precisar avançar o relógio.

---

## Libs Flutter/Dart

### flutter_rust_bridge 2.12.0 — `doc_dev/libs/flutter/flutter_rust_bridge.md` §2.5 (2026-12-09)

- Função com `StreamSink<T>` e retorno `Result` **sem** `#[frb(stream_dart_await)]` vira
  `Stream<T>` no Dart. O `Err` não chega ao `onError`: vira **erro assíncrono não tratado**.
- O Stream **fecha quando o sink é descartado**, então `onDone` não distingue sucesso de falha.
- Funções sem `#[frb(sync)]` rodam no pool do FRB, fora da thread de UI. As chamadas bloqueantes do
  Velopack não travam a interface.
- Conclusão para o plano: download em segundo plano usa função nova **sem sink** (`Future<String?>`,
  que lança no `Err`).

### grpc (Dart) — `doc_dev/libs/flutter/grpc.md` (2026-06-18)

Chamada unária com prazo, no mesmo padrão dos datasources existentes:

```dart
final resp = await _client.getVersaoDoApp(
  proto.GetVersaoDoAppRequest(plataforma: 'windows', canal: canal),
  options: CallOptions(timeout: const Duration(seconds: 10)),
);
```

- O token entra pelo `AuthTokenInterceptor` (`clients/packages/api_client/lib/src/interceptors/
  auth_token_interceptor.dart`) via provider assíncrono, que **renova** o access se estiver vencendo.
  Não há interceptor que derrube a sessão em `UNAUTHENTICATED`: a falha só volta como erro.
- Campo novo ausente na resposta de servidor antigo: proto3 devolve `''`/`0`, sem erro. O cliente
  trata `versao == ''` como "indisponível", nunca como "em dia".

### flutter (embedder Windows) — `doc_dev/libs/flutter/flutter.md` (2026-12-09)

- `WM_SHOWWINDOW` com `wParam == FALSE` gera `kHide`; com `TRUE`, `kShow`.
- **`WM_SIZE` com `SIZE_MINIMIZED` gera `kHide`**. Sem janela visível o estado é `hidden`, então
  **minimizada e "na bandeja" dão o mesmo `AppLifecycleState.hidden`**.
- Win32: `IsWindowVisible(hwnd)` continua `TRUE` para janela minimizada (o estilo `WS_VISIBLE` não
  muda) e é `FALSE` depois de `ShowWindow(SW_HIDE)`, que é o que o X faz no runner
  (`clients/apps/smart-core-tenant/windows/runner/flutter_window.cpp`). Esse é o critério
  confiável de "na bandeja".
- Canal existente `smartcore/janela` (métodos `mostrar`, `removerIcone`, `adicionarIcone`,
  em `flutter_window.cpp` ~l.86).

---

## Serviços Externos / Internos

### releases_server (infra compartilhada, `https://releases.smartcoreassistant.com.br`) — **não é alterado**

Fonte: `server/apps/releases_server/src/lib.rs` e `docker/releases/README.md`.

#### `GET /api/installers/{canal}`
- **Auth:** nenhuma (público).
- **Rate limit:** **60 req/min por IP** (`LIMITE_API`; IP pelo `X-Forwarded-For` atrás do Caddy).
  O control_plane sai sempre do mesmo IP, então o cache de 60 s por canal é obrigatório, com
  single-flight no refresh.
- **Canais válidos:** `beta`, `stable` (`CANAIS`). Outro canal: 4xx.
- **Canal sem publicação:** `installers.json` ausente → **200 com `{"installers": []}`**
  (`ler_manifesto` devolve o default em `NotFound`). Resultado: versão vazia, sem erro.
- **Resposta:**
  ```json
  {"installers": [{"version": "0.2.4-beta.3", "file_name": "SmartCoreTenant-beta-Setup.exe",
    "sha256": "…", "size_bytes": 123, "release_notes_md": "…", "published_at_ms": 1765240740000}]}
  ```
  Tipo Rust: `release_ticket::manifesto::ManifestoInstaladores`. A última publicada sai de
  `escolher("")`, que é `max_by_key(published_at_ms)`. Republicar uma versão antiga a torna "a
  última"; o Velopack não faz downgrade, então o app só conclui "em dia".
- **Exemplo:**
  ```bash
  curl -s https://releases.smartcoreassistant.com.br/api/installers/beta | jq '.installers | max_by(.published_at_ms) | .version'
  ```

#### Ordem de gravação no `POST /upload` (`processar_upload`, lib.rs ~l.573–607)
1. instalador em `{canal}/installers/{versao}/`;
2. `.nupkg` do feed **antes** dos índices (`releases.{canal}.json`, `assets.{canal}.json`);
3. `installers.json` por último (gravação atômica: temporário + rename).

Quando o manifesto mostra a versão nova, o feed do Velopack já a serve, sem corrida entre o RPC e
o `check_for_updates`. `published_at_ms` é o horário do upload.

#### `GET /feed/{canal}/releases.{canal}.json` (feed do Velopack)
- Público, **120 req/min por IP** (`LIMITE_FEED`). O app consulta do IP do cliente, então a
  reserva de 30 min não pesa.
- É o que `check_for_updates` lê (`HttpSource` com a base `…/feed/{canal}`).

### Ambiente do control_plane
- `RELEASES_INTERNAL_URL` (de onde ler o manifesto; padrão `RELEASES_PUBLIC_URL`), depois
  `RELEASES_PUBLIC_URL`, depois `https://releases.smartcoreassistant.com.br`
  (`docker/stack/dev.env.example` ~l.260).
- A rota nova **não** usa `RELEASES_DOWNLOAD_SECRET`.

### Referência de UX: Electron `autoUpdater` / Squirrel.Windows
Fonte: documentação do Electron (`autoUpdater`, evento `update-downloaded` +
`quitAndInstall()`), o padrão dos apps Squirrel (Slack, Teams clássico, Discord):
- baixa em segundo plano, sem interromper;
- avisa quando está pronto: "Reiniciar agora / Depois";
- se a pessoa adia, aplica ao sair ou na próxima abertura.

O plano segue esse desenho. A diferença está em aplicar sozinho quando a janela está na bandeja,
política que já existe na `checagem_na_bandeja.dart`.

---

## Grupo C — Observabilidade, auditoria e vazamento (levantamento por etapa)

| Etapa | Log/trace | Auditoria | Risco de vazamento |
|---|---|---|---|
| F1 contrato | — | sem evento de auditoria | nenhum (campos públicos) |
| F2 control_plane `ConsultarVersaoPublicada` | span `#[instrument(skip_all, fields(service="control_plane", rpc="ConsultarVersaoPublicada", traceparent, canal))]`; `info` no refresh (canal, versão, `published_at_ms`); `debug` no acerto do cache; `warn` ao devolver cache velho (canal, idade, erro); erro → `ErrorEnvelope` com `error_code` do `AppError` | **sem evento de auditoria**: metadado público, só leitura, sem tenant | URL interna do releases_server aparece no texto do erro. Não tem segredo nem query string. O segredo de download não é lido |
| F3 runtime_api `GetVersaoDoApp` com `canal` | span existente (`rpc="GetVersaoDoApp"`) + campo `canal`; `warn` em falha do control_plane | sem evento de auditoria (leitura de metadado público; a sessão é exigida só para não abrir rota anônima) | não logar claims, token nem user id |
| F4 tenant_module | — (cliente) | sem evento de auditoria | nenhum |
| F5 app (vigia, faixa, plugin) | `developer.log(name: 'smart_core_tenant.update')`: tique, origem (RPC/feed), versão vista, resultado, política aplicada | sem evento de auditoria | URL do feed é pública; não logar token nem a resposta crua do gRPC |
| F6 CI | saída do PowerShell do e2e | — | o e2e não usa `RELEASES_UPLOAD_TOKEN` |
| F7 entrega | marcadores `/opt/smartcore/dev/deploys.log` (painel Deploys) | — | — |

## Notas gerais / gotchas

1. Proto → flatbuffers: o conversor do `contracts` regera `generated/fbs/admin.fbs` e
   `all_schemas.fbs` (sem `map<>`; aqui só há `string`/`int64`).
2. Proto3 é aditivo: cliente velho não manda `canal` e recebe os campos novos vazios.
   Servidor velho (prod hoje) ignora `canal` e devolve `versao` vazia, e o cliente cai na reserva.
3. `validar_canal` de `releases.rs` aceita **só `beta`** (regra do ticket de download). A consulta
   aceita `beta|stable` e precisa de validação própria, sem afrouxar a do ticket.
4. Lifecycle `hidden` inclui janela minimizada. Usar `IsWindowVisible` pelo canal para decidir
   "na bandeja".
5. `download_updates` tem lock global: uma operação Velopack por vez no processo.
6. Deploy da `dev` sai no push, junto com a CI (sem gate). Validar o merge antes num branch `ci/`.
