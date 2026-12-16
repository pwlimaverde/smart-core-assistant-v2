---
type: plan
name: "Contatos e clientes: lista branca na tela de contatos, importação da agenda do celular e cadastro de cliente por CNPJ"
planSlug: contatos-lista-branca-agenda-cnpj
description: "Lista branca (whatsapp_whitelist existente, que descarta na entrada) gerida na tela de contatos e respeitada pelo lote de IA; importação sob demanda dos contatos da agenda que o WhatsApp sincronizou com a conexão (GET /user/contacts da evolution-go), com prévia, sem alterar existentes e com desfazer; consulta de CNPJ (inclui alfanumérico) por fontes públicas gratuitas em cascata, com cache, limite, retrato do cartão CNPJ e observações sugeridas com origem e data."
summary: "Fases A1 → A2 (lista branca), C0 (CNPJ alfanumérico, em paralelo), B0 gate → B1 → B2 → B3 (agenda), C1 → C2 → C3 (CNPJ), C4 opcional, C5 fora do ciclo (decisão do dono). Migrações reservadas 0060/0061/0062."
status: filled
progress: 0
generated: "2026-12-16"
scaffoldVersion: "2.0.0"
agents:
  - type: "backend-specialist"
    role: "RPCs de lista branca, importação e consulta de CNPJ; porta application::consulta_cnpj; crate infrastructure_cnpj"
  - type: "database-specialist"
    role: "Migrações 0060 (vínculo da lista), 0061 (origem e importação), 0062 (cartão CNPJ); classificação por variantes do telefone"
  - type: "frontend-specialist"
    role: "Selo e ação de lista branca, diálogo de importação, busca de CNPJ no cadastro de cliente"
  - type: "security-auditor"
    role: "LGPD da agenda e do QSA, permissões operacional:admin, auditoria sem PII"
  - type: "test-writer"
    role: "Integração com banco real, fixtures anonimizadas do provedor e das fontes de CNPJ, widget tests"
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
    status: "pending"
  - id: "phase-e"
    name: "Execution"
    prevc: "E"
    agent: "backend-specialist"
    status: "pending"
    required_sensors: [tests-passing]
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
lastUpdated: "2026-12-16T00:00:00.000Z"
---

# Contatos e clientes: lista branca, agenda do celular e CNPJ

> **Estado:** planejamento concluído (P); nada implementado. Workflow não avançado.
> **Cópia de referência:** `doc_dev/planejamento/44-plano-contatos-lista-branca-agenda-cnpj.md`.

## Artefatos
- **Plano completo** (fonte da verdade técnica): [plano_completo_contatos-lista-branca-agenda-cnpj.md](./contatos-lista-branca-agenda-cnpj/plano_completo_contatos-lista-branca-agenda-cnpj.md)
- **Documentação auxiliar**: [info_aux_contatos-lista-branca-agenda-cnpj.md](./contatos-lista-branca-agenda-cnpj/info_aux_contatos-lista-branca-agenda-cnpj.md)

## Fases

| Fase | Entrega | Depende de | Migração |
|---|---|---|---|
| A1 | Lista branca no servidor: `DefinirListaBrancaDoContato`, selo na listagem, lote de IA pula a lista | — | 0060 |
| A2 | Lista branca na tela de contatos | A1 | — |
| C0 | CNPJ alfanumérico (crate `domain_clientes`) | — (paralela) | — |
| B0 | Gate: medir o store da conexão da dev (só contagens) | — | — |
| B1 | `AgendaDoAparelho` no provedor + `ListarAgendaDaConexao` no `data_whatsapp` | B0 | — |
| B2 | `ImportarContatosDaAgenda` (simulação, confirmação, desfazer) | B1, A1 | 0061 |
| B3 | Diálogo "Importar do celular" | B2 | — |
| C1 | `ConsultarCnpj` (BrasilAPI → Minha Receita → CNPJá pública), cache 30 d, limite | C0 | — |
| C2 | Retrato do cartão e e-mail no cliente | C1 | 0062 |
| C3 | "Buscar CNPJ" no cadastro de cliente | C2 | — |
| C4 | Cadastro rápido na ficha do atendimento (opcional) | C3 | — |
| C5 | Resumo do site oficial / buscador (decisão do dono, fora do ciclo) | C3 | — |

## Decisões-chave
- A lista branca é a `whatsapp_whitelist` existente (descarta na entrada), com estado separado de `ia_ativa`. "Ativar todos" a pula e a conta à parte. Permissão `operacional:admin`.
- A agenda é importada por botão, a partir do store da conexão. Entram só itens com nome da agenda e telefone. Existentes, excluídos e números da lista branca nunca são alterados nem recriados. A IA dos importados vem desligada por padrão. Há desfazer por 30 dias.
- CNPJ: fontes gratuitas em cascata, sem QSA, observações como sugestão com fonte e data. A opção paga (CNPJá Pro ou Serpro) e o buscador web ficam como decisão do dono.

## Observabilidade e auditoria
Eventos de auditoria: `contato.lista_branca_alterada`, `contato.importacao_aplicada`, `contato.importacao_desfeita` e `cliente.cnpj_consultado`, todos sem telefone, nome ou CNPJ. Os spans e as métricas estão descritos por fase no plano completo.
