---
type: plan
name: "Fotos de perfil dos contatos e beta do app Windows"
planSlug: avatares-contatos-e-beta-windows
description: "Religar a foto de perfil dos contatos (parser do /user/avatar, sincronização com trava e concorrência limitada fora do consumidor, gatilho Picture e Contact/PushName) e mostrar o avatar no lugar das iniciais no app Windows, publicando a beta win-v0.2.4-beta.5."
summary: "Três entregas pelo pipeline entrega-continua: E1 parser e cliente do avatar, E2 sincronização religada, E3 avatar na lista de contatos do app Windows + beta. Miniatura de imagem (JPEGThumbnail) fica para a segunda fase."
status: filled
progress: 100
generated: "2026-12-10"
scaffoldVersion: "2.0.0"
agents:
  - type: "backend-specialist"
    role: "Parser do avatar, fila da foto no worker, eventos Picture/Contact no ingress, presign na lista de contatos"
  - type: "frontend-specialist"
    role: "Avatar com foto na lista de contatos do app Windows"
  - type: "devops-specialist"
    role: "Deploy da dev e release beta do Windows"
  - type: "code-reviewer"
    role: "Review de cada entrega antes do merge"
docs:
  - "architecture.md"
  - "data-flow.md"
  - "security.md"
phases:
  - id: "phase-p"
    name: "Planning"
    prevc: "P"
    agent: "architect-specialist"
    status: "completed"
  - id: "phase-r"
    name: "Review"
    prevc: "R"
    agent: "architect-specialist"
    status: "completed"
  - id: "phase-e"
    name: "Execution"
    prevc: "E"
    agent: "backend-specialist"
    status: "completed"
    required_sensors: [ci-verde]
    required_artifacts: [handoff-summary]
  - id: "phase-v"
    name: "Validation"
    prevc: "V"
    agent: "test-writer"
    status: "completed"
  - id: "phase-c"
    name: "Confirmation"
    prevc: "C"
    agent: "documentation-writer"
    status: "completed"
lastUpdated: "2026-12-11T05:15:00.000Z"
---

# Fotos de perfil dos contatos e beta do app Windows

Artefatos detalhados:
- Plano completo: `.context/plans/avatares-contatos-e-beta-windows/plano_completo_avatares-contatos-e-beta-windows.md`
- Documentação auxiliar: `.context/plans/avatares-contatos-e-beta-windows/info_aux_avatares-contatos-e-beta-windows.md`

## Entregas

| # | Branch | Conteúdo | Estado (`execucao.py`) |
|---|---|---|---|
| E1 | `fix/avatar-parser-evolution` | `AvatarResp` com alias `URL`, prazo de 25 s, falha transitória ≠ sem foto, testes com o JSON real | `avatar-parser-evolution` |
| E2 | `feature/avatar-sincronizacao-religada` | Gatilho pelo quadro/contato (reverte 16c51978), fila própria (2/32), pausa de 5 min, prazo 40 s, `Picture`, `Contact`/`PushName` | `avatar-sincronizacao-religada` |
| E3 | `feature/avatar-windows-contatos` | `MyContato.foto_url`, presign na lista, `AvatarDoContato` na lista de contatos; beta `win-v0.2.4-beta.5` | `avatar-windows-contatos` |

## Critérios de aceite

- CI verde na branch e na `dev`; deploy da dev verde; review sem achados abertos.
- Na dev: um contato de teste com `foto_perfil` preenchido e o objeto no R2.
- `release-windows.yml` verde para `win-v0.2.4-beta.5`.
- Sem deploy de produção, sem tag `vX.Y.Z`.

## Execution History

> Last updated: 2026-12-11T05:15:00Z | Progress: 100%

| Entrega | Branch | Merge na `dev` | CI da `dev` | Deploy da dev (beta) |
|---|---|---|---|---|
| E1 parser e cliente do avatar | `fix/avatar-parser-evolution` | `f5884c1c` | 48705511399 | 48705511368 (`v0.2.5-beta.10`) |
| E2 sincronização religada | `feature/avatar-sincronizacao-religada` | `c4a11f6e` | 48707268299 | 48707268338 (`v0.2.5-beta.11`) |
| E3 avatar na lista de contatos | `feature/avatar-windows-contatos` | `b0e2e7bf` | 48709061719 | 48709061834 (`v0.2.5-beta.12`) |
| V1 avatar pelo JID completo | `fix/avatar-jid-canonico` | `9448a166` | 48712913409 | 48712908216 (`v0.2.5-beta.13`) |
| V2 unzip no runner Windows | `fix/ci-windows-unzip` | `990b0303` | 48712913409 | 48712913431 (`v0.2.5-beta.14`) |
| V3 e2e do Windows sem corrida | `fix/release-windows-e2e-instancias` | `0ce0feb4` | 48717029979 | 48717029974 (sem implantar: só workflow) |

- Beta do app Windows: `win-v0.2.4-beta.7` (run 48717034321, verde, publicada no
  releases_server). `beta.5` (runner sem `unzip`) e `beta.6` (corrida no e2e)
  falharam antes de publicar qualquer coisa; V2 e V3 corrigem os dois.
- Achado da validação (V1): o `GetAvatar` da evolution-go 0.7.3 prefixa `+` no
  número (`CreateJID`) e o IQ cru é descartado pelo WhatsApp (timeout de 75 s).
  O pedido passou a usar o JID completo. Na dev: só dígitos 500 em 76 s; JID
  completo 200 em 1 s. Depois do deploy, 15 contatos com foto (eram 0).
