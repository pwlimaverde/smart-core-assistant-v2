---
type: plan
name: "Fechamento completo das pendências da v2"
planSlug: fechamento-completo-v2
description: "Leva todas as pendências abertas em 27/12/2026 até a conclusão: segurança, mídia, IA, permissões, testes, release v0.2.5, pacote de infraestrutura e pós-release, com todas as decisões tomadas."
summary: "F0 imediato; F1 CI e entrega; F2 mídia; F3 IA; F4 dados e permissões; F5 lacunas dos planos antigos; F6 teste do app no CI; F7 preparo do servidor; F8 release v0.2.5; F9 pacote de infra v0.2.6; F10 operação real e evolução."
status: filled
progress: 0
generated: "2026-12-27"
scaffoldVersion: "2.0.0"
agents:
  - type: "devops-specialist"
    role: "CI, release, servidor, backup, observabilidade"
  - type: "ai-specialist"
    role: "Motores de IA, reservas, prazos, medição"
  - type: "backend-specialist"
    role: "Worker, permissões, reanálise de mídia"
  - type: "database-specialist"
    role: "Migrações 0077 e 0078, conta restrita, testes de banco"
  - type: "frontend-specialist"
    role: "Telas e testes do app Windows"
  - type: "security-auditor"
    role: "Segredos, dados pessoais em log"
  - type: "test-writer"
    role: "Testes que faltam dos planos antigos"
  - type: "code-reviewer"
    role: "Revisão antes de cada merge"
  - type: "documentation-writer"
    role: "PENDENCIAS, runbooks, arquivamento"
docs:
  - "architecture.md"
  - "security.md"
  - "testing-strategy.md"
  - "development-workflow.md"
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
lastUpdated: "2026-12-27T16:30:00.000Z"
---

# Fechamento completo das pendências da v2

- **Plano completo** (fonte da verdade): [plano_completo_fechamento-completo-v2.md](./fechamento-completo-v2/plano_completo_fechamento-completo-v2.md)
- **Checklist de execução:** [checklist.md](./fechamento-completo-v2/checklist.md)
- **Origem:** `doc_dev/PENDENCIAS.md` e o balanço de 27/12/2026.

| Fase | Entrega | Depende de |
|---|---|---|
| F0 | Correções imediatas, sem código de produto | nada |
| F1 | CI, versões fixas e portões de entrega | F0 |
| F2 | Mídia sem falha silenciosa e reanálise | F0 |
| F3 | IA: modelos, prazos, reservas, medição | F2 |
| F4 | Permissões, conta de banco restrita, backups | F1 |
| F5 | Lacunas dos planos antigos (código e testes) | F1 |
| F6 | Teste do app Windows no CI | F1 |
| F7 | Reinício do VPS e segredo da produção | F0 a F6 |
| F8 | Release `v0.2.5` | F7, testes e pedido do dono |
| F9 | Pacote de infraestrutura `v0.2.6` | F8 |
| F10 | Primeira empresa, `v1.0.0`, evolução | F9 |
