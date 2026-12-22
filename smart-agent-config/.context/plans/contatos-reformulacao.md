---
type: plan
name: "Reformulação dos contatos"
planSlug: contatos-reformulacao
description: "Cadastro completo do contato, vínculo com cliente em três portas, empresa nos cards, vários números por contato, importação de cartão com vários números e junção de contatos com prévia e desfazer."
summary: "F0 para de apagar campos na edição; F1 campos, e-mails, paginação e busca; F2 vínculo e empresa nos cards; F3 números e conversa por número; F4 adicionar e importar números; F5 juntar, desfazer e sugerir; F6 fechamento e beta."
status: filled
progress: 0
generated: "2026-12-22"
scaffoldVersion: "2.0.0"
agents:
  - type: "database-specialist"
    role: "Migrações M1 a M4, gatilhos e teste de salto 54 para a última"
  - type: "backend-specialist"
    role: "Contratos, casos de uso, números, junção e desfazer"
  - type: "frontend-specialist"
    role: "Lista, edição, ficha, cards e telas de junção"
  - type: "security-auditor"
    role: "Permissões, isolamento entre empresas usuárias e LGPD"
  - type: "test-writer"
    role: "Integração com banco real, concorrência e widget"
  - type: "code-reviewer"
    role: "Revisão de cada fatia antes do merge"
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
    agent: "security-auditor"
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
lastUpdated: "2026-12-22T16:00:00.000Z"
---

# Reformulação dos contatos

> **Estado (2026-12-22):** planejado, sem código. Workflow PREVC do dotcontext não iniciado, porque
> `fix-cache-stampede-coalescencia` está ativo. Esta branch de docs entra na `dev` junto com a F0.

- **Plano completo** (fonte da verdade): [plano_completo_contatos-reformulacao.md](./contatos-reformulacao/plano_completo_contatos-reformulacao.md)
- **Documentação auxiliar:** [info_aux_contatos-reformulacao.md](./contatos-reformulacao/info_aux_contatos-reformulacao.md)
- **Pesquisa:** [pesquisa.md](./contatos-reformulacao/pesquisa.md)
- **Cópia de referência:** `doc_dev/planejamento/47-plano-reformulacao-contatos.md`

| Fase | Entrega | Depende de | Migração |
|---|---|---|---|
| F0 | Edição não apaga campos (app, servidor e MCP) | — | — |
| F1 | Campos completos, e-mails, paginação e busca | F0 | M1 |
| F2 | Vínculo nas três portas e empresa nos cards | F1 e merge de `feature/encaminhamento-multiplo` | M2 |
| F3 | Tabela de números, conversa por número, LID | F2 | M3 |
| F4 | Adicionar número e importar vários | F3 | — |
| F5 | Juntar, desfazer e sugerir | F3 (F4 para o atalho do número repetido) | M4 |
| F6 | Revisão, documentação e beta | F0 a F5 | — |

Números das migrações: 0071 a 0074, ou 0072 a 0075 se o plano 46 entrar antes. Conferir a cada merge.
