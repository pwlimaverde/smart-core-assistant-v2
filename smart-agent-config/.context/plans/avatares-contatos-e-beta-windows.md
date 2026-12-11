---
type: plan
name: "Fotos de perfil dos contatos e beta do app Windows"
planSlug: avatares-contatos-e-beta-windows
description: "Religar a foto de perfil dos contatos (parser do /user/avatar, sincronização com trava e concorrência limitada fora do consumidor, gatilho Picture e Contact/PushName) e mostrar o avatar no lugar das iniciais no app Windows, publicando a beta win-v0.2.4-beta.5."
summary: "Três entregas pelo pipeline entrega-continua: E1 parser e cliente do avatar, E2 sincronização religada, E3 avatar na lista de contatos do app Windows + beta. Miniatura de imagem (JPEGThumbnail) fica para a segunda fase."
status: filled
progress: 0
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
    status: "pending"
    required_sensors: [ci-verde]
    required_artifacts: [handoff-summary]
  - id: "phase-v"
    name: "Validation"
    prevc: "V"
    agent: "test-writer"
    status: "pending"
  - id: "phase-c"
    name: "Confirmation"
    prevc: "C"
    agent: "documentation-writer"
    status: "pending"
lastUpdated: "2026-12-10T01:03:59.717Z"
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

> Last updated: 2026-12-10T01:03:59.717Z | Progress: 0%
