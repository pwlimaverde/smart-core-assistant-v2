---
type: plan
name: "Correção e sugestão de escrita no chat"
planSlug: sugestao-de-escrita
description: "Corrigir erros comuns ao digitar e, na pausa, sugerir pela IA uma versão melhor do texto, com botão Usar sugestão, controle por conversa e limites de custo."
summary: "F1 migração 0075 e contratos, F2 ia_engine, F3 rotas e limites, F4 chat, F5 configuração da empresa, F6 correção local, F7 sublinhado no Windows, F8 verificação e beta."
status: filled
progress: 95
generated: "2026-12-22"
scaffoldVersion: "2.0.0"
agents:
  - type: "database-specialist"
    role: "Migração 0075 e preferências"
  - type: "ai-specialist"
    role: "Feature sugerir_escrita no ia_engine"
  - type: "backend-specialist"
    role: "Caso de uso, rotas, limites e cache"
  - type: "frontend-specialist"
    role: "Barra de sugestão, controle, configuração e corretor"
  - type: "test-writer"
    role: "Testes de unidade, integração e widget"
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
    status: "pending"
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
lastUpdated: "2026-12-22T14:00:00.000Z"
---

# Correção e sugestão de escrita no chat

> **Estado (2026-12-22):** F1 a F7 na `dev`; da F8 falta só medir a IA, que depende de chave do Gemini
> com cobrança. Detalhes no topo do plano completo. Workflow PREVC do dotcontext não iniciado, porque
> `fix-cache-stampede-coalescencia` está ativo na fase V.

- **Plano completo** (fonte da verdade): [plano_completo_sugestao-de-escrita.md](./sugestao-de-escrita/plano_completo_sugestao-de-escrita.md)
- **Documentação auxiliar:** [info_aux_sugestao-de-escrita.md](./sugestao-de-escrita/info_aux_sugestao-de-escrita.md)
- **Cópia de referência:** `doc_dev/planejamento/46-plano-sugestao-de-escrita.md`

| Fase | Entrega | Depende de | Migração |
|---|---|---|---|
| F1 | Migração, configuração e contratos | merge das duas branches do app em andamento | 0075 |
| F2 | `SugerirEscrita` no `ia_engine` | F1 | — |
| F3 | Rotas, limites e cache | F1 | — |
| F4 | Sugestão e controle no chat | F2, F3 | — |
| F5 | Configuração da empresa | F1 | — |
| F6 | Correção automática local | F4 (mesmo campo de texto) | — |
| F7 | Sublinhado de erros no Windows | F4 (mesmo campo de texto) | — |
| F8 | Revisão, medição, CI e beta | F1 a F6 | — |
