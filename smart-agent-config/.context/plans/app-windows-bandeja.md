---
type: plan
name: "App Windows na bandeja do sistema"
planSlug: app-windows-bandeja
description: "O Smart Core Tenant no Windows fica vivo na área de notificação com a janela fechada, como o Claude Desktop. O X oculta, o clique no ícone reabre e só o \"Sair\" do menu encerra. Há instância única por instalação, o clique na notificação traz a janela e o e2e de auto-update do release fica ajustado. Tudo em Win32 nativo no runner, sem plugin novo."
summary: "E1 bandeja (Shell_NotifyIconW, NOTIFYICON_VERSION_4, TaskbarCreated, menu com SetForegroundWindow + WM_NULL); E2 WM_CLOSE oculta antes do engine e \"Sair\" destrói; E3 instância única por mutex com hash do caminho do exe e bypass dos hooks do Velopack; E4 canal smartcore/janela (mostrar, removerIcone) para a notificação e o pré-update; E5 e2e do release encerra e espera a instância do Setup; E6 ensaio ci/release-windows-bandeja, PR para dev, tag win-v0.2.4-beta.2."
status: filled
progress: 0
prevc_scale: MEDIUM
generated: "2026-12-08"
scaffoldVersion: "2.0.0"
agents:
  - type: "mobile-specialist"
    role: "C++ do runner Win32: bandeja, WM_CLOSE, instância única, MethodChannel"
  - type: "frontend-specialist"
    role: "Dart: AvisoNativo chama mostrar; auto_update_native chama removerIcone antes do update"
  - type: "devops-specialist"
    role: "release-windows.yml (e2e com instância única) e ensaio ci/release-windows-bandeja"
  - type: "code-reviewer"
    role: "Revisão do diff C++ e Dart antes do merge na dev"
phases:
  - id: "phase-p"
    name: "Planning"
    prevc: "P"
    agent: "architect-specialist"
    status: "completed"
  - id: "phase-r"
    name: "Review"
    prevc: "R"
    agent: "code-reviewer"
    status: "completed"
  - id: "phase-e"
    name: "Execution"
    prevc: "E"
    agent: "mobile-specialist"
    status: "completed"
    required_sensors: [flutter-analise-testes]
    required_artifacts: [handoff-summary]
  - id: "phase-v"
    name: "Validation"
    prevc: "V"
    agent: "devops-specialist"
    status: "completed"
  - id: "phase-c"
    name: "Confirmation"
    prevc: "C"
    agent: "documentation-writer"
    status: "pending"
---

# App Windows na bandeja do sistema

> Pedido do dono (2026-12-08): o app fica ao lado do relógio mesmo com a janela fechada e só
> encerra por clique direito no ícone → "Sair".

## Artefatos detalhados

- **Plano completo** (verdade técnica, etapas E1–E6, riscos, critérios de aceite e correções
  aplicadas): `.context/plans/app-windows-bandeja/plano_completo_app-windows-bandeja.md`
- **Documentação auxiliar** (Win32 Shell/User32/Kernel32, engine Flutter Windows, MethodChannel C++,
  hooks do Velopack, flutter_local_notifications no Windows):
  `.context/plans/app-windows-bandeja/info_aux_app-windows-bandeja.md`

## Decisão

Bandeja, interceptação do fechar e instância única ficam em Win32 nativo no runner
(`clients/apps/smart-core-tenant/windows/runner/`), sem `tray_manager`/`window_manager`. Não entra
dependência nova, nada vai para o bundle Web, e o `WM_CLOSE` é tratado antes do
`WindowsLifecycleManager` do engine.

## Fases

### P — Planejamento (concluída)
- Plano-base da sessão reestruturado contra a documentação atual (14 correções, ver plano completo).

### R — Revisão (concluída na reestruturação)
- Decisões fechadas sem pergunta, cada uma com motivo registrado no plano completo:
  - versão 4 do ícone;
  - `LoadIconMetric`;
  - mutex por caminho do exe;
  - canal com `removerIcone` antes do update.

### E — Execução
- [x] E1 — Bandeja do sistema: `bandeja_do_sistema.{h,cpp}`, `flutter_window.{h,cpp}`, `CMakeLists.txt` (`shell32.lib`, `comctl32.lib`).
- [x] E2 — `WM_CLOSE` oculta antes do engine; "Sair" remove o ícone e chama `DestroyWindow`.
- [x] E3 — Instância única em `main.cpp`: mutex `Local\SmartCoreTenant.InstanciaUnica.<hash>`, `EnumWindows` + `AllowSetForegroundWindow` + mensagem registrada, bypass dos hooks `--veloapp-*`.
- [x] E4 — Canal `smartcore/janela` (`mostrar`, `removerIcone`); `aviso_nativo_desktop.dart` e `auto_update_native.dart`.
- [x] E5 — `release-windows.yml`: encerrar e esperar a instância do Setup antes de abrir a do feed.

### V — Validação
- [x] E6 — `dart format` e `flutter analyze` locais; ensaio `ci/release-windows-bandeja` (build do runner, assinatura, e2e de auto-update); PR → `dev` com CI verde; code review; tag `win-v0.2.4-beta.2`.
  Feito: PR #18 mesclado na `dev` (merge `3b5f5d1d`, CI 48213060416 verde, Deploy → DEV
  48213060422 ok); release `win-v0.2.4-beta.2` publicado pelo run 48213092866 (sucesso, 09/12 02:39 UTC).
- [x] Roteiro manual dos critérios de aceite 1–8 no beta. O dono testou o beta e confirmou em
  2026-12-09 ("funcionou bem"); no servidor, login, refresh e reconexões do `StreamAtendimentos`
  do app (grpc-dart) aparecem sem erro.

### C — Confirmação
- [x] Registrar as pendências (checagem periódica de update, iniciar com o Windows, central de libs).
  - Checagem periódica de update com o app na bandeja: entregue no próprio PR #18 (commit `974bb418`).
  - Central de libs: `doc_dev/libs/flutter/flutter.md` ganhou a seção "Embedder Windows: lifecycle e
    MethodChannel C++" e foi criado `doc_dev/libs/rust/velopack.md` (2026-12-09).
  - Iniciar com o Windows: **pendente**, fora do escopo deste plano (sem pedido do dono).
  - Tag final `win-v0.2.4`: decisão do dono, depois do beta testado.
- [ ] Arquivar a pasta em `.context/plans/archive/app-windows-bandeja/` (skill plan-restructuring, etapa 7).

## Restrições

- Sem build nem testes na máquina local; o C++ do runner só compila no ensaio ou na tag.
- Mudança só de cliente desktop: sem `tracing`, sem `audit_log`, sem dado sensível (detalhado por
  etapa no plano completo).
- Este canônico foi escrito à mão, no formato dos demais. O MCP dotcontext não conectou nesta
  sessão (CONNECT_TIMEOUT), então `scaffoldPlan`, `workflow-init`, `plan link` e `syncMarkdown`
  ficam por fazer quando ele voltar. Não usar `plan.commitPhase`.
