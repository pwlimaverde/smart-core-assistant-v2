---
type: plan
name: "Contatos e clientes: lista branca na tela de contatos, importação da agenda do celular e cadastro de cliente por CNPJ"
planSlug: contatos-lista-branca-agenda-cnpj
description: "Lista branca (whatsapp_whitelist existente, que descarta na entrada) gerida na tela de contatos e respeitada pelo lote de IA; sincronização da agenda que o WhatsApp sincronizou com a conexão (GET /user/contacts da evolution-go), por pergunta no pareamento (uma vez por conexão) e por botão \"Sincronizar contatos\", que cria os novos e atualiza só o nome dos existentes, nunca apaga, preserva IA e lista branca, com prévia e desfazer; importação de arquivo exportado do celular (vCard .vcf 2.1/3.0/4.0 e CSV) lido no servidor, com as mesmas regras; consulta de CNPJ (inclui alfanumérico) por fontes públicas gratuitas em cascata, com cache, limite, retrato do cartão CNPJ e observações sugeridas com origem e data."
summary: "Revisão 2. Fases A1 → (A2 ∥ D1) → D2 (lista branca e arquivo), C0 (CNPJ alfanumérico, em paralelo), B0 gate → B1 → B2 → B3 (sincronização da agenda com pergunta no pareamento), C1 → C2 → C3 (CNPJ), C4 opcional, C5 fora do ciclo (decisão do dono). Migrações reservadas 0060/0062/0063/0064 (0061 liberada)."
status: filled
progress: 0
generated: "2026-12-16"
scaffoldVersion: "2.0.0"
agents:
  - type: "backend-specialist"
    role: "RPCs de lista branca, importação e consulta de CNPJ; porta application::consulta_cnpj; crate infrastructure_cnpj"
  - type: "database-specialist"
    role: "Migrações 0060 (vínculo da lista), 0062 (cartão CNPJ), 0063 (origem, lote e histórico de nome), 0064 (pergunta da agenda no pareamento); classificação por variantes do telefone"
  - type: "frontend-specialist"
    role: "Selo e ação de lista branca, pergunta no pareamento, botão Sincronizar contatos, importação de arquivo, busca de CNPJ no cadastro de cliente"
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
    status: "in_progress"
  - id: "phase-c"
    name: "Confirmation"
    prevc: "C"
    agent: "documentation-writer"
    status: "pending"
lastUpdated: "2026-12-22T13:30:00.000Z"
---

# Contatos e clientes: lista branca, agenda do celular e CNPJ

> **Estado (2026-12-22):** tudo na `dev`, menos a C5, que depende de decisão do dono. Merges: A1 `e604027c`, A2 `3d349b6d`, C0 `3233cd15`, D1 `f27aec49`, D2 `acef66bb`, B1 `9a40f6ab`, B2 `2df5f725`, B3 `b3d3eb2f`, C1 `8a71b3d7`, C2 `cf3d75ce`, C3 `9cbdcbc7`; C4 pela branch `feature/completar-cnpj-na-ficha`. Falta: teste do dono com um aparelho real e a ida a produção.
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
| D1 | Motor comum de importação (classificação, lote, histórico de nome, desfazer) + `ImportarContatosDeArquivo` (vCard/CSV no crate `domain_contatos`) | A1 | 0063 |
| D2 | Botão "Importar arquivo", prévia com mapeamento de colunas e histórico de lotes | A2, D1 | — |
| B0 | Gate: medir o store da conexão da dev e o tempo até a agenda chegar após o pareamento (só contagens e tempos) | — | — |
| B1 | `AgendaDoAparelho` no provedor + `ListarAgendaDaConexao`/`ContarAgendaDaConexao` no `data_whatsapp` | B0 | — |
| B2 | `SincronizarContatosDaAgenda` (reaproveita o motor da D1), `ContarAgendaDaConexao`, `ResponderPerguntaDaAgenda` | B1, D1 | 0064 |
| B3 | Pergunta no pareamento (Conexões e onboarding) + botão "Sincronizar contatos" e faixa de pendência | B2 | — |
| C1 | `ConsultarCnpj` (BrasilAPI → Minha Receita → CNPJá pública), cache 30 d, limite | C0 | — |
| C2 | Retrato do cartão e e-mail no cliente | C1 | 0062 |
| C3 | "Buscar CNPJ" no cadastro de cliente | C2 | — |
| C4 | Cadastro rápido na ficha do atendimento (opcional) | C3 | — |
| C5 | Resumo do site oficial / buscador (decisão do dono, fora do ciclo) | C3 | — |

## Decisões-chave
- A lista branca é a `whatsapp_whitelist` existente (descarta na entrada), com estado separado de `ia_ativa`. "Ativar todos" a pula e a conta à parte. Permissão `operacional:admin`.
- **Agenda (revisão 2):**
  - **Gatilhos:** a pergunta "Deseja sincronizar os contatos do celular?" logo após o pareamento, uma vez por conexão e com a resposta gravada sem telefone, e o botão "Sincronizar contatos" no topo da tela de contatos. Os dois leem o store da conexão.
  - **Chegada da agenda:** depois do pareamento ela chega sem aviso. O app conta a cada 5 s, até 3 min.
  - **Regra:**
    - novo entra;
    - existente tem **só o nome** atualizado, com histórico;
    - nada é apagado nem desativado;
    - IA de existente e lista branca não mudam;
    - excluído não volta;
    - LID sem número fica fora e é contado.
  - **Prévia:** sempre, com confirmação pelo número exato.
  - **Contato novo:** nasce com a IA desligada por padrão.
  - **Desfazer:** por 30 dias, só dos contatos criados; nunca reverte nome.
- **Arquivo (revisão 2):**
  - `.vcf` (2.1/3.0/4.0) e `.csv` (`,`/`;`, UTF-8/Windows-1252), lidos e normalizados no servidor (`domain_contatos`).
  - Tetos de 3 MB e 5.000 registros; fotos removidas no app.
  - Mesmas regras e mesmo desfazer da agenda; origem `arquivo`.
  - O arquivo bruto nunca é guardado.
  - Entra logo depois da A1.
- CNPJ: fontes gratuitas em cascata, sem QSA, observações como sugestão com fonte e data. A opção paga (CNPJá Pro ou Serpro) e o buscador web ficam como decisão do dono.

## Observabilidade e auditoria
Eventos de auditoria: `contato.lista_branca_alterada`, `contato.importacao_aplicada` (com `origem` e `gatilho`), `contato.importacao_desfeita`, `contato.pergunta_agenda_respondida` e `cliente.cnpj_consultado`, todos sem telefone, nome, nome de arquivo ou CNPJ. Os spans e as métricas estão descritos por fase no plano completo.
