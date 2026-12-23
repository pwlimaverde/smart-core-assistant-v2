---
type: plan
name: "Maritaca como padrão de texto da dev"
planSlug: maritaca-padrao-dev
description: "Maritaca como provedor selecionável e padrão de texto da dev, com reserva automática em outro provedor, Jev mantido e mídia no Google e na Groq."
summary: "F1 provedor, F2 reserva automática, F3 modelo por empresa, F4 entrega, F5 configuração da dev, F6 validação."
status: filled
progress: 100
generated: "2026-12-23"
scaffoldVersion: "2.0.0"
agents:
  - type: "ai-specialist"
    role: "Provedor, reserva e modelo por empresa"
  - type: "database-specialist"
    role: "Migração 0076 e configuração"
  - type: "code-reviewer"
    role: "Revisão antes do merge"
docs:
  - "architecture.md"
  - "security.md"
phases:
  - id: "phase-p"
    name: "Planning"
    prevc: "P"
    agent: "ai-specialist"
    status: "completed"
  - id: "phase-e"
    name: "Execution"
    prevc: "E"
    agent: "ai-specialist"
    status: "completed"
  - id: "phase-v"
    name: "Validation"
    prevc: "V"
    agent: "code-reviewer"
    status: "completed"
lastUpdated: "2026-12-23T04:00:00.000Z"
---

# Maritaca como padrão de texto da dev

Plano: [plano_completo_maritaca-padrao-dev.md](./maritaca-padrao-dev/plano_completo_maritaca-padrao-dev.md) · Referências: [info_aux_maritaca-padrao-dev.md](./maritaca-padrao-dev/info_aux_maritaca-padrao-dev.md)
