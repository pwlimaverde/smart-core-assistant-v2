# Plano completo — Atualização do app Windows em tempo real

> Origem: conversa de 2026-12-09 (plano-base com as decisões já tomadas), reestruturado contra a
> documentação em `info_aux_atualizacao-em-tempo-real.md` e contra o código da branch
> `feature/atualizacao-em-tempo-real`.
> Canônico: `.context/plans/atualizacao-em-tempo-real.md`.

## 1. Objetivo

Pedido do dono: "a atualização automática acontece só ao abrir o app; o ideal é um campo de versão
no servidor que dispara a atualização mesmo com o app aberto, e o app fica escutando".

App: `clients/apps/smart-core-tenant` (Flutter Windows, Velopack, canal beta em
`https://releases.smartcoreassistant.com.br/feed/beta`).

Situação atual:
- checagem no boot (`lib/platform/update_checker.dart`, `splash_atualizacao.dart`,
  `auto_update_native.dart`): consulta o feed e, havendo versão, baixa, aplica e reinicia antes da
  primeira tela;
- `lib/platform/checagem_na_bandeja.dart`: a cada 4 h, e só com a janela oculta, roda a mesma
  checagem.

Com a bandeja, o app fica dias aberto, e a versão nova leva até 4 h para ser vista. Com a janela
visível, nunca é vista.

## 2. Decisão de abordagem (mantida)

Polling de 5 min (com jitter) do RPC de versão que já existe (`AdminService.GetVersaoDoApp`), com
cache de 60 s no servidor. Quando o RPC não responde, o app consulta o feed do Velopack direto, a
cada 30 min, como reserva.

O stream de atendimentos fica de fora: só existe na tela do quadro, cai na suspensão e acoplaria
release a atendimento.

**Fonte da versão:** o `installers.json` que o `releases_server` grava a cada publicação do
`release-windows.yml` (`GET /api/installers/{canal}`). Não usa banco nem migração: um campo em
tabela duplicaria o que o feed já diz e poderia divergir dele. O `releases_server` é infra
compartilhada (sobe à mão) e **não é alterado**.

Validação da decisão contra o código:
- O `releases_server` grava os `.nupkg`, depois os índices do feed e por último o
  `installers.json` (`processar_upload`). Quando o RPC mostra a versão nova, o feed já a serve.
  Não há corrida.
- `GET /api/installers/{canal}` tem rate limit de 60/min/IP. O cache de 60 s por canal com
  single-flight mantém o control_plane em ≤ 2 req/min (beta + stable), qualquer que seja o número
  de apps.
- Custo no servidor: 1 RPC por app a cada ~5 min, sem banco (ver correção C5). É desprezível.

## 3. Correções aplicadas

| # | O que mudou em relação ao plano-base | Por quê | Fonte |
|---|---|---|---|
| C1 | F1 inclui os `.fbs` gerados (`generated/fbs/admin.fbs` e `all_schemas.fbs`) além do `.proto` e dos stubs Dart (`admin.pb.dart`, `admin.pbjson.dart`; `admin.pbgrpc.dart` não muda) | O `contracts` mantém o espelho flatbuffers do proto. Sem regerar, o espelho diverge | `server/crates/contracts/generated/fbs/` (já alterado na working tree) |
| C2 | O control_plane ganha `validar_canal_de_consulta` (beta\|stable). O `validar_canal` existente fica como está | O existente aceita só `beta` porque é a regra do ticket de download. Reaproveitar recusaria `stable`, e afrouxar abriria ticket de stable | `server/apps/control_plane/src/releases.rs` l.43–52 |
| C3 | Cache com **single-flight**: o lock do canal fica segurado durante o GET | Sem isso, N pedidos no vencimento do TTL fazem N GETs. O rate limit de 60/min/IP do releases_server viraria 429 e "cache velho" à toa | `releases_server/src/lib.rs` (`LIMITE_API = 60`) |
| C4 | Canal sem publicação (`stable` hoje) devolve versão vazia, **não** erro, e também vai para o cache | O releases_server responde 200 com `{"installers": []}` quando não há `installers.json` | `ler_manifesto` (lib.rs ~l.291) |
| C5 | No runtime_api, com `canal` preenchido, **não** chamar `ListCoreSettings`. `build_atual`/`url_download`/`notas` voltam zerados nesse caminho | Senão cada app aberto faria 1 ida ao `data_postgres` a cada 5 min só para descartar o resultado. O caminho sem `canal` (cliente velho) fica intacto | `grpc_web.rs` `get_versao_do_app` ~l.6872 |
| C6 | Erros do control_plane mapeados: `Validation` → `invalid_argument`; demais → `unavailable` (o plano dizia só `unavailable`) | O cliente distingue "pedi errado" (bug, não insiste) de "servidor indisponível" (vai para a reserva) | padrão de `status_do_erro_de_release` |
| C7 | **Função nova no plugin vendorizado** `download_update(channel, allow_downgrade) -> Result<Option<String>>`, sem `StreamSink`, com bindings regerados (frb 2.12.0). O gateway Dart ganha `baixarSeHouver()` | O plugin não tem "baixar sem aplicar". A única função que só baixa usa `StreamSink`: o erro vira exceção assíncrona não tratada e o `onDone` não separa sucesso de falha | frb 2.12 (`flutter_rust_bridge.md` §2.5); `velopack.rs` do plugin |
| C8 | "Reiniciar agora" reutiliza `updateAndRestart` (com `removerIcone`/`adicionarIcone`) | `download_updates` pula o arquivo já em `packages/`, então o update vai direto ao apply. Sem rede no clique, o update falha, a faixa avisa e a versão entra pelo auto-apply na próxima abertura | velopack manager.rs ~l.414; app.rs ~l.180 |
| C9 | Single-flight no `UpdateChecker` cobre `verificar` (boot), `baixarSeHouver` (vigia) e `atualizarEReiniciar` (faixa) | `download_updates` pega lock exclusivo global; duas operações simultâneas brigariam por ele | velopack manager.rs |
| C10 | "Janela oculta" passa a ser **na bandeja** (`!IsWindowVisible`), consultado por um método novo `naBandeja` no canal `smartcore/janela`. Sem o canal (teste, outro runner), o critério volta a ser `lifecycleState == hidden` | O embedder gera `kHide` para janela **minimizada**. Sem isso, quem minimiza o app no meio de um atendimento teria o processo reiniciado sem aviso. `IsWindowVisible` é `TRUE` para minimizada e `FALSE` depois do `SW_HIDE` do X | `flutter.md` (embedder Windows); `flutter_window.cpp` |
| C11 | Versão local = `velopack.currentVersion()` quando instalado; `SMARTCORE_APP_VERSAO` só como reserva | No e2e o binário carimbado tem a versão do release, mas é empacotado como `0.0.1-e2e.N`. Em geral, quem sabe a versão instalada é o `sq.version`. A comparação com o RPC é só gatilho; quem decide é `check_for_updates` (sem downgrade) | `release-windows.yml` l.139–140 e l.287–291 |
| C12 | Sem sessão (antes do login, depois do logout) o vigia **não chama** o RPC: conta como "não respondeu" e segue a regra da reserva | Evita `UNAUTHENTICATED` a cada 5 min no servidor e o provider de token tentando renovar sem sessão | `auth_token_interceptor.dart` |
| C13 | O contador da reserva começa no boot (a checagem da subida já consultou o feed) e é medido em **tiques** (6). Com `SMARTCORE_UPDATE_INTERVALO_S=10`, a reserva roda a cada 60 s | No e2e não há login, então o RPC nunca responde e a reserva é o único caminho. Medir em tiques faz a variável de teste escalar as duas cadências | — |
| C14 | Jitter proporcional: ±10% do intervalo (5 min → 4m30s–5m30s) | Jitter fixo (ex. ±30 s) num intervalo de 10 s de teste inverteria a ordem dos tiques | — |
| C15 | Uma versão publicada só vira "tratada" depois de download ok, ou depois de o Velopack dizer "em dia" para ela. Falha de rede/feed **não** marca | Senão uma queda momentânea do feed faria a versão nova ser ignorada até a próxima publicação | — |
| C16 | A faixa antiga `AvisoVersao` (tenant_module, link "Baixar" das CoreSettings) não aparece em build do Velopack (`versaoLocal` não vazio) | Duas faixas de "versão nova" com ações diferentes confundiriam. As CoreSettings `app.windows.*` são do tempo do zip | `aviso_versao.dart`; `avisos_do_quadro.dart` l.25 |
| C17 | E2E "app aberto": feed local começa com o snapshot da v1. A v2 entra trocando o diretório pelo `outputDir` completo (o `vpk pack` da v2 no mesmo `outputDir` gera `releases.e2e.json` com as duas). O app roda com `SMARTCORE_UPDATE_INTERVALO_S=10` e `SMARTCORE_UPDATE_POLITICA=imediato` | A janela aberta pelo teste está visível. Sem `imediato`, a faixa esperaria um clique. Sem login, só a reserva do feed dispara | `release-windows.yml` l.275–346 |
| C18 | A lógica do cache no control_plane fica numa função testável sem rede (busca injetada) | Teste Rust não acessa o releases_server real | padrão dos testes de `releases.rs` |
| C19 | Chamada do tenant_module com `CallOptions(timeout: 10 s)` | O vigia não pode ficar pendurado num canal HTTP/2 meio-morto depois da suspensão | `grpc.md` |
| C20 | Fase 5 decide também o reinício **oculto** depois do update automático na bandeja: **fica fora** (pendência registrada) | Hoje o Velopack reabre o app com a janela visível, comportamento herdado da `checagem_na_bandeja`. Reabrir oculto pediria `apply_updates_and_restart_with_args` + argumento no runner, fora do pedido | velopack `apply_updates_and_restart` |

## 4. Fases

### F1 — Contrato (aditivo)

**Arquivos**
- `server/crates/contracts/schemas/queries/admin.proto`
  - `GetVersaoDoAppRequest`: `string canal = 2;` ("beta"/"stable"; vazio = caminho antigo pelas
    CoreSettings `app.<plataforma>.build/url/notas`).
  - `GetVersaoDoAppResponse`: `string versao = 4;` e `int64 publicada_em_ms = 5;`
    (0 = desconhecido).
- `server/crates/contracts/generated/fbs/admin.fbs` e `all_schemas.fbs` regerados pelo conversor
  do `contracts` (C1).
- `clients/packages/api_client/lib/src/generated/queries/admin.pb.dart` e `admin.pbjson.dart`:
  só as duas mensagens afetadas (campos 2, 4 e 5 com getters/setters/has/clear). Regerar com
  `protoc` se o gerador estiver disponível; à mão, seguir o padrão do campo vizinho.

**Critério:** `cargo check` (no CI) do `contracts`/`runtime_api`; `flutter analyze` do `api_client`.

**Observabilidade & Auditoria**
- a) Logs/traces: nenhum (só contrato).
- b) Auditoria: **sem evento de auditoria**.
- c) Sanitização: campos públicos (versão e data). Nada sensível.

### F2 — control_plane: `ConsultarVersaoPublicada`

**Arquivos:** `server/apps/control_plane/src/releases.rs` (handler + cache + testes) e
`src/main.rs` (rota registrada ao lado de `IssueReleaseDownloadTicket`).

**Contrato interno (Envelope JSON)**
- Entrada: `{"channel": "beta"}`.
- Saída: `{"channel": "beta", "version": "0.2.4-beta.4", "published_at_ms": 1765…}`.
  `version` vazia = nada publicado.
- Método de resposta: `ConsultarVersaoPublicadaReply`.

**Comportamento**
1. `validar_canal_de_consulta(canal)`: `beta|stable`, senão `AppError::Validation` (C2).
2. Cache por canal, TTL **60 s**, em `static OnceLock<tokio::sync::Mutex<HashMap<String, Entrada>>>`.
   O lock fica segurado durante o refresh (single-flight, C3).
3. Cache fresco: devolve dele (`debug`).
4. Cache vencido ou ausente: `buscar_manifesto(interna, canal)` (função existente, mesma resolução
   de `RELEASES_INTERNAL_URL` → `RELEASES_PUBLIC_URL` → padrão), depois `escolher("")`.
   - Ok: grava no cache e devolve. `info!(canal, versao, published_at_ms, "versão publicada lida do releases_server")`.
   - Ok sem instaladores: versão vazia, também cacheada (C4).
   - Falha **com** cache velho: devolve o velho e **não** renova o `lida_em` (próximo pedido tenta
     de novo). `warn!(canal, idade_s, erro = %e, "releases_server falhou; devolvendo versão em cache")`.
   - Falha **sem** cache: `AppError::Internal` → `ErrorEnvelope`.
5. Sem checagem de superusuário: metadado público. A borda (runtime_api) já exige sessão, e o
   RPC interno não expõe nada além do que o `GET /api/installers` já dá a qualquer um.

**Desenho testável (C18)**

```rust
/// O que fazer com o cache e com o resultado de uma busca. Pura: sem rede, sem relógio.
fn resolver(
    em_cache: Option<&Entrada>,
    agora: Instant,
    ttl: Duration,
    buscar: impl FnOnce() -> Result<VersaoPublicada, AppError>, // ou versão async com Future
) -> (Result<VersaoPublicada, AppError>, Option<Entrada>) { … }
```

Alternativa equivalente: `async fn consultar_com<F, Fut>(canal, buscar: F)` genérica sobre a busca,
com o cache passado por referência. O teste injeta uma busca falsa que conta chamadas.

**Testes Rust (inline `#[cfg(test)]`)**
- canal inválido (`""`, `"nightly"`) → `Validation`, sem chamar a busca;
- `beta` e `stable` aceitos;
- escolha da última por `published_at_ms` (manifesto fora de ordem);
- manifesto vazio → versão vazia (não erro);
- cache fresco não chama a busca; vencido chama;
- falha com cache velho devolve o velho; falha sem cache → `Internal`;
- single-flight: duas consultas concorrentes no cache vencido → 1 chamada à busca
  (`tokio::join!` + contador `AtomicUsize`).

**Observabilidade & Auditoria**
- a) `#[tracing::instrument(skip_all, fields(service = "control_plane", rpc = "ConsultarVersaoPublicada", traceparent = %env.traceparent, canal = tracing::field::Empty))]`.
  Registrar `canal` depois do parse. `info` no refresh, `debug` no acerto do cache, `warn` no cache
  velho. O erro sai como `ErrorEnvelope` com o `error_code` do `AppError` (Validation/Internal),
  que dá a correlação no Loki. Sem `#[instrument(err)]`: canal inválido não é falha de infra.
- b) **Sem evento de auditoria**: leitura de metadado público, sem tenant nem dado de usuário.
- c) Não lê `RELEASES_DOWNLOAD_SECRET`. A mensagem de erro de `buscar_manifesto` traz a URL
  interna do releases_server, que não tem query string nem credencial. Nenhuma PII.

### F3 — runtime_api: `GetVersaoDoApp` com `canal`

**Arquivo:** `server/apps/runtime_api/src/grpc_web.rs` (`get_versao_do_app`, ~l.6872).

**Comportamento**
1. Continua exigindo sessão (`exigir_autenticado_do_metadata`) e validando `plataforma` (só letras).
2. `canal` vazio: caminho antigo, **sem nenhuma mudança** (cliente velho não quebra).
3. `canal` preenchido:
   - `trim().to_lowercase()`; fora de `beta|stable` → `Status::invalid_argument("canal inválido")`.
   - Envelope `ConsultarVersaoPublicada` com `{"channel": canal}`, `tenant_id = nil`,
     `traceparent` do metadata, `auth_user_id` das claims, **`auth_is_superuser: false`**.
   - `self.control.call(env, Duration::from_secs(5))`. Erro de transporte → `unavailable`.
   - `kind == Error`: `Validation` → `invalid_argument`; demais → `unavailable` (C6).
   - Resposta: `versao = version`, `publicada_em_ms = published_at_ms`; `build_atual = 0`,
     `url_download = ""`, `notas = ""`. **Não** chama `ListCoreSettings` (C5).
4. Atualizar o doc-comment do método (duas fontes, por canal).

**Testes:** se houver teste de borda do `GetVersaoDoApp`, acrescentar "canal inválido →
`invalid_argument`" (não precisa de control_plane). O resto é coberto pelos testes da F2 e pelo
teste do dono.

**Observabilidade & Auditoria**
- a) Span existente `rpc = "GetVersaoDoApp"` ganha `canal` (campo `Empty` registrado depois do
  parse). `warn!(canal, erro = %e, "control_plane indisponível para ConsultarVersaoPublicada")` na
  falha de transporte. Sem log por pedido bem-sucedido: com 1 pedido a cada 5 min por app, um
  `info` viraria ruído. O span já fica no trace.
- b) **Sem evento de auditoria**: leitura de metadado público. A sessão é exigida só para a rota
  não ser anônima.
- c) Não logar claims, token, `auth_user_id` nem metadata.

### F4 — Cliente (tenant_module): `features/versao`

**Arquivos**
- `lib/src/features/versao/domain/versao_do_app.dart`: `ConsultarVersaoParameters` ganha
  `canal` (padrão `''`); `VersaoPublicada` ganha `versao` (padrão `''`) e `publicadaEmMs`
  (padrão `0`), sem quebrar `maisNovaQue`.
- `lib/src/features/versao/data/versao_datasource.dart`: envia `canal` só quando preenchido; lê
  `versao`/`publicadaEmMs`; `CallOptions(timeout: 10 s)` (C19).
- `lib/src/shared/consultar_versao_publicada.dart`: `Future<String?> consultarVersaoPublicada(String canal)`.
  Devolve `null` se o usecase não está registrado, se falhou ou se `versao` veio vazia (servidor
  sem o campo, nada publicado). Nunca devolve "em dia".
- `lib/tenant_module.dart`: `export … show consultarVersaoPublicada;`, como
  `buscarContatosDoTenant`.
- `lib/src/features/versao/presentation/aviso_versao.dart`: não renderiza quando `versaoLocal`
  não é vazio, ou seja, em build do Velopack (C16).

**Testes (`test/features/versao/versao_test.dart`)**
- datasource com `canal` → request com `canal`; resposta com `versao` → `VersaoPublicada.versao`;
- `consultarVersaoPublicada`: versão vazia → `null`; falha → `null`; ok → string;
- `AvisoVersao`: os testes atuais continuam (rodam sem `SMARTCORE_APP_VERSAO`, então
  `versaoLocal == ''`).

**Observabilidade & Auditoria**
- a) Sem log no módulo (é acessório). O vigia registra o desfecho.
- b) **Sem evento de auditoria**.
- c) Nada sensível. O token só passa pelo interceptor existente.

### F5 — Cliente (app): vigia de versão, faixa e plugin

**Arquivos**
- `clients/plugins/velopack_flutter/rust/src/api/velopack.rs`: `download_update` (C7, esboço no
  `info_aux`). Regerar `lib/src/rust/api/velopack.dart`, `frb_generated*.dart` e
  `rust/src/frb_generated.rs` com `flutter_rust_bridge_codegen generate` (2.12.0).
- `clients/apps/smart-core-tenant/windows/runner/flutter_window.cpp`: método `naBandeja` no canal
  `smartcore/janela` → `result->Success(EncodableValue(!IsWindowVisible(hwnd)))` (C10).
- `lib/platform/update_checker.dart`:
  - `VelopackGateway` ganha `Future<String?> baixarSeHouver()` (versão baixada ou `null`) e
    `Future<String> versaoInstalada()`.
  - `UpdateChecker` ganha single-flight (C9): um `Future` em voo por vez. `verificar()`,
    `baixarSeHouver()` e `aplicarEReiniciar()` passam por ele. Quem chega com uma operação em voo
    espera a mesma (ou recebe "ocupado" no caso do vigia, que tenta no próximo tique).
  - Prazo do feed (10 s) também no `baixarSeHouver` para a **checagem**. O download em si não tem
    prazo curto (pacote grande): usar um teto alto, como 10 min.
- `lib/platform/auto_update_native.dart`: implementa os dois métodos novos do gateway
  (`velopack.downloadUpdate()`, `velopack.currentVersion()`) e expõe `naBandeja()` pelo canal
  (`MissingPluginException` → `null`). Lê `SMARTCORE_UPDATE_INTERVALO_S` e
  `SMARTCORE_UPDATE_POLITICA` com a mesma justificativa de `SMARTCORE_UPDATE_FEED_URL`.
- `lib/platform/vigia_de_versao.dart` (**novo**, substitui `checagem_na_bandeja.dart` e o teste
  dele):

  ```dart
  enum EstadoDaAtualizacao { ocioso, baixando, pronta, aplicando }

  final class VigiaDeVersao extends ChangeNotifier {
    VigiaDeVersao({
      required UpdateChecker checker,
      required Future<String?> Function(String canal) consultarVersao, // tenant_module
      required bool Function() temSessao,
      required Future<bool?> Function() naBandeja,          // canal da janela; null = sem canal
      AppLifecycleState? Function()? estadoAtual,           // reserva do naBandeja
      String canal = 'beta',
      Duration intervalo = const Duration(minutes: 5),
      int tiquesDaReserva = 6,
      bool aplicarSemPerguntar = false,                     // SMARTCORE_UPDATE_POLITICA=imediato
      Random? aleatorio,                                     // jitter determinístico no teste
    });

    String? get versaoPronta;   // para a faixa
    bool get faixaVisivel;      // pronta && !adiada
    void iniciar();             // agenda o 1º tique
    void adiar();               // "Depois": esconde a faixa
    Future<void> reiniciarAgora();
    @override void dispose();   // cancela o timer
  }
  ```

  **Tique** (timer de disparo único, reagendado com `intervalo ± 10%`, C14):
  1. Com operação em voo ou estado `aplicando`, só reagenda.
  2. Com versão já `pronta`, vai para o passo 6.
  3. `versaoServidor = temSessao() ? await consultarVersao(canal) : null` (C12).
  4. `versaoServidor != null`: se for diferente da local (`versaoInstalada()`, reserva
     `SMARTCORE_APP_VERSAO`, C11) e ainda não tratada (C15), chama `checker.baixarSeHouver()`.
     Zera o contador da reserva.
  5. `versaoServidor == null`: incrementa o contador. Ao chegar em `tiquesDaReserva` (contado
     desde o boot, C13), chama `checker.baixarSeHouver()` direto (o próprio Velopack compara) e
     zera.
  6. Baixou (`versaoPronta = v`): com `aplicarSemPerguntar`, ou `await naBandeja() == true`
     (reserva: `estadoAtual() == hidden` quando o canal devolve `null`), chama
     `aplicarEReiniciar()` (remove o ícone, `updateAndRestart`, devolve o ícone se o processo não
     sair). Senão, `notifyListeners()` e a faixa aparece.
  7. "Tratada": marca a versão depois de download ok, ou quando o Velopack diz "em dia" para ela.
     Erro não marca (C15).

- `lib/platform/faixa_de_atualizacao.dart` (**novo**): widget que escuta o `VigiaDeVersao` e
  mostra, por cima do conteúdo, "Versão X pronta. Reiniciar agora / Depois".
  - "Reiniciar agora" chama `reiniciarAgora()` e mostra estado "Reiniciando…". Se voltar (falhou),
    a faixa mostra "Não foi possível reiniciar agora; a versão nova entra na próxima abertura"
    (C8).
  - "Depois" chama `adiar()`. A faixa some e a versão é aplicada no próximo tique em que a janela
    estiver na bandeja, ou na próxima abertura pelo auto-apply.
  - Usa os tokens do design system (`context.colors.infoSoft`, `AppSpacing`), no estilo do
    `AvisoVersao`.
- `lib/app.dart`: `MaterialApp.router(builder: (context, child) => FaixaDeAtualizacao(child: child!))`
  quando houver `VigiaDeVersao` registrado; senão `child`.
- `lib/bootstrap.dart`: troca `agendarChecagemNaBandeja(updateChecker)` pelo registro do
  `VigiaDeVersao` (singleton no GetIt) **depois** do `montarApp()` e só quando
  `updateChecker.suportado` e `preparar()` devolveu `null` (instalado). O 1º tique sai um
  intervalo depois do boot (a checagem da subida acabou de consultar o feed). Web: nada (o
  `auto_update_web.dart` devolve checker não suportado).
- Remover `lib/platform/checagem_na_bandeja.dart` e `test/checagem_na_bandeja_test.dart`.

**Testes Dart** (`flutter test` só no CI)
- `test/vigia_de_versao_test.dart`, com `fakeAsync` e gateway/consulta falsos:
  - tique a cada intervalo com jitter dentro de ±10%;
  - RPC devolve versão diferente → `baixarSeHouver` chamado uma vez; igual → não chama;
  - RPC `null` por 6 tiques → reserva do feed no 6º; sem sessão, o RPC não é chamado;
  - versão "tratada" não rebaixa; erro do feed não marca como tratada;
  - single-flight: tique durante `verificar()` do boot não dispara segunda operação;
  - política: `naBandeja == true` → aplica; `false` → faixa; canal `null` + `hidden` → aplica;
    `imediato` → aplica com janela visível;
  - `adiar()` esconde a faixa; o próximo tique na bandeja aplica.
- `test/faixa_de_atualizacao_test.dart` (widget): aparece com versão pronta; "Depois" esconde;
  "Reiniciar agora" chama o vigia e trata o retorno com falha.
- `test/update_checker_test.dart` (existente): single-flight entre `verificar` e
  `baixarSeHouver`.

**Observabilidade & Auditoria**
- a) `developer.log(name: 'smart_core_tenant.update')` em cada desfecho: origem (`rpc`/`feed`),
  versão do servidor, versão local, resultado (`emDia`/`baixada`/`falhou`/`ocupado`) e decisão
  (`aplicar`/`faixa`). Nada por tique sem novidade além de um `debug` curto. Sem `tracing` (é
  cliente).
- b) **Sem evento de auditoria**: ação local do app, sem estado de servidor.
- c) Não logar token, resposta gRPC crua nem caminhos com nome de usuário do Windows. A URL do
  feed é pública.

### F6 — CI / release

**Arquivo:** `.github/workflows/release-windows.yml`.

**Ensaio 2 "app aberto"** (depois do ensaio atual, com `packId` próprio `$($env:PACK_ID)E2EAberto`,
canal `e2e`):
1. `vpk pack` da `0.0.1-e2e.1` em `$outDir`; copiar `$outDir` para `$feedV1` (snapshot).
2. `vpk pack` da `0.0.1-e2e.2` no **mesmo** `$outDir`. O `releases.e2e.json` passa a listar as
   duas versões.
3. Servir `$feedServido` (cópia do `$feedV1`) com `python -m http.server` (porta própria).
4. Instalar a v1 pelo Setup `--silent`, encerrar e esperar a instância que o Setup abre (mesma
   lógica do ensaio atual com a instância única).
5. Abrir o app com `SMARTCORE_UPDATE_FEED_URL`, `SMARTCORE_UPDATE_INTERVALO_S=10` e
   `SMARTCORE_UPDATE_POLITICA=imediato`; guardar o PID.
6. Esperar 30 s: `sq.version` continua `0.0.1-e2e.1` e o PID continua vivo (boot "em dia").
7. Trocar o conteúdo de `$feedServido` pelo `$outDir` completo (índices por último, como o
   releases_server).
8. Esperar até 3 min: o **PID original encerrado**, `current\sq.version` = `0.0.1-e2e.2` e um
   processo `smart_core_tenant.exe` vivo (reaberto pelo Velopack). **O teste não reabre o app.**
9. Encerrar o app e o servidor; desinstalar (`Update.exe --uninstall` ou remover a pasta do
   packId).

Sem login, o RPC não roda. O caminho exercitado é a reserva do feed, que dispara no 6º tique
(~60 s), com single-flight, download e aplicação. A mensagem de erro diz em que passo parou
(versão lida, PID vivo, processo novo).

**Testes:** Rust (F2) e Dart (F4/F5) entram nos jobs existentes da CI.

**Observabilidade & Auditoria**
- a) `Write-Host` por passo com a versão lida e o PID; no erro, `Get-Content` do log do Velopack
  (`%LocalAppData%\<packId>\velopack.log`), se existir.
- b) **Sem evento de auditoria**.
- c) O ensaio não usa `RELEASES_UPLOAD_TOKEN` nem outro secret; o feed é local.

### F7 — Entrega

1. `dart format` + `flutter analyze` locais nos pacotes tocados (sem testes nem build locais).
2. Branch `ci/atualizacao-em-tempo-real` (ensaio) para validar o merge antes do push na `dev`: a
   dev deploya no push, sem gate de CI. O `release-windows.yml` roda o build, a assinatura e os
   dois e2e sem publicar.
3. PR `feature/atualizacao-em-tempo-real` → `dev`, CI verde, code review, merge `--no-ff`.
4. Deploy da dev pelo push (runtime_api + control_plane). Conferir no Grafana/Loki o
   `info` "versão publicada lida do releases_server" do control_plane depois do 1º app consultar.
5. Beta do Windows por tag `win-v0.2.4-beta.4` (base `VERSION` = 0.2.4; última publicada
   0.2.4-beta.3); conferir o SHA-256 publicado.
6. Teste do dono:
   - deixar o app **aberto e visível** na beta.4, publicar a beta.5 (ou qualquer beta seguinte) e
     ver a faixa em até ~6 min, sem reabrir; testar "Depois" e "Reiniciar agora";
   - repetir com a janela na bandeja: o app atualiza e reabre sozinho;
   - repetir com a janela **minimizada**: deve aparecer a faixa, não reiniciar.
7. Fora do escopo (do dono): tag final `win-v0.2.4`, produção, redeploy do releases_server.

**Observabilidade & Auditoria**
- a) Marcadores em `/opt/smartcore/dev/deploys.log` (painel Deploys); logs do control_plane e do
  runtime_api no Loki filtrando `rpc="ConsultarVersaoPublicada"`/`rpc="GetVersaoDoApp"`.
- b) **Sem evento de auditoria** novo.
- c) Nenhum secret novo; nenhuma chave nova em `infra/deploy/required-keys.<env>`.

## 5. Riscos e mitigação

| Risco | Mitigação |
|---|---|
| Crate `velopack` 1.2.0 (lock) diferente da 1.2.161 consultada no skip de download/auto-apply | O ensaio 2 cobre download + apply. Se o skip não existir na 1.2.0, "Reiniciar agora" só baixa de novo (mais lento, sem quebra) |
| Bindings frb regerados divergirem (codegen) | Codegen 2.12.0 exato. O ensaio compila o crate no Windows; os testes Dart não carregam a lib nativa |
| Prod sem o campo novo | Cliente cai na reserva a cada 30 min, melhor que hoje (4 h e só oculto) |
| App reiniciado na bandeja reabre visível | Pendência C20, comportamento atual mantido |
| Muitos apps × rate limit do releases_server | Cache 60 s + single-flight: ≤ 2 req/min do control_plane |
| Download grande em rede ruim | O download roda no pool do FRB, sem prazo curto. Falha não marca "tratada" e tenta no próximo tique |

## 6. Critérios de aceite

1. App beta aberto e visível vê versão nova em ≤ ~6 min (5 min ± jitter + cache 60 s) e mostra
   a faixa sem ser reaberto.
2. "Reiniciar agora" aplica e reabre na versão nova; "Depois" esconde a faixa.
3. Com a janela na bandeja, aplica e reinicia sozinho; minimizada, mostra a faixa.
4. Sem login ou com servidor sem o campo, a reserva do feed atualiza em ≤ 30 min.
5. Cliente velho (sem `canal`) recebe o mesmo `GetVersaoDoApp` de antes.
6. Ensaio 2 do `release-windows.yml` verde: o PID original encerra e `sq.version` = v2 sem
   reabertura pelo teste.
7. Testes Rust (F2) e Dart (F4/F5) verdes no CI.
