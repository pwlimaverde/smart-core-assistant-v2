# Documentação Auxiliar — App Windows na bandeja do sistema

> Gerado em: 2026-12-08
> Plano canônico: `.context/plans/app-windows-bandeja.md`
> Plano completo: `.context/plans/app-windows-bandeja/plano_completo_app-windows-bandeja.md`

## Triagem da central local (`smart-agent-config/doc_dev/libs/`)

| Lib / API | Stack | Doc local | Estado | Motivo |
|---|---|---|---|---|
| `flutter_local_notifications` 22.3.1 (+ `flutter_local_notifications_windows` 3.1.1) | flutter | `doc_dev/libs/flutter/flutter_local_notifications.md` (✅, verificada em 2026-09-19) | **USAR LOCAL** + leitura do código-fonte do plugin no pub cache | Versão bate com o `pubspec.lock`; verificação com 80 dias. O doc local não descreve a ativação COM, que foi lida direto no fonte. |
| Flutter (embedder Windows, `MethodChannel` C++) | flutter | `doc_dev/libs/flutter/flutter.md` (3.44.2, verificada em 2026-06-13) | **ATUALIZADA** em 2026-12-09 | Versão divergente (CI usa 3.47.9), verificação vencida e o doc não cobre o embedder Windows. O Context7 exige autenticação nesta sessão: coleta feita por WebFetch nas fontes oficiais. O doc local **não** foi alterado (escopo desta tarefa restrito a `.context/plans`); fica como pendência. |
| `velopack` (crate Rust 1.2.0, via plugin vendorizado `clients/plugins/velopack_flutter`) | rust | inexistente | **CRIADA** em 2026-12-09 (`doc_dev/libs/rust/velopack.md`) | Coleta por WebFetch no fonte oficial (`velopack/velopack`, `src/lib-rust`) e em docs.velopack.io. Doc local não criado pelo mesmo motivo acima. |
| Win32 (Shell, User32, Kernel32) | C++ do runner | não se aplica (API do SO) | Serviço externo | Microsoft Learn. |

---

## Libs Flutter

### flutter_local_notifications 22.3.1 / flutter_local_notifications_windows 3.1.1

Fonte: `doc_dev/libs/flutter/flutter_local_notifications.md` (verificada em 2026-09-19)
e o fonte do plugin em `%LOCALAPPDATA%\Pub\Cache\hosted\pub.dev\flutter_local_notifications_windows-3.1.1\src\plugin.cpp`.

- API atual com parâmetros nomeados: `initialize(settings: …, onDidReceiveNotificationResponse: …)`
  e `show(id: …, title: …, body: …, notificationDetails: …, payload: …)`. Uso no projeto:
  `clients/modulos/operacional_module/lib/src/features/atendimento/presentation/aviso_nativo/aviso_nativo_desktop.dart`.
- No Windows, `WindowsInitializationSettings(appName, appUserModelId, guid)` são obrigatórios.
  O projeto usa AUMID `br.com.smartcoreassistant.tenant` e GUID fixo (não trocar).
- **Como o clique chega ao app (lido no fonte):**
  - `UpdateRegistry` grava em `HKCU\Software\Classes\AppUserModelId\<aumid>` os valores
    `DisplayName`, `IconUri` (opcional) e `CustomActivator = {guid}`.
  - `RegisterCallback` chama `CoRegisterClassObject(rclsid, factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE, …)`
    **no processo que está rodando**.
  - Não há registro de `LocalServer32` para o CLSID. Consequência: o clique só é entregue a um
    processo vivo, que registrou o ativador. Com o app fechado, o Windows não relança o exe
    pelo clique. Com a bandeja, o processo fica vivo, e o clique chega à instância existente
    pelo COM, sem abrir uma segunda instância. Por isso a instância única não conflita com a
    ativação.
  - O callback nativo (`NativeNotificationCallback`) "may be called at app launch or even while
    the app is running" (comentário em `ffi_api.h`).
- Limitações conhecidas (README do plugin): sem identidade de pacote (MSIX), `cancel` não faz nada
  e `getActiveNotifications` volta vazio; notificação periódica lança `UnsupportedError`.
- Integração com o ciclo de vida: `kanban_page.dart:300-302` só dispara o aviso nativo quando
  `WidgetsBinding.instance.lifecycleState != AppLifecycleState.resumed`. Com a janela oculta pela
  bandeja o estado vira `hidden` (ver engine abaixo), e o aviso dispara.

### Flutter — embedder Windows (Flutter 3.47.9 na CI)

#### `WindowsLifecycleManager` e `WM_CLOSE`

Fonte: `flutter/flutter`, `engine/src/flutter/shell/platform/windows/windows_lifecycle_manager.cc` (branch master, consultado em 2026-12-08).

- `WindowProc` trata `WM_CLOSE` com `return HandleCloseMessage(hwnd, wpar, lpar);`.
- `HandleCloseMessage` devolve `false` (não intercepta) enquanto `process_exit_` for falso. Esse
  flag é ligado por `BeginProcessingExit()`, chamado quando o framework sinaliza que a
  inicialização terminou. Em app Flutter normal, ele está ligado.
- Se a mensagem foi postada pelo próprio manager (`sent_close_messages_`), ela passa adiante.
- Caso contrário, se `IsLastWindowOfProcess()` (≤ 1 janela de nível superior no processo), chama
  `engine_->RequestApplicationQuit(hwnd, wparam, lparam, AppExitType::cancelable)` e **intercepta**
  a mensagem. O framework responde a `System.requestAppExit`. Se a resposta for "sair", o manager
  reposta o `WM_CLOSE` (via `PostMessage`) já marcado em `sent_close_messages_`, e ele segue para
  `DefWindowProc` → `DestroyWindow`.
- `Quit()` sem HWND chama `::PostQuitMessage(exit_code)`.
- Visibilidade e estado:
  - `WM_SHOWWINDOW` com `wParam == FALSE` gera `kHide`; com `TRUE`, `kShow`.
  - `WM_SIZE` com `SIZE_MINIMIZED` gera `kHide`; com `SIZE_MAXIMIZED` ou `SIZE_RESTORED`, `kShow`.
  - `WM_DESTROY` gera `kHide`.
  - `UpdateState()`: sem janela visível o estado é `hidden`; sem foco, `inactive`; senão, `resumed`.
    A atualização é adiada para o próximo giro do loop.
- `FlutterViewController::HandleTopLevelWindowProc` é o ponto em que o runner entrega cada
  mensagem ao engine e aos plugins (delegates de top-level window proc). Para o engine não ver o
  `WM_CLOSE`, ele precisa ser tratado **antes** dessa chamada em `FlutterWindow::MessageHandler`.

#### `MethodChannel` no runner C++

Fonte: docs.flutter.dev/platform-integration/platform-channels (seção Windows), consultado em 2026-12-08.

```cpp
#include <flutter/method_channel.h>
#include <flutter/standard_method_codec.h>

// Em FlutterWindow::OnCreate, depois de RegisterPlugins(...):
canal_janela_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
    flutter_controller_->engine()->messenger(), "smartcore/janela",
    &flutter::StandardMethodCodec::GetInstance());
canal_janela_->SetMethodCallHandler(
    [this](const flutter::MethodCall<flutter::EncodableValue>& chamada,
           std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> resultado) {
      if (chamada.method_name() == "mostrar") {
        MostrarJanela();
        resultado->Success();
      } else {
        resultado->NotImplemented();
      }
    });
```

- Assinatura do handler: `(const flutter::MethodCall<>& call, std::unique_ptr<flutter::MethodResult<>> result)`.
- Respostas: `result->Success(valor)`, `result->Error("CODIGO", "mensagem")`, `result->NotImplemented()`.
- O handler roda na thread da plataforma, a mesma do loop de mensagens Win32. Ele pode chamar
  `ShowWindow` e `SetForegroundWindow` direto.
- O exemplo oficial usa variável local. No projeto, guardar como membro (`std::unique_ptr`) e
  desregistrar (`SetMethodCallHandler(nullptr)` / `reset()`) **antes** de destruir o
  `flutter_controller_` em `OnDestroy`.
- Lado Dart: `const MethodChannel('smartcore/janela').invokeMethod<void>('mostrar')`. Um erro
  devolvido vira `PlatformException`. Um canal sem handler (testes, Web, outro runner) gera
  `MissingPluginException`. Capturar os dois, ou usar `catch (_)`.

---

## Libs Rust

### velopack 1.2.0 (via `clients/plugins/velopack_flutter/rust`, `VelopackApp::build().run()` em `api/velopack.rs:28`)

Fontes: `velopack/velopack`, `src/lib-rust/src/app.rs` e `src/lib-rust/src/constants.rs`
(branch develop, consultado em 2026-12-08), e docs.velopack.io/integrating/hooks.

Constantes (verbatim):

```rust
pub const HOOK_ENV_FIRSTRUN: &str = "VELOPACK_FIRSTRUN";
pub const HOOK_ENV_DEBUG: &str = "VELOPACK_DEBUG";
pub const HOOK_ENV_RESTART: &str = "VELOPACK_RESTART";
pub const HOOK_CLI_INSTALL: &str = "--veloapp-install";
pub const HOOK_CLI_UPDATED: &str = "--veloapp-updated";
pub const HOOK_CLI_OBSOLETE: &str = "--veloapp-obsolete";
pub const HOOK_CLI_UNINSTALL: &str = "--veloapp-uninstall";
```

- **Hooks de linha de comando:** `run()` só os testa quando há **pelo menos dois argumentos**: o hook
  e a versão. Compara o primeiro em minúsculas (`args[0].to_ascii_lowercase()`).
  - `--veloapp-install {versão}` roda depois da extração e tem até 30 s.
  - `--veloapp-obsolete {versão}` roda na versão antiga, antes do update, e tem até 15 s.
  - `--veloapp-updated {versão}` roda na versão nova, depois do update, e tem até 15 s.
  - `--veloapp-uninstall {versão}` roda antes da desinstalação e tem até 30 s.
- `call_fast_hook` executa o callback (se registrado e se a versão fizer parse) e **chama
  `exit(0)` sempre**, mesmo sem callback, exceto com `VELOPACK_DEBUG` definido. Docs: "If your
  application receives one of these arguments and does not exit within the alloted time, it will
  be killed". Os hooks também não podem mostrar UI.
- **Hooks de ambiente:**
  - `VELOPACK_FIRSTRUN` marca a primeira execução depois da instalação.
  - `VELOPACK_RESTART` marca a reabertura pelo Velopack depois de um update. Ela também suprime o
    auto-apply.
  - As duas são lidas e **removidas** do ambiente do processo. Não encerram o app: são lançamentos
    normais e passam pela instância única como qualquer abertura.
- `UpdateManager::apply_updates_and_restart` (usado por `update_and_restart`) dispara o
  `Update.exe` com espera pelo PID e encerra o processo atual por dentro do Rust. A saída vem de
  `std::process::exit`, que no Windows vai para `ExitProcess`. Destrutores C++ do runner e
  `OnDestroy` **não rodam**, e não há garantia de que um handler `atexit` do exe rode.
- **Pasta travada / processos vivos:** docs.velopack.io/packaging/operating-systems/windows
  descreve o seguinte. O updater tenta renomear a pasta de instalação e, se falhar, tenta matar os
  processos que rodam a partir de `current`. Se ainda estiver travada, lista os outros processos e
  pergunta se mata ou aborta. Com o app vivo na bandeja, update ou desinstalação externos podem
  matá-lo à força, e o ícone fica "fantasma" até o próximo hover.

---

## Serviços externos (API do sistema operacional — Win32)

### Shell_NotifyIconW / NOTIFYICONDATAW (shellapi.h, Shell32.lib)

Fonte: learn.microsoft.com, `nf-shellapi-shell_notifyiconw` (2025-07-01) e `ns-shellapi-notifyicondataw` (2024-11-20).

- Mensagens: `NIM_ADD`, `NIM_MODIFY`, `NIM_DELETE`, `NIM_SETFOCUS` (devolve o foco à área de
  notificação depois de cancelar o menu) e `NIM_SETVERSION`.
- **`NIM_SETVERSION` precisa ser chamado a cada `NIM_ADD`**, inclusive no re-registro pós
  `TaskbarCreated`. A versão não persiste entre logons.
- Com `uVersion = NOTIFYICON_VERSION_4`, a mensagem `uCallbackMessage` muda:
  - `LOWORD(lParam)` traz o evento: `NIN_SELECT`, `NIN_KEYSELECT`, `WM_CONTEXTMENU`, mensagens de
    mouse `WM_MOUSEFIRST..WM_MOUSELAST`, `NIN_POPUPOPEN`.
  - `HIWORD(lParam)` traz o id do ícone (16 bits).
  - `GET_X_LPARAM(wParam)` e `GET_Y_LPARAM(wParam)` trazem a âncora (coordenadas de tela) para
    `NIN_SELECT`, `NIN_KEYSELECT`, `NIN_POPUPOPEN` e mensagens de mouse. Por teclado, é o canto
    do ícone.
- Na versão 4, o menu de contexto chega como `WM_CONTEXTMENU`, por mouse ou teclado; Enter ou
  Espaço chegam como `NIN_KEYSELECT`; a seleção com o mouse chega como `NIN_SELECT`. Nas versões
  antigas (0), chegavam `WM_RBUTTONDOWN/UP`.
- `NIF_SHOWTIP`: com a versão 4 o tooltip padrão é suprimido. Este flag o mantém.
- `szTip`: até 128 `WCHAR` com o terminador.
- `hIcon`: a doc recomenda `LoadIconMetric(hInst, MAKEINTRESOURCE(id), LIM_SMALL, &hIcon)`
  (commctrl.h, Comctl32.lib) para alta DPI. Só 16×16 escala mal.
- `guidItem`/`NIF_GUID`: a doc o recomenda, mas o GUID fica **amarrado ao caminho do binário**.
  Mover o exe ou fazer instalação lado a lado faz as chamadas falharem até limpar o registro.
  Identificar por `hWnd + uID` evita isso.
- `cbSize = sizeof(NOTIFYICONDATAW)` (Vista+).

```cpp
NOTIFYICONDATAW nid{};
nid.cbSize = sizeof(nid);
nid.hWnd = janela;
nid.uID = 1;
nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
nid.uCallbackMessage = WM_APP + 1;
LoadIconMetric(GetModuleHandle(nullptr), MAKEINTRESOURCE(IDI_APP_ICON), LIM_SMALL, &nid.hIcon);
StringCchCopyW(nid.szTip, ARRAYSIZE(nid.szTip), L"Smart Core Tenant");
Shell_NotifyIconW(NIM_ADD, &nid);
nid.uVersion = NOTIFYICON_VERSION_4;
Shell_NotifyIconW(NIM_SETVERSION, &nid);
```

### TaskbarCreated

- `RegisterWindowMessageW(L"TaskbarCreated")` devolve a mensagem que o Explorer difunde quando a
  barra de tarefas é (re)criada. Ao recebê-la, repetir `NIM_ADD` + `NIM_SETVERSION`.
- Mensagens registradas difundidas a um processo **elevado** são bloqueadas pelo UIPI. Liberar com
  `ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, nullptr)`. O app roda sem elevação
  (instalação por usuário do Velopack), então é só defesa barata.

### TrackPopupMenu (winuser.h, User32.lib)

Fonte: learn.microsoft.com, `nf-winuser-trackpopupmenu` (2024-02-22). Remarks, verbatim no sentido:

> To display a context menu for a notification icon, the current window must be the foreground
> window before the application calls TrackPopupMenu or TrackPopupMenuEx. Otherwise, the menu will
> not disappear when the user clicks outside of the menu […]. However, when the current window is
> the foreground window, the second time this menu is displayed, it appears and then immediately
> disappears. To correct this, you must force a task switch to the application that called
> TrackPopupMenu. This is done by posting a benign message to the window or thread.

```cpp
SetForegroundWindow(hwnd);
UINT flags = TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY |
             (GetSystemMetrics(SM_MENUDROPALIGNMENT) ? TPM_RIGHTALIGN : TPM_LEFTALIGN);
UINT cmd = TrackPopupMenu(menu, flags, x, y, 0, hwnd, nullptr);
PostMessage(hwnd, WM_NULL, 0, 0);
```

- `TPM_RETURNCMD` faz a função devolver o id escolhido, ou 0 se cancelado ou em erro.
  `TPM_NONOTIFY` evita `WM_COMMAND`.
- Item padrão em negrito: `SetMenuDefaultItem(menu, ID_ABRIR, FALSE)`.
- A doc recomenda escolher o alinhamento por `SM_MENUDROPALIGNMENT`.

### SetForegroundWindow / AllowSetForegroundWindow (winuser.h)

Fonte: learn.microsoft.com, `nf-winuser-setforegroundwindow` (2025-10-07).

- Um processo só consegue trazer a janela à frente se nenhum menu estiver ativo, se não houver
  `LockSetForegroundWindow`, e se **ao menos uma** destas condições valer:
  - o lock time-out expirou;
  - ele é o processo em primeiro plano;
  - foi iniciado pelo processo em primeiro plano;
  - não há janela em primeiro plano;
  - recebeu o último evento de entrada;
  - há depuração.
- "An application cannot force a window to the foreground while the user is working with another
  window. Instead, Windows flashes the taskbar button".
- Quem pode pôr janela em primeiro plano pode passar o direito com
  `AllowSetForegroundWindow(dwProcessId)`. O direito se perde na próxima entrada do usuário que não
  seja para aquele processo. Uso aqui: a 2ª instância, aberta pelo usuário pelo atalho e portanto
  com direito ao primeiro plano, chama `AllowSetForegroundWindow(pid_da_1a)` antes de postar a
  mensagem.
- Clique no ícone da bandeja: o processo dono recebeu o último evento de entrada, então
  `SetForegroundWindow` funciona.

### CreateMutexW (synchapi.h, Kernel32)

- `CreateMutexW(nullptr, FALSE, nome)` devolve um handle. Se o objeto já existia,
  `GetLastError() == ERROR_ALREADY_EXISTS` e o handle aponta para o mesmo mutex.
- O prefixo `Local\` limita o nome à sessão do usuário (namespace da sessão de Terminal Services).
  Usuários diferentes na mesma máquina têm instâncias independentes.
- Com `bInitialOwner = FALSE` só a existência importa. Quando o processo termina, mesmo por
  `ExitProcess` ou `Stop-Process -Force`, o kernel fecha o handle e o objeto some quando não há mais
  referências. Não há mutex "preso" depois de update.
- Manter o handle aberto até o fim do processo, sem `CloseHandle` antecipado.

### Localizar a janela da 1ª instância

- `FindWindowW(classe, título)` também encontra janelas **ocultas**.
- A classe `FLUTTER_RUNNER_WIN32_WINDOW` (`win32_window.cpp:19`) é a mesma em **todo** app Flutter
  com o runner padrão. Alternativa mais restrita: `EnumWindows`, filtrando por classe e título e
  conferindo o processo dono (`GetWindowThreadProcessId` → `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`
  → `QueryFullProcessImageNameW`), igual ao caminho do próprio exe.
- Mensagem entre processos: `RegisterWindowMessageW(L"SmartCoreTenant.MostrarJanela")` +
  `PostMessageW(hwnd, msg, 0, 0)`. Mesmo nível de integridade, então não há bloqueio de UIPI.

### WM_ENDSESSION / logoff

- Logoff ou desligamento enviam `WM_QUERYENDSESSION` e `WM_ENDSESSION` às janelas de nível superior,
  inclusive ocultas. Não passam por `WM_CLOSE`. Depois de `WM_ENDSESSION(TRUE)` o processo é
  encerrado. O ícone some junto com a sessão.

---

## Notas gerais

1. **Linkagem:**
   - `Shell_NotifyIconW` exige `Shell32.lib`.
   - `LoadIconMetric` exige `Comctl32.lib`.
   - `StringCchCopyW` está em `strsafe.h` (header-only).
   - `shell32.lib` costuma estar nas bibliotecas padrão do MSVC, `comctl32.lib` não. Declarar as
     duas em `target_link_libraries` do `windows/runner/CMakeLists.txt`.
2. **CI:** o `ci.yml` não compila o runner Windows. O C++ só é validado no ensaio
   `ci/release-windows-*` ou na tag `win-v*`.
3. **Fonte de verdade do ícone:** `windows/runner/resources/app_icon.ico` é o mesmo arquivo de
   `infra/branding/assets/app_icon.ico` (mesmo SHA-1) e está embutido como `IDI_APP_ICON` (101) em
   `Runner.rc`.
4. **Pendências da central de libs:** atualizar `doc_dev/libs/flutter/flutter.md` (3.47.9, seção
   "Embedder Windows: lifecycle e MethodChannel C++") e criar `doc_dev/libs/rust/velopack.md`, com o
   conteúdo acima, quando o Context7 estiver autenticado ou em tarefa que permita editar `doc_dev/`.
   **Feito em 2026-12-09** (branch `feature/fechamento-app-windows-bandeja`).
