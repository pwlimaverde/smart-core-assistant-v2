---
type: plan
name: "Atualização do app Windows em tempo real"
planSlug: atualizacao-em-tempo-real
description: "O Smart Core Tenant no Windows percebe uma versão nova com o app aberto, sem precisar ser reaberto. Pergunta ao servidor a cada 5 min (GetVersaoDoApp com canal, lido do installers.json do releases_server com cache de 60 s), baixa em segundo plano pelo Velopack e aplica sozinho se a janela está na bandeja; com a janela visível, mostra a faixa \"Reiniciar agora / Depois\". Se o RPC não responde, consulta o feed direto a cada 30 min."
summary: "F1 contrato aditivo (canal, versao, publicada_em_ms); F2 control_plane ConsultarVersaoPublicada com cache de 60 s e single-flight; F3 runtime_api GetVersaoDoApp com canal (sem ListCoreSettings); F4 tenant_module consultarVersaoPublicada; F5 plugin download_update (frb sem StreamSink), VigiaDeVersao, faixa global, naBandeja no runner; F6 2º e2e \"app aberto\" no release-windows.yml; F7 PR para dev, deploy dev, tag win-v0.2.4-beta.4 e teste do dono."
status: filled
progress: 0
prevc_scale: MEDIUM
generated: "2026-12-09"
scaffoldVersion: "2.0.0"
agents:
  - type: "backend-specialist"
    role: "control_plane (ConsultarVersaoPublicada, cache) e runtime_api (GetVersaoDoApp com canal)"
  - type: "frontend-specialist"
    role: "Dart: tenant_module (versao), VigiaDeVersao, faixa global, UpdateChecker single-flight"
  - type: "mobile-specialist"
    role: "Plugin velopack_flutter (download_update + bindings frb 2.12.0) e método naBandeja no runner Win32"
  - type: "devops-specialist"
    role: "release-windows.yml: 2º e2e \"app aberto\"; ensaio ci/, tag beta"
  - type: "code-reviewer"
    role: "Revisão do diff Rust, Dart e C++ antes do merge na dev"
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
    agent: "backend-specialist"
    status: "completed"
    required_sensors: [flutter-analise-testes]
    required_artifacts: [handoff-summary]
  - id: "phase-v"
    name: "Validation"
    prevc: "V"
    agent: "devops-specialist"
    status: "pending"
  - id: "phase-c"
    name: "Confirmation"
    prevc: "C"
    agent: "documentation-writer"
    status: "pending"
---

# Atualização do app Windows em tempo real

> **Conferência de 22/12/2026:** F2, F5 e F6 comprovadas no código (merge `59d96837`). F1, F3, F4 e F7 seguem desmarcadas porque não foram conferidas subitem a subitem; o teste do dono continua pendente.

> Pedido do dono (2026-12-09): "a atualização automática acontece só ao abrir o app; o ideal é um
> campo de versão no servidor que dispara a atualização mesmo com o app aberto, e o app fica
> escutando".

## Artefatos detalhados

- **Plano completo** (verdade técnica, fases F1–F7, 20 correções aplicadas, Observabilidade &
  Auditoria por fase, riscos, critérios de aceite):
  `.context/plans/atualizacao-em-tempo-real/plano_completo_atualizacao-em-tempo-real.md`
- **Documentação auxiliar** (Velopack, flutter_rust_bridge 2.12, grpc Dart, embedder Windows,
  releases_server, rate limits, UX Electron/Squirrel):
  `.context/plans/atualizacao-em-tempo-real/info_aux_atualizacao-em-tempo-real.md`

## Decisão

Polling de 5 min (jitter de ±10%) do RPC existente `AdminService.GetVersaoDoApp` com `canal`. O
servidor lê o `installers.json` do `releases_server` (sem banco, sem migração; o releases_server
não muda), com cache de 60 s por canal no control_plane. Quando o RPC não responde (sem login,
servidor sem o campo, rede), o app consulta o feed do Velopack a cada 6 tiques (~30 min). O stream
de atendimentos fica de fora.

Download em segundo plano. A política depende do estado da janela:
- **na bandeja**: aplica e reinicia;
- **visível ou minimizada**: faixa "Versão X pronta — Reiniciar agora / Depois";
- **"Depois"**: aplica no próximo tique com a janela na bandeja ou, pelo auto-apply do Velopack,
  na próxima abertura.

## Fases

### P — Planejamento (concluída)
- Plano-base da conversa reestruturado contra a documentação e o código (20 correções; ver plano
  completo §3).

### R — Revisão (concluída na reestruturação)
- Decisões fechadas, com motivo no plano completo:
  - função `download_update` sem `StreamSink` no plugin;
  - `naBandeja` pelo canal da janela (minimizada também gera `hidden`);
  - sem `ListCoreSettings` no caminho com `canal`;
  - single-flight no cache e no `UpdateChecker`.

### E — Execução
- [ ] F1 — Contrato: `admin.proto` (`canal = 2`, `versao = 4`, `publicada_em_ms = 5`), `.fbs`
  gerados, stubs Dart `admin.pb.dart`/`admin.pbjson.dart`. (Proto e `.fbs` já alterados na working
  tree.)
- [x] F2 — control_plane: `ConsultarVersaoPublicada` em `releases.rs` + rota em `main.rs`;
  `validar_canal_de_consulta` (beta|stable); cache de 60 s com single-flight; cache velho na falha;
  testes sem rede.
  *Conferido em 22/12: merge `59d96837`; `ConsultarVersaoPublicada` em `releases.rs`.*
- [ ] F3 — runtime_api: `get_versao_do_app` com `canal` → control_plane (prazo 5 s), sem
  `ListCoreSettings`; `Validation` → `invalid_argument`, demais → `unavailable`; caminho sem `canal`
  intacto.
- [ ] F4 — tenant_module: `canal`/`versao`/`publicadaEmMs`; `consultarVersaoPublicada` exportada;
  timeout de 10 s; `AvisoVersao` oculto em build do Velopack.
- [x] F5 — App:
  - plugin: **sem alteração** (desvio, ver abaixo) — download por `getLatestUpdateInfo` +
    `checkAndDownloadUpdatesWithProgress().drain()` e prova pelo pacote em `<raiz>\packages`;
  - runner: método `naBandeja`;
  - `UpdateChecker`: single-flight + `baixarSeHouver`;
  - `vigia_de_versao.dart` e `faixa_de_atualizacao.dart` (`MaterialApp.builder`);
  - variáveis `SMARTCORE_UPDATE_INTERVALO_S` e `SMARTCORE_UPDATE_POLITICA=imediato`;
  - remover `checagem_na_bandeja.dart` e o teste dele.
  *Conferido em 22/12: merge `59d96837`; `vigia_de_versao.dart`, `faixa_de_atualizacao.dart` e os testes deles.*
- [x] F6 — `release-windows.yml`: 2º e2e "app aberto" (packId próprio, feed v1 e depois v2, PID
  original encerra, `sq.version` = v2 sem reabertura). Testes Rust e Dart novos.
  *Conferido em 22/12: passo "Auto-update com o app aberto" no `release-windows.yml`.*

### V — Validação
- [ ] F7 — `dart format`/`flutter analyze` locais; ensaio `ci/atualizacao-em-tempo-real`; PR →
  `dev` com CI verde; code review; merge `--no-ff`; deploy dev (runtime_api + control_plane); tag
  `win-v0.2.4-beta.4` com SHA-256 conferido.
- [ ] Teste do dono: app aberto e visível → faixa sem reabrir; na bandeja → atualiza sozinho;
  minimizado → faixa.

### C — Confirmação
- [ ] Registrar pendências:
  - reiniciar oculto depois do update automático na bandeja (C20);
  - tag final, produção e redeploy do releases_server (do dono).
- [ ] Arquivar em `.context/plans/archive/atualizacao-em-tempo-real/` (skill plan-restructuring,
  etapa 7).

## Restrições

- Sem build nem testes na máquina local: só `dart format`/`flutter analyze`; o resto vai para a CI
  e o ensaio.
- O releases_server não é alterado. Nenhuma tabela, migração ou secret novo.
- Observabilidade: `tracing` no control_plane e no runtime_api (`info` no refresh do cache, `warn`
  na falha). **Sem evento de auditoria** em todas as fases (metadado público, leitura). Nada
  sensível logado (detalhado por fase no plano completo).
- Central de libs atualizada nesta reestruturação: `doc_dev/libs/rust/velopack.md` e
  `doc_dev/libs/flutter/flutter_rust_bridge.md` (2026-12-09).
- Canonizado à mão: MCP dotcontext indisponível (timeout) em 2026-12-09. `scaffoldPlan`,
  `workflow-init`, `plan link` e `syncMarkdown` ficam por fazer quando ele voltar. Não usar
  `plan.commitPhase`.

## Desvios na execução

- **Plugin velopack_flutter intocado** (motivo: regerar os bindings do frb 2.12 só para uma função
  de download troca código gerado de terceiros por um ganho que a verificação do pacote já dá).
  O gateway pega o `UpdateInfo` (`getLatestUpdateInfo`), baixa pelo stream e só declara "baixada"
  se `packages\{FileName}` existir — o Velopack só renomeia para o nome final depois de conferir o
  SHA-256. Se o download falhar calado, o `updateAndRestart` do "Reiniciar agora" baixa de novo.
- **Sem sessão, o RPC não é chamado**: a checagem fica no `bootstrap` (`usuarioDaSessao()`), para a
  função exportada do `tenant_module` continuar testável sem `AuthService`.
- **Versão local**: `UpdateChecker.versaoInstalada()` (Velopack `currentVersion`), com o
  `SMARTCORE_APP_VERSAO` do build como reserva.
