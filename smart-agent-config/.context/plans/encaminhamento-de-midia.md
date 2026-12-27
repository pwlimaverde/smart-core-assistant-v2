---
type: plan
name: "Encaminhamento de mídia para atendimentos em aberto"
planSlug: encaminhamento-de-midia
description: "Encaminhar uma mídia da conversa para até 5 atendimentos em aberto, buscando por nome ou número, com cópia no servidor, envio espaçado, resultado por destino, idempotência e auditoria."
summary: "F1 migração 0069 e outbox agendado, F2 CopyObject no data_storage, F3 contrato e regras, F4 selo no provedor, F5 app, F6 verificação e beta."
status: done
progress: 100
generated: "2026-12-22"
scaffoldVersion: "2.0.0"
agents:
  - type: "database-specialist"
    role: "Migração 0069, outbox agendado, consulta de destinos"
  - type: "backend-specialist"
    role: "Cópia no storage, RPCs, worker e provedor"
  - type: "frontend-specialist"
    role: "Menu da bolha, diálogo de seleção, selo"
  - type: "test-writer"
    role: "Integração e widget tests"
  - type: "code-reviewer"
    role: "Revisão antes do merge"
docs:
  - "architecture.md"
  - "data-flow.md"
  - "security.md"
  - "testing-strategy.md"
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
    required_sensors: [tests-passing]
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
lastUpdated: "2026-12-22T12:00:00.000Z"
---

# Encaminhamento de mídia para atendimentos em aberto

> **Estado (2026-12-22):** F1 a F6 implementadas e mescladas na `dev` (`05dd08bf`), servidor na
> `v0.2.5-beta.44` e app Windows na `win-v0.2.5-beta.1`. Falta o teste manual com WhatsApp real
> (item 3 da F6): o único tenant da dev tem contatos de clientes, então nada foi enviado.
> **Fechamento (27/12/2026):** entrega concluída e registro PREVC encerrado. O teste manual passa
> ao item A6 do plano `fechamento-completo-v2`.

- **Plano completo** (fonte da verdade): [plano_completo_encaminhamento-de-midia.md](./encaminhamento-de-midia/plano_completo_encaminhamento-de-midia.md)
- **Documentação auxiliar:** [info_aux_encaminhamento-de-midia.md](./encaminhamento-de-midia/info_aux_encaminhamento-de-midia.md)
- **Cópia de referência:** `doc_dev/planejamento/45-plano-encaminhamento-de-midia.md`

| Fase | Entrega | Depende de | Migração |
|---|---|---|---|
| F1 | Migração e outbox com envio agendado | — | 0069 |
| F2 | `CopiarObjeto` no `data_storage` | — | — |
| F3 | `ListarDestinosEncaminhamento` e `EncaminharMidia` | F1, F2 | — |
| F4 | Selo "Encaminhada" no provedor e correção do dead-letter | F3 | — |
| F5 | App: menu, busca, seleção e resultado | F3 | — |
| F6 | Revisão, CI, beta e verificação na dev | F4, F5 | — |
