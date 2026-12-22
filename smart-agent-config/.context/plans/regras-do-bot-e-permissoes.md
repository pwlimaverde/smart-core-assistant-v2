---
type: plan
name: "Regras do bot e permissões"
planSlug: regras-do-bot-e-permissoes
description: "As sete lacunas que N9, N10, N11 e N12 não cobrem. Três decidem o produto: a confiança da IA é descartada e quem decide o transbordo é a auto-avaliação do LLM; não há como calar o bot de um número nem religá-lo numa conversa; e a fila não se distribui sozinha. Uma é segurança: qualquer usuário sem escopo explícito nasce podendo escrever, e não existe papel somente-leitura. As outras três são operação: conversa abandonada nunca encerra, ninguém é avisado de uma atribuição, e o superusuário não registra pagamento nem gere usuários."
summary: "Delta verificado contra os quatro planos existentes por busca textual: confianca, rodizio, resposta_bot, bot_pode_atender, inatividade, derivar_escopos, viewer e PaymentRecord não aparecem em nenhum deles. Levantado em 2026-09-06 a partir dos docs 29, 30, 31 e 32."
status: filled
progress: 0
generated: "2026-09-06"
scaffoldVersion: "2.0.0"
agents:
  - type: "security-auditor"
    role: "Fallback de escopos, papel somente-leitura e quem pode calar o bot"
  - type: "backend-specialist"
    role: "Faixas de confiança com veto, rodízio de atendentes e encerramento por inatividade"
  - type: "frontend-specialist"
    role: "Controles de bot na conexão e na ficha; telas do superusuário"
  - type: "architect-specialist"
    role: "Contrato de realtime com destinatário — hoje o evento não tem para quem ir"
  - type: "test-writer"
    role: "Regressão de autorização e de decisão do bot"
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
    required_sensors: [rust-rapido, flutter-analise-testes]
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
---

# Regras do bot e permissões

> **Conferência de 22/12/2026:** o andamento real está nos docs 36, 37 e 38 (pendências fechadas em 23/09); os `status: pending` das fases eram do molde original. As marcações abaixo foram conferidas no código em `362ee935`; o que ficou aberto traz o motivo.

> **Este plano é só o delta.** N9, N10, N11 e N12 já cobrem mídia, chat, quadro,
> ficha, IA analítica, conexões, whitelist, clientes, e-mail e cutover. O que
> sobrou são sete itens — e três deles decidem o comportamento do produto.

## Artefatos detalhados

- **Plano completo** (verdade técnica, com arquivo:linha):
  [plano_completo_regras-do-bot-e-permissoes.md](./regras-do-bot-e-permissoes/plano_completo_regras-do-bot-e-permissoes.md)
- **Documentação auxiliar**:
  [info_aux_regras-do-bot-e-permissoes.md](./regras-do-bot-e-permissoes/info_aux_regras-do-bot-e-permissoes.md)

## Fontes de requisito

- [32 — Cobertura de N9–N12 e o delta real](../../doc_dev/planejamento/32-cobertura-n9-n12-e-o-delta-real.md) — **por que estes sete e não outros**
- [30 — Fluxo ponta a ponta v1 × v2](../../doc_dev/planejamento/30-fluxo-atendimento-ponta-a-ponta-v1-x-v2.md) — F1, F2, F3, F6, F7
- [29 — Lacunas: usuários e configuração](../../doc_dev/planejamento/29-mapeamento-lacunas-v1-v2-usuarios-e-config.md) — L3 revisada, L7
- [31 — Superfície da v1](../../doc_dev/planejamento/31-superficie-completa-v1-rotas-celery-admin.md) — N3, N4 (reclassificações)

## Decisões de produto já tomadas — não reabrir

| Tema | Decisão |
|---|---|
| Faixas de confiança | 0.5 / 0.8 como padrão, **configuráveis por tenant** |
| Quem manda no transbordo | A faixa numérica tem **veto** sobre o `transferir_atendimento` do LLM |
| Baixa confiança | **Atribui** a um atendente (rodízio), não só enfileira |
| Desligar o bot | **Dois níveis**: instância e conversa, **com caminho de volta** |
| Inatividade | Encerra por inatividade, **padrão 30 min, por tenant** |

## Entregas

| Bloco | Lacuna | O que fazer | Estado |
|---|---|---|---|
| **D4** | L3 🚨 | **Fallback de escopos**, em 3 passos: medir → migrar → fechar. Criar papel somente-leitura | passo 1 ✅ · 2 e 3 **esperam tráfego** |
| **D1** | F1 | Gravar `confianca_resposta` (deploy 1) → **veto por faixa** sobre o `transferir_atendimento` do LLM (deploy 2) | deploy 1 ✅ · deploy 2 **espera histórico** |
| **D2** | F3 | **Rodízio** por `data_ultima_atribuicao`, respeitando `disponivel` e `max_atendimentos_simultaneos` | ✅ |
| **D3** | F2 / L7 | `resposta_bot` na instância + caminho para **religar** o `bot_pode_atender` da conversa | ✅ |
| **D5** | F6 | Encerramento por inatividade no scheduler (**construção nova** — a v1 não tinha) | ✅ |
| **D6** | F7 | Notificar o atendente (**construção nova**; exige decisão de contrato de realtime) | ⛔ **bloqueado** — decisão de contrato |
| **D7** | doc 31 | ~~`PaymentRecord` (registro manual)~~ e gestão global de usuários pelo superusuário | ✅ (ver correção abaixo) |

## Correções ao levantamento (verificadas em código)

| Afirmação original | O que se mediu |
|---|---|
| *"o superusuário não registra pagamento"* (D7) | **Falso.** `RegisterPayment` está completo do `admin.proto` (l. 917) à tela: `grpc_web.rs:2125`, `RegisterPaymentUsecase` no DI (`admin_module.dart`), `billing_page.dart`. O que faltava era só a **gestão global de usuários** |
| *"rodízio: construir"* (D2) | **Já existia e nunca foi chamado.** `buscar_disponivel_round_robin`, `atualizar_ultima_atribuicao` e `contar_atendimentos_em_andamento` estão na 0005 e só eram exercitados por teste. O trabalho foi corrigir três defeitos (sem trava de concorrência, contagem de carga divergente da consulta irmã, filtro por departamento em vez de fluxo) e **ligar à transferência** |
| — (achado fora do plano) | `GetFichaUsecase` reconstruía a ficha campo a campo para ordenar as notas; o campo novo do D3 caía no padrão e a tela dizia "a IA responde" numa conversa calada. Corrigido com `copyWith` no modelo |

## Sequência

```
D4                       (segurança primeiro; e mexer em permissão depois que a equipe cresce é mais caro)
D1 → D2                  (transbordar para fila que ninguém puxa é trocar resposta ruim por silêncio)
D3, D5, D7               (independentes)
D6                       (por último: depende de D2 e do realtime do desktop, que é da N9)
```

## Riscos principais

- 🚨 **D4 mexe em quem já trabalha.** Apertar o fallback sem medir antes derruba
  acesso em produção. Os três passos não são zelo — são a ordem correta.
- 🚨 **D1 muda o comportamento visível da IA.** Ligar o veto sem histórico de
  confiança é calibrar no escuro; o deploy de medição é obrigatório.
- **D6 exige decisão de contrato.** `AtendimentoEvent` não tem destinatário e o
  canal é um só por tenant: filtrar no cliente vaza atribuição alheia.
- **D3 tem uma tranca deliberada.** `desatribuir` não religa o bot **de
  propósito** (documentado no trait). A entrega acrescenta a porta, não remove a
  tranca.
- **D5 não pode disparar a pesquisa de satisfação** — conversa abandonada e
  conversa resolvida são desfechos diferentes.

## Definition of Done

- [x] Existe papel somente-leitura, e ele **não** consegue escrever — provado por teste.
  *Conferido em 22/12: teste `viewer_nao_escreve_em_lugar_nenhum`.*
- [ ] Nenhum usuário nasce com escopo de escrita por omissão.
  *Em 22/12: aberto: o fallback por papel segue ligado até a decisão do dono (P18); teste `o_fallback_atual_ainda_da_escrita_a_quem_nao_e_admin`.*
- [x] `confianca_resposta` gravada em toda resposta do bot.
- [ ] Confiança abaixo do piso transfere **e atribui**, mesmo com o LLM dizendo o contrário.
  *Em 22/12: aberto: o veto tem teste (`test_veto_transfere_abaixo_do_piso_mesmo_com_o_llm_confiante`); a atribuição depois do veto não foi comprovada ponta a ponta.*
- [x] Limiares editáveis por tenant.
  *Conferido em 22/12: `confianca_minima_transferencia` e `confianca_minima_automatica` gravados por tenant em `adapters/operacional.rs`.*
- [x] Bot silenciável por instância e por conversa, **com caminho de volta**.
- [x] Atendimento parado encerra sozinho, sem disparar pesquisa de satisfação
      (garantido pela estrutura: arquiva como `arquivado`, e o gatilho da
      pesquisa só age em `resolvido`).
- [x] O atendente é avisado do atendimento que recebeu, sem ver os dos outros.
  *Conferido em 22/12: `payload_da_atribuicao` dirige o aviso ao login do atendente; teste `sem_atribuicao_ou_sem_login_nao_ha_quem_avisar`.*
- [x] Superusuário registra pagamento manual (já existia) e gere usuários
      (`AdminListUsers` / `AdminSetUserActive`, com recusa a bloquear o próprio
      acesso no servidor).
- [ ] Sensores `rust-rapido` e `flutter-analise-testes` verdes.
      ⚠️ `flutter-analise-testes` verde. Em `rust-rapido`, `fmt` e
      `clippy --all-targets -- -D warnings` estão verdes, mas **os testes não
      rodaram**: as ferramentas MSVC e o Windows SDK foram desinstalados da
      máquina em 2026-09-08 (`VC\Tools\MSVC` ausente, `Windows Kits\10` só com
      `UnionMetadata`), e sem `dbghelp.lib` nenhum binário de teste linka.
      Reparar pelo Visual Studio Installer (carga "Desenvolvimento para desktop
      com C++") e reexecutar.

## Fora de escopo

Tudo o que já tem plano: **N9** (mídia, chat, quadro, ficha, realtime no
desktop), **N10** (`Analyse`, assunto, tags, entidades, upload, feedback),
**N11** (conexões, departamento, whitelist, clientes PJ, e-mail, senha, convite,
dead-letter, `CoreSettings`, expiração de assinatura, enquete/lista/botões),
**N12** (cutover) e **`cadastro-retomavel-e-pagamento`**.
