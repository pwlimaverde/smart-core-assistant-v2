---
type: plan
name: "IA por contato na lista de contatos, com ativar/desativar todos e miniatura de imagem"
planSlug: bot-por-contato-e-miniatura
description: "Interruptor de IA por contato na lista de contatos e, em massa, Ativar IA de todos / Desativar IA de todos (escopo = busca atual, vazia = tenant inteiro; confirmação em dois passos com contagem exata; uma transação com teto de 5.000; um evento de auditoria por lote sem telefone), com foto garantida na lista e miniatura JPEGThumbnail nas mensagens de imagem."
summary: "Revisão 2: acrescenta F6 (ativar/desativar todos) às fases F0 telefone canônico, F1 foto garantida, F2 IA por contato no servidor, F3 interruptor no app, F4 miniatura na lista e F5 JPEGThumbnail. Ordem: F0 → F1 → F2 → F3 → F6 → F4 → F5."
status: filled
progress: 0
generated: "2026-12-11"
scaffoldVersion: "2.0.0"
agents:
  - type: "backend-specialist"
    role: "Coluna ia_ativa, barreira no worker, RPC individual e em lote, auditoria"
  - type: "database-specialist"
    role: "Migração 0055, filtro único da busca, transação do lote com trava consultiva"
  - type: "frontend-specialist"
    role: "Interruptor por contato, menu e diálogo de ativar/desativar todos, avatar e miniatura"
  - type: "security-auditor"
    role: "Escopo clientes:write, RLS do lote, auditoria sem PII"
  - type: "test-writer"
    role: "Integração do lote (contagens, corrida, teto, RLS) e widget tests"
  - type: "code-reviewer"
    role: "Review de cada entrega antes do merge"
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
    status: "pending"
lastUpdated: "2026-12-22T13:30:00.000Z"
---

# IA por contato na lista de contatos, com ativar/desativar todos e miniatura de imagem

> **Conferência de 22/12/2026:** F0 a F6 e as correções do review estão na `dev` (merges `75d5234e`, `5987de87`, `ed176ea7`, `e643738b`, `26b386ce`, `b3ce38af`, `3159c5d0`, `562d8d6d`; betas 15 a 21). Falta só levar a produção, que é decisão do dono.

Artefatos detalhados:
- Plano completo: `.context/plans/bot-por-contato-e-miniatura/plano_completo_bot-por-contato-e-miniatura.md`
- Documentação auxiliar: `.context/plans/bot-por-contato-e-miniatura/info_aux_bot-por-contato-e-miniatura.md`
- Cópia de referência: `doc_dev/planejamento/42-plano-bot-por-contato-e-miniatura.md`

## Entregas (fase E)

| # | Branch | Conteúdo | Depende de |
|---|---|---|---|
| F0 | `fix/telefone-canonico` | Normalização única do telefone (cadastro e webhook na mesma linha) | — |
| F1 | `feature/foto-garantida-lista` | `foto_url` sempre que há foto; sincronização ao listar | plano de avatares (concluído) |
| F2 | `feature/ia-por-contato-servidor` | `oraculo_contato.ia_ativa` (0055; backfill `TRUE`, default de coluna `FALSE`) + `tenants_tenantconfig.ia_contato_novo` (fábrica `FALSE`), barreira no worker, `DefinirIaDoContato`, auditoria `contato.ia_alterada` | F0 |
| F3 | `feature/ia-por-contato-app` | Interruptor por linha na lista de contatos | F2 |
| F6 | `feature/ia-em-massa-contatos` | `DefinirIaDosContatosEmLote` (simulação + confirmação), menu e diálogo na tela, auditoria `contato.ia_alterada_em_lote` | F2, F3 |
| F4 | `feature/miniatura-lista-contatos` | `AvatarDoContato` na lista | F1 |
| F5 | `feature/miniatura-jpegthumbnail` | Miniatura da imagem no chat antes do download | — |

## Regras de F6 (resumo)

- Escopo: contatos que casam com a busca da tela; busca vazia = todos do tenant.
- Excluídos nunca entram; inativos ficam de fora e são contados; já no estado pedido não são reescritos.
- Confirmação em dois passos (simulação → botão com a contagem exata), para ativar e desativar.
- Teto de 5.000 por operação; acima, nada muda e a tela pede para refinar a busca.
- Permissão `clientes:write`, igual ao interruptor individual.
- Uma transação com trava consultiva por tenant; corrida devolve `aplicado = false` com as contagens novas.
- Um evento de auditoria por lote com `contato_ids`, sem telefone, nome ou texto da busca.
- Não religa conversa assumida por humano; contato novo nasce conforme o padrão do tenant (`ia_contato_novo`, fábrica desligada; tenants existentes migram com `TRUE`; contatos existentes não mudam).

## Critérios de aceite

- CI verde na branch e na `dev`; deploy da dev verde; review sem achados abertos.
- Na dev: contato com IA desligada não recebe resposta (`bot.silenciado{motivo=contato}`).
- Na dev: "Desativar todos" com busca de 3 contatos mostra 3, altera 3 e grava 1 linha em `audit_log`; "Ativar todos" desfaz.
- Miniatura visível na lista e em mensagem de imagem de teste.
- Sem deploy de produção, sem tag `vX.Y.Z`.

## Execution History

> Last updated: 2026-12-12T01:48:29.943Z | Progress: 0%
