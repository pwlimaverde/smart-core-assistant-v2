# Plano completo — App Windows na bandeja do sistema (`app-windows-bandeja`)

> Reestruturado em 2026-12-08 a partir do plano-base da sessão (origem: conversa).
> Documentação de apoio: `.context/plans/app-windows-bandeja/info_aux_app-windows-bandeja.md`.
> Plano canônico: `.context/plans/app-windows-bandeja.md`.
> Branch: `feature/app-windows-bandeja` (a partir da `dev`).

## Objetivo

Pedido do dono (2026-12-08): o app Windows (Smart Core Tenant) fica ativo na área de notificação
(ao lado do relógio) mesmo com a janela fechada, como o Claude Desktop. Só encerra pelo clique
direito no ícone → "Sair".

## Contexto levantado (conferido no código em 2026-12-08)

- App: `clients/apps/smart-core-tenant` (Flutter 3.47.9 fixo na CI). O runner Win32 é o padrão do
  Flutter, em `windows/runner/`.
- Hoje, `main.cpp` chama `window.SetQuitOnClose(true)`. O X gera `WM_CLOSE`, que segue
  `DefWindowProc` → `DestroyWindow` → `WM_DESTROY` e chega a `Win32Window::MessageHandler`
  (`win32_window.cpp:182-188`). Lá, `window_handle_ = nullptr` e `Destroy()` chamam `OnDestroy`,
  e depois vem `PostQuitMessage(0)`. Não há tray nem instância única.
- `FlutterWindow::MessageHandler` (`flutter_window.cpp`) repassa cada mensagem primeiro para
  `flutter_controller_->HandleTopLevelWindowProc`. O `WindowsLifecycleManager` do engine intercepta
  o `WM_CLOSE` da última janela do processo: pede `System.requestAppExit` ao framework (cancelável)
  e reposta o `WM_CLOSE`. Confirmado no fonte do engine (info_aux §Flutter). Por isso o `WM_CLOSE`
  precisa ser tratado **antes** do repasse ao engine.
- Janela: classe `FLUTTER_RUNNER_WIN32_WINDOW` (`win32_window.cpp:19`), título "Smart Core Tenant"
  (`main.cpp`). `Win32Window::Show()` usa `SW_SHOWNORMAL`.
- Auto-update (D6): `velopack_flutter`, plugin vendorizado em `clients/plugins/velopack_flutter`
  (crate `velopack` 1.2.0).
  - `VelopackApp::build().run()` roda no `init` do FRB, dentro do Dart, depois do `main.cpp`.
  - Os hooks `--veloapp-install|updated|obsolete|uninstall <versão>` encerram o processo com
    `exit(0)`.
  - A checagem de versão só acontece na subida: `bootstrap.dart` → `SplashAtualizacao` →
    `auto_update_native.dart:43` (`velopack.updateAndRestart()`).
  - `updateAndRestart` sai do processo por dentro do Rust (`std::process::exit` → `ExitProcess`), e
    o `Update.exe` espera o PID terminar antes de aplicar.
- Notificação nativa P16: `aviso_nativo_desktop.dart`, com `flutter_local_notifications` 22.3.1.
  - `kanban_page.dart:300-302` só dispara o aviso fora de `AppLifecycleState.resumed`.
  - O clique abre a conversa, mas não traz a janela. Com o app oculto na bandeja, a conversa abriria
    numa janela invisível.
  - A ativação é por COM no processo vivo (`CoRegisterClassObject`, sem `LocalServer32`), então o
    clique chega à instância existente.
- Release: `.github/workflows/release-windows.yml`.
  - Tag `win-vX.Y.Z-beta.N` → canal beta, build DEV. Branch `ci/release-windows-*` = ensaio sem
    publicar.
  - `PACK_ID=SmartCoreTenant` (o mesmo para beta e stable). O e2e usa `SmartCoreTenantE2E`.
  - O `ci.yml` não compila o runner Windows. Último beta: `win-v0.2.4-beta.1`; `VERSION` = 0.2.4.
- Passo "Auto-update ponta a ponta" (`release-windows.yml:281-334`): abre o app uma segunda vez
  ("a 2ª instância é inofensiva", linha 315). Com instância única, a 2ª só acordaria a 1ª. Se a 1ª,
  aberta pelo Setup, não tiver herdado `SMARTCORE_UPDATE_FEED_URL`, o teste deixaria de atualizar.
- Ícone: `windows/runner/resources/app_icon.ico` é idêntico a `infra/branding/assets/app_icon.ico`
  (mesmo SHA-1). O tray usa o recurso `IDI_APP_ICON` (101) já embutido no exe.

## Decisão de biblioteca (mantida)

Bandeja, interceptação do fechar e instância única ficam em Win32 nativo no runner
(`Shell_NotifyIconW` + `TrackPopupMenu` + mutex nomeado), sem plugin (`tray_manager`,
`window_manager`, `system_tray`). Motivos:

- nenhuma dependência nova no workspace Flutter, que tem versão fixa;
- nada entra no bundle Web;
- o `WM_CLOSE` é tratado antes do engine, onde um plugin Dart chegaria tarde.

## Correções aplicadas

| # | Plano-base dizia | Correção | Fonte |
|---|---|---|---|
| C1 | Clique esquerdo por `WM_LBUTTONUP` e direito por `WM_RBUTTONUP`/`WM_CONTEXTMENU`, sem `NIM_SETVERSION` | Usar `NOTIFYICON_VERSION_4` (`NIM_SETVERSION` depois de **cada** `NIM_ADD`, inclusive pós-`TaskbarCreated`). Tratar `LOWORD(lParam)` = `NIN_SELECT`, `NIN_KEYSELECT` e `WM_LBUTTONDBLCLK` para mostrar a janela, e `WM_CONTEXTMENU` para o menu. Coordenadas por `GET_X_LPARAM(wParam)`/`GET_Y_LPARAM(wParam)`. Sem a versão 4, `WM_CONTEXTMENU` nunca chega, e o teclado (Enter, Espaço, Shift+F10) fica sem resposta. | MS Learn `Shell_NotifyIconW` (Remarks) e `NOTIFYICONDATAW.uCallbackMessage` |
| C2 | Tooltip só com `NIF_TIP` | Com a versão 4 o tooltip padrão é suprimido: adicionar `NIF_SHOWTIP`. | MS Learn `NOTIFYICONDATAW` (`NIF_SHOWTIP`) |
| C3 | Ícone por `LoadImageW` + `SM_CXSMICON`/`SM_CYSMICON` | `LoadIconMetric(hInst, MAKEINTRESOURCE(IDI_APP_ICON), LIM_SMALL, &hIcon)`, o caminho recomendado para alta DPI. Linkar `comctl32.lib` e `shell32.lib` explicitamente no `CMakeLists.txt` do runner. Fallback para `LoadImageW` se `LoadIconMetric` falhar. | MS Learn `NOTIFYICONDATAW` (`hIcon`, exemplo de Remarks) |
| C4 | Ícone identificado implicitamente | Identificar por `hWnd + uID = 1`, **sem** `NIF_GUID`: o GUID fica amarrado ao caminho do binário e falha em instalação lado a lado ou com o exe movido. | MS Learn `NOTIFYICONDATAW` (Troubleshooting de `guidItem`) |
| C5 | Ícone fantasma após `updateAndRestart` mitigado por handler `atexit` | Sem garantia: o Velopack encerra por `std::process::exit` (`ExitProcess` no Windows), sem destrutores nem `OnDestroy`, e o `atexit` do exe não é confiável nesse caminho. Mitigação nova (E4b): o Dart chama `smartcore/janela` → `removerIcone` **antes** de `updateAndRestart`. Fica aceito o fantasma residual quando o processo é morto de fora (Update.exe ou `Stop-Process`), que some no próximo hover. | Fonte `velopack` `app.rs`/`manager.rs`; docs.velopack.io (Windows, pasta travada) |
| C6 | Bypass dos hooks por lista dos quatro argumentos | Mantido, com precisão: o Velopack compara `args[0]` em **minúsculas**, e o bypass também compara sem caixa. Os hooks de ambiente `VELOPACK_FIRSTRUN`/`VELOPACK_RESTART` **não** fazem bypass: são lançamentos normais e passam pela instância única. O hook sem versão não é reconhecido pelo Velopack e o app sobe normal; o bypass no runner continua, por segurança, porque é melhor um processo extra que encerra do que engolir um hook. Hooks não podem mostrar UI e têm 15/30 s. | Fonte `velopack` `constants.rs`/`app.rs`; docs.velopack.io/integrating/hooks |
| C7 | Localizar a 1ª instância por `FindWindowW(FLUTTER_RUNNER_WIN32_WINDOW, "Smart Core Tenant")`; mutex `Local\SmartCoreTenant.InstanciaUnica` | A classe é genérica de todo app Flutter, e um build de desenvolvimento tem o mesmo título. Mais robusto: mutex com sufixo do caminho do exe (`Local\SmartCoreTenant.InstanciaUnica.<FNV-1a 64 do caminho em minúsculas, hex>`) e busca por `EnumWindows` filtrando classe + título + **mesmo caminho de imagem do processo** (`QueryFullProcessImageNameW`). O instalado (`%LOCALAPPDATA%\SmartCoreTenant\current\…`), o do e2e (`SmartCoreTenantE2E`) e um `flutter run` local não se engolem. O caminho do Velopack é estável entre updates (`current\`), então a identidade se mantém. | MS Learn `CreateMutexW`/`FindWindowW`; `release-windows.yml` (`PACK_ID`, e2e) |
| C8 | `AllowSetForegroundWindow(pid)` | Mantido. O PID vem de `GetWindowThreadProcessId(hwnd)`. A 2ª instância tem direito ao primeiro plano porque foi aberta pelo shell, então pode cedê-lo. | MS Learn `SetForegroundWindow` (Remarks) |
| C9 | `SetForegroundWindow` antes de `TrackPopupMenu` e `PostMessage(WM_NULL)` depois | Confirmado pelo Remarks oficial. Acrescentado: `TPM_RETURNCMD \| TPM_NONOTIFY \| TPM_RIGHTBUTTON` com alinhamento por `SM_MENUDROPALIGNMENT`, `SetMenuDefaultItem` para o negrito e `NIM_SETFOCUS` quando o menu é cancelado. | MS Learn `TrackPopupMenu` (Remarks) |
| C10 | `TaskbarCreated` re-adiciona o ícone | Mantido, e passa a repetir `NIM_SETVERSION`. Defesa extra: `ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, nullptr)` para `TaskbarCreated` e `SmartCoreTenant.MostrarJanela`, caso o app algum dia rode elevado (UIPI). | MS Learn `Shell_NotifyIconW` (`NIM_SETVERSION`); UIPI |
| C11 | `MethodChannel` registrado no runner | Guardar como membro `std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>>`, criado depois de `RegisterPlugins`. Desregistrar e liberar **antes** de `flutter_controller_ = nullptr` em `OnDestroy`. No Dart, capturar `MissingPluginException` e `PlatformException` (ou `catch (_)`). | docs.flutter.dev platform-channels (Windows) |
| C12 | Ocultar a janela sem efeito colateral descrito | Registrado: `ShowWindow(SW_HIDE)` gera `WM_SHOWWINDOW(FALSE)`, o engine passa a `AppLifecycleState.hidden` e o P16 dispara o aviso nativo, que é o desejado. Minimizar também vira `hidden`. Timers e sockets Dart seguem vivos; só param os frames. | Fonte do engine `windows_lifecycle_manager.cc` |
| C13 | E5: `Stop-Process` das instâncias do Setup | Mantido, com espera explícita pelo fim dos processos (`Wait-Process`, timeout curto) antes de abrir a instância com o feed. Sem isso, a nova instância pode ver o mutex ainda vivo e só acordar a antiga. | MS Learn `CreateMutexW` (o objeto some quando o último handle fecha) |
| C14 | Clique na notificação com o app "fechado" | Esclarecido: o plugin não registra `LocalServer32`, então o clique só funciona com o processo vivo. Com a bandeja ele sempre está vivo, exceto depois de "Sair". O clique chega por COM à instância existente, sem 2ª instância e sem conflito com o mutex. | Fonte `flutter_local_notifications_windows` 3.1.1 `plugin.cpp` |

## Etapas

### E1 — Bandeja do sistema (C++ do runner)

**Arquivos:**
- `windows/runner/bandeja_do_sistema.h` e `windows/runner/bandeja_do_sistema.cpp` (novos);
- `windows/runner/flutter_window.{h,cpp}`;
- `windows/runner/CMakeLists.txt`: adicionar `bandeja_do_sistema.cpp` e `target_link_libraries(... "shell32.lib" "comctl32.lib")`.

**Classe `BandejaDoSistema`** (comentários em pt-br):
- `Adicionar(HWND janela)`:
  - preenche `NOTIFYICONDATAW` com `cbSize = sizeof`, `uID = 1`,
    `uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP` e `uCallbackMessage = kMensagemBandeja`
    (`WM_APP + 1`);
  - carrega o ícone com `LoadIconMetric(..., IDI_APP_ICON, LIM_SMALL, ...)`, com fallback para
    `LoadImageW`;
  - tooltip `L"Smart Core Tenant"` (`StringCchCopyW`);
  - chama `Shell_NotifyIconW(NIM_ADD)` e em seguida `NIM_SETVERSION` com `NOTIFYICON_VERSION_4`.
- `Remover()`: `NIM_DELETE` idempotente (flag `adicionado_`) e `DestroyIcon` do `HICON` carregado.
  Chamado em `OnDestroy` e pelo método `removerIcone` do canal (E4b).
- `ReRegistrar()`: chamado ao receber `TaskbarCreated`. Zera o flag e repete `Adicionar`.
- `MostrarMenu(HWND, POINT)`: cria o popup com `ID_ABRIR` ("Abrir Smart Core Tenant", padrão via
  `SetMenuDefaultItem`, em negrito) e `ID_SAIR` ("Sair"). Faz `SetForegroundWindow(hwnd)`, chama
  `TrackPopupMenu(TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | alinhamento)` e depois
  `PostMessage(hwnd, WM_NULL, 0, 0)`. Devolve o comando escolhido. Com 0 (cancelado), chama
  `NIM_SETFOCUS`.

**Em `FlutterWindow`:**
- Membros: `BandejaDoSistema bandeja_`, `UINT msg_taskbar_created_` (de
  `RegisterWindowMessageW(L"TaskbarCreated")`), `UINT msg_mostrar_janela_` (de
  `RegisterWindowMessageW(L"SmartCoreTenant.MostrarJanela")`) e `bool saindo_ = false`.
- `OnCreate`: `bandeja_.Adicionar(GetHandle())`, mais `ChangeWindowMessageFilterEx` para as duas
  mensagens registradas.
- `MessageHandler` trata, **antes** de `HandleTopLevelWindowProc`:
  - `kMensagemBandeja`, conforme `LOWORD(lparam)`:
    - `NIN_SELECT`, `NIN_KEYSELECT` ou `WM_LBUTTONDBLCLK` → `MostrarJanela()`;
    - `WM_CONTEXTMENU` → `MostrarMenu` em `{GET_X_LPARAM(wparam), GET_Y_LPARAM(wparam)}`. Com
      `ID_ABRIR`, `MostrarJanela()`; com `ID_SAIR`, `Sair()` (E2).
  - `msg_taskbar_created_` → `bandeja_.ReRegistrar()`.
  - `msg_mostrar_janela_` → `MostrarJanela()` (E3).
- `MostrarJanela()`: com `IsIconic`, `ShowWindow(SW_RESTORE)`; senão, `ShowWindow(SW_SHOW)`. Depois,
  `SetForegroundWindow(hwnd)`. Se o Windows negar, ele pisca o botão da barra, comportamento
  documentado e aceito.

**Observabilidade & Auditoria**
- a) Logs/traces: o cliente desktop não tem `tracing` (o requisito do projeto se aplica aos serviços
  Rust). Falhas de `Shell_NotifyIconW`/`LoadIconMetric` vão só para `OutputDebugStringW` em build de
  depuração, sem log em disco. Nenhum span ou evento de servidor.
- b) Auditoria: **sem evento de auditoria**. Não acessa nem modifica estado de tenant, usuário ou
  configuração.
- c) Sanitização: o tooltip e o menu levam só o nome do app. Nenhum dado de conversa, telefone ou
  token passa pela bandeja.

### E2 — Fechar oculta, "Sair" encerra

**Arquivos:** `flutter_window.cpp`, `main.cpp`.

- `WM_CLOSE` é tratado em `FlutterWindow::MessageHandler` **antes** de `HandleTopLevelWindowProc`:
  se `!saindo_`, chama `ShowWindow(hwnd, SW_HIDE)` e `return 0`. O engine nunca vê esse `WM_CLOSE`
  e não pede `System.requestAppExit`. Cobre o X, Alt+F4 (`SC_CLOSE` → `WM_CLOSE`) e o "Fechar janela"
  da barra de tarefas.
- `Sair()`:
  - `saindo_ = true`;
  - `bandeja_.Remover()` (antes, para não depender da ordem do `OnDestroy`);
  - `DestroyWindow(hwnd)`, que leva a `WM_DESTROY`, ao handler base, a `OnDestroy` e por fim a
    `PostQuitMessage`.
  - Mantém `SetQuitOnClose(true)` em `main.cpp`. O `DestroyWindow` direto não passa por `WM_CLOSE`,
    então o engine também não intercepta.
- `OnDestroy`, nesta ordem:
  1. `bandeja_.Remover()`, que é idempotente;
  2. `canal_janela_.reset()` (E4);
  3. `flutter_controller_ = nullptr`;
  4. `Win32Window::OnDestroy()`.
- Fim de sessão do Windows: `WM_QUERYENDSESSION`/`WM_ENDSESSION` não passam por `WM_CLOSE`, então o
  processo termina normalmente no logoff ou no desligamento. Nada a tratar.

**Observabilidade & Auditoria**
- a) Logs/traces: nenhum. O fechamento é comportamento de UI local.
- b) Auditoria: **sem evento de auditoria**. Sair do app não é logout: a sessão do usuário segue as
  regras atuais.
- c) Sanitização: não manipula dados.

### E3 — Instância única

**Arquivo:** `main.cpp`, com helpers em `bandeja_do_sistema.cpp` ou num `instancia_unica.{h,cpp}`
novo, se ficar maior.

1. **Bypass de hooks:** o primeiro argumento de `GetCommandLineArguments()`, comparado sem caixa
   (`_wcsicmp`), é um de `--veloapp-install`, `--veloapp-updated`, `--veloapp-obsolete` ou
   `--veloapp-uninstall`. Nesse caso, não cria mutex, não cria ícone (flag passada para
   `FlutterWindow`) e segue o fluxo atual. O Dart chama `VelopackApp::build().run()`, que dá
   `exit(0)`.
2. **Mutex:** nome `Local\SmartCoreTenant.InstanciaUnica.<hash>`, em que `<hash>` é o FNV-1a de 64
   bits, em hex, do caminho do exe (`GetModuleFileNameW`) em minúsculas.
   `CreateMutexW(nullptr, FALSE, nome)`, criado **antes** de `window.Create`. O handle fica aberto
   até o fim do processo.
3. Se `GetLastError() == ERROR_ALREADY_EXISTS`:
   - procurar a janela da 1ª instância com `EnumWindows`, filtrando:
     - classe `FLUTTER_RUNNER_WIN32_WINDOW`;
     - título `Smart Core Tenant`;
     - caminho do processo dono (`QueryFullProcessImageNameW`) igual ao próprio.
   - Até 10 tentativas de 200 ms, para cobrir a 1ª instância ainda criando a janela.
   - Achou: `AllowSetForegroundWindow(pid)`, `PostMessageW(hwnd, msg_mostrar_janela, 0, 0)` e
     `return EXIT_SUCCESS`.
   - Não achou (1ª instância travada ou encerrando): `return EXIT_SUCCESS` também. Nunca dois
     processos. A pessoa tenta de novo.
4. `VELOPACK_FIRSTRUN`/`VELOPACK_RESTART` **não** fazem bypass. Depois de `updateAndRestart`, o
   processo antigo já saiu (o `Update.exe` espera o PID), então o mutex está livre quando o novo
   sobe.

**Observabilidade & Auditoria**
- a) Logs/traces: nenhum log em disco. Falha na busca da janela só aparece em `OutputDebugStringW`
  (depuração).
- b) Auditoria: **sem evento de auditoria**.
- c) Sanitização: a mensagem entre processos não carrega dados (`wParam`/`lParam` = 0). O nome do
  mutex usa hash do caminho, não o caminho em claro (que contém o nome do usuário do Windows).

### E4 — Clique na notificação traz a janela

**Arquivos:**
- `flutter_window.{h,cpp}` (canal);
- `clients/modulos/operacional_module/lib/src/features/atendimento/presentation/aviso_nativo/aviso_nativo_desktop.dart`;
- E4b: `clients/apps/smart-core-tenant/lib/platform/auto_update_native.dart`.

**Runner:**
- Membro `std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>> canal_janela_`, criado em
  `OnCreate` depois de `RegisterPlugins` (canal `smartcore/janela`, `StandardMethodCodec`).
- Métodos:
  - `mostrar`: `MostrarJanela()`, depois `Success()`;
  - `removerIcone`: `bandeja_.Remover()`, depois `Success()`;
  - qualquer outro: `NotImplemented()`.
- Os includes são `<flutter/method_channel.h>` e `<flutter/standard_method_codec.h>`. O handler roda
  na thread da plataforma, a do loop Win32.

**Dart (`AvisoNativo`):**
- No `onDidReceiveNotificationResponse`, antes de `aoClicar(id)`:
  `await const MethodChannel('smartcore/janela').invokeMethod<void>('mostrar')`.
- Envolto em `try { … } catch (_) {}`. Sem o canal (testes, Web via import condicional, outro
  runner), segue como hoje.
- O clique chega por COM à instância viva (C14). A janela volta e a conversa abre visível.
- Se o Windows negar o primeiro plano, o botão da barra pisca. A janela fica visível de qualquer
  jeito, porque o `SW_SHOW` não depende do direito de primeiro plano.

**E4b — Dart (`auto_update_native.dart`):**
- Em `atualizarEReiniciar()`, antes de `velopack.updateAndRestart()`:
  `try { await const MethodChannel('smartcore/janela').invokeMethod<void>('removerIcone'); } catch (_) {}`.
  Assim não sobra ícone fantasma (C5).

**Observabilidade & Auditoria**
- a) Logs/traces: falha do canal é engolida sem log (decisão do plano-base mantida), e nada de
  conteúdo vai para o console.
- b) Auditoria: **sem evento de auditoria**. Abrir a conversa já segue o fluxo atual do quadro; o
  canal só mexe na janela.
- c) Sanitização: o canal não recebe argumentos. O payload da notificação continua só com
  `atendimento_id` e o texto continua só com o fluxo, sem conteúdo de mensagem (regra P16 atual).

### E5 — Teste de auto-update do release

**Arquivo:** `.github/workflows/release-windows.yml`, passo "Auto-update ponta a ponta".

- Depois do Setup v1, trocar o comentário "a 2ª instância é inofensiva" e o `Start-Process` simples
  pela sequência abaixo:
  1. `Get-Process smart_core_tenant -ErrorAction SilentlyContinue | Stop-Process -Force`, para
     encerrar a instância aberta pelo Setup, se houver;
  2. `Get-Process smart_core_tenant -ErrorAction SilentlyContinue | Wait-Process -Timeout 15`, para
     garantir que o mutex sumiu;
  3. `Start-Process` do `current\smart_core_tenant.exe` com o `SMARTCORE_UPDATE_FEED_URL` do
     ambiente do passo.
- Atualizar o comentário do bloco: com instância única, a instância com o feed precisa ser a única.
- O mutex é por caminho do exe (C7), então a instalação e2e (`SmartCoreTenantE2E`) não colide com
  nada do runner.
- O encerramento final (`Stop-Process -Force`) continua. O ícone fantasma no runner da CI é
  irrelevante.

**Observabilidade & Auditoria**
- a) Logs/traces: o passo já despeja os logs do Velopack em falha (`::group::logs do Velopack`).
  Acrescentar um `Write-Host` com quantas instâncias foram encerradas.
- b) Auditoria: **sem evento de auditoria**.
- c) Sanitização: nenhum segredo novo. A URL do feed é local (`127.0.0.1:8765`).

### E6 — Validação e entrega

- Sem build ou teste local (regra do projeto: a máquina trava). Localmente, só `dart format` e
  `flutter analyze` nos arquivos Dart alterados.
- Ensaio na branch `ci/release-windows-bandeja`: build real do runner, assinatura e auto-update e2e,
  sem publicar. É o único lugar em que o C++ compila antes da tag.
- PR → `dev` com CI verde (`flutter analyze` cobre o Dart), merge `--no-ff` e code review do diff.
- Tag `win-v0.2.4-beta.2` na `dev` → instalador beta.
- Verificação manual pelo dono no beta, roteiro dos critérios de aceite 1–7, incluindo reiniciar o
  Explorer (`TaskbarCreated`) e navegar pela bandeja com o teclado (Win+B, setas, Enter, Shift+F10).

**Observabilidade & Auditoria**
- a) Evidência: logs do job de ensaio e do release (passo e2e verde) anexados ao PR.
- b) Auditoria: **sem evento de auditoria**.
- c) Sanitização: nada novo nos logs da CI.

## Riscos

| Risco | Mitigação |
|---|---|
| Engine Flutter tratar `WM_CLOSE` antes do runner e encerrar | `WM_CLOSE` interceptado antes de `HandleTopLevelWindowProc` (confirmado no fonte do engine) |
| Instância única engolir hooks do Velopack | Bypass explícito dos quatro hooks, comparando sem caixa (C6) |
| Mutex ou janela de outro app Flutter, ou de um build local, confundidos com a instância | Mutex com hash do caminho do exe e busca por `EnumWindows` + caminho do processo (C7) |
| e2e do auto-update abrir 2ª instância que só acorda a 1ª | E5: encerrar e **esperar** o fim das instâncias do Setup antes |
| Ícone fantasma após `updateAndRestart` (`ExitProcess` dentro do Rust) | E4b: `removerIcone` pelo canal antes do update. O resíduo de morte externa some no hover (C5) |
| Update ou desinstalação com o app vivo na bandeja | O Velopack tenta matar processos de `current` (docs); o fantasma residual é aceito |
| Menu da bandeja não fechar ao clicar fora, ou fechar sozinho na 2ª vez | `SetForegroundWindow` antes e `WM_NULL` depois (Remarks oficial) |
| Ícone borrado em alta DPI | `LoadIconMetric(LIM_SMALL)` (C3) |
| Teclado sem acesso ao ícone | `NOTIFYICON_VERSION_4`: `NIN_KEYSELECT` e `WM_CONTEXTMENU` (C1) |
| Explorer reiniciado some com o ícone | `TaskbarCreated` re-adiciona e repete `NIM_SETVERSION` (C10) |
| Janela oculta e notificação clicada abre a conversa invisível | E4 |
| Windows negar o primeiro plano no clique da notificação | `SW_SHOW` independe do primeiro plano; o botão pisca (comportamento documentado) |
| Erro de linkagem do runner (`LoadIconMetric`) só aparecer no ensaio | `comctl32.lib` declarado no CMake; ensaio obrigatório antes do PR |
| Auto-update só na subida; o app vive dias na bandeja | Pendência registrada: checagem periódica em plano futuro |
| Inicialização com o Windows | Fora do escopo do pedido; pendência registrada |

## Critérios de aceite

1. Fechar pelo X (ou Alt+F4) oculta a janela; o processo segue e o ícone continua ao lado do
   relógio.
2. Clique simples ou duplo no ícone, ou Enter/Espaço com o ícone em foco pelo teclado, reabre a
   janela na frente.
3. Clique direito (ou Shift+F10) mostra "Abrir Smart Core Tenant" (em negrito) e "Sair". "Sair"
   encerra o processo e remove o ícone. O menu fecha ao clicar fora.
4. Abrir o app de novo (atalho, menu Iniciar) com ele já rodando traz a janela existente; nunca há
   dois processos da mesma instalação.
5. Ícone da bandeja = ícone do app, nítido em 100%, 150% e 200% de escala.
6. Instalação, atualização automática e desinstalação do Velopack seguem funcionando (passo e2e do
   release verde), sem ícone fantasma depois do update automático.
7. Clique na notificação de conversa atribuída traz a janela e abre a conversa.
8. Reiniciar o Explorer com o app rodando faz o ícone voltar sozinho.

## Observabilidade / auditoria / sanitização (resumo do plano)

A mudança é só no cliente desktop: sem `tracing`, sem `audit_log` e sem dado sensível. Os eixos
estão resolvidos por etapa acima. Falhas do canal `smartcore/janela` não derrubam nada e não logam
conteúdo. Diagnóstico nativo só por `OutputDebugStringW` em depuração.

## Pendências fora do escopo

- Checagem periódica de atualização com o app vivo na bandeja.
- Iniciar com o Windows (opção do usuário).
- Central de libs: atualizar `doc_dev/libs/flutter/flutter.md` (3.47.9, embedder Windows) e criar
  `doc_dev/libs/rust/velopack.md` (ver info_aux, "Notas gerais" §4).
