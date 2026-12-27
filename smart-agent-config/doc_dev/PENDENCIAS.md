# Pendências do Smart Core v2

**Última atualização:** 27/12/2026

**Plano em execução:** [fechamento-completo-v2](../.context/plans/fechamento-completo-v2/plano_completo_fechamento-completo-v2.md)
(aceite, rollback e decisões por item). O estado item a item fica no
[checklist](../.context/plans/fechamento-completo-v2/checklist.md).

**Como atualizar:** o item do plano é marcado no checklist. Aqui entram a pendência nova, ainda fora
do plano (no fim da seção certa), a mudança no que depende do dono e o que foi concluído.

- [1. Pendências dos agentes](#1-pendências-dos-agentes)
- [2. Pendências do dono](#2-pendências-do-dono)
- [3. Tetos de gasto](#3-tetos-de-gasto)
- [4. Concluídas](#4-concluídas)
- [5. Decisões da lista anterior](#5-decisões-da-lista-anterior)

## 1. Pendências dos agentes

Todas são itens do plano. `A` e `B` vêm do balanço de 27/12; `X` são pontos achados depois.

| Fase | Assunto | Itens |
|---|---|---|
| F0 | Retenção de mídia da dev, par de chaves do MCP da dev, teto do site, chaves sem uso, medição da sugestão de escrita, máscara de telefones no Loki | X2, X1, B4, B21, B2, B31 |
| F1 | CI, auditoria de dependências, workflow e canal do Windows, deploy com migração, CORS | X5 a X9, B7 |
| F2 | Link assinado fora do log, 402 como sem crédito, reanálise da mídia | B10, B5, B6 |
| F3 | Modelos, prazos, reservas, medição de tokens, máscara, textos vencidos | B3, B12, B13, B15 a B20, B22, B23, A21 |
| F4 | Acesso ao histórico, contatos com identificador interno, conta restrita do banco, backups e restauração | A19, A7, B11, B14, A18, X10 |
| F5 e F6 | Lacunas e critérios dos planos antigos, testes, app Windows no CI | X11 a X20, B24 |
| F7 a F9 | Preparo da produção, release `v0.2.5` e pacote de infraestrutura `v0.2.6` | A11, A8, X21 a X30, B8, B9, B27, B28 |
| F10 | Operação real e evolução | X31 a X36 |

Fora do plano: nada.

## 2. Pendências do dono

Roteiro passo a passo na seção 6 do plano.

- [ ] **A25.** Aprovar o [deploy de infra do PR 22](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/52128383102) (em 27/12 ainda esperava aprovação).
- [ ] **X3.** Limpar segredos antigos do `settings.local.json` da máquina local e revogar o token que estava nele.
- [ ] **A1.** Refazer o login do Claude no VPS até 11/01/2027, 19:12 UTC.
- [ ] **A6.** Testar a beta no Windows, quando avisado. Inclui o que já está na dev sem o seu teste: contatos, agenda, importação, CNPJ, aviso de atualização, encaminhamento, bot por contato e foto em "Não atender".
- [ ] **A9 e A10.** Pedir a tag `v0.2.5` e aprovar o deploy de produção e o de infra.
- [ ] **A18 (parte 2).** Guardar fora do VPS a senha do backup e a `ENCRYPTION_KEY`.
- [ ] **X29 e X30.** Aprovar a `v0.2.6`, o ensaio de rollback e o hotfix `v0.2.7`.
- [ ] **A12 e X31.** Criar as chaves de IA da produção, com teto, e parear o WhatsApp.
- [ ] **A23.** Aprovar a publicação do app estável.
- [ ] **X36.** Pedir e aprovar a `v0.3.0` e a `v1.0.0`.

## 3. Tetos de gasto

Aprovados em 27/12/2026 e aplicados pelo dono nos painéis dos provedores (não conferidos daqui).
Registro também em [`security.md`](../.context/docs/security.md); o alerta em 80% de cada teto é o
item B20.

| Provedor | Teto |
|---|---|
| Google | US$ 10 (aviso em US$ 5) |
| Maritaca | R$ 50 |
| Jev | US$ 5 |
| OpenAI | US$ 3 |
| Groq | US$ 3 |

## 4. Concluídas

### 25 a 27/12/2026

- [x] 27/12: plano `fechamento-completo-v2` mesclado na `dev` (`7b26c46d`).
- [x] 27/12: PR 22 (telefones mascarados no Loki) na `main` e de volta à `dev`. Falta o deploy de infra (A25) e a conferência (B31).
- [x] 27/12: PR 23 (webhook de produção pelo `provider_edge`) na `dev` (`decf81dc`, `v0.2.5-beta.63`). Vale na produção só com a tag.
- [x] 27/12: conta do Google conferida pelo dono; tetos de gasto aprovados e aplicados (A2 a A5, A26).
- [x] 27/12: regra de build definida: nada compila no servidor, só no CI (antiga decisão 19).
- [x] 27/12: versão do Rust fixada no repositório e nos workflows (X4, `3259aa85`).
- [x] 27/12: consulta no banco, ninguém depende do fallback de permissões (B25).
- [x] 27/12: **C5 (resumo do site do cliente) encerrado:** não será feito (A24). Retomar exige plano novo.
- [x] 27/12: Maritaca só com modelos `-br-sp`, sem comprar créditos; Gemini mantido para mídia (A16, A17).
- [x] 27/12: registros do plano 43, do encaminhamento de mídia e do vigia fechados (B26). Vigia ativo e igual ao repositório.
- [x] 27/12: ruído do `otel-collector` e erro `regular_low` sem ocorrência na conferência do balanço.
- [x] 27/12: registros de execução já entregues encerrados no roteador (B1).
- [x] 26/12: comando do roteador em Rust e CI verde (`v0.2.5-beta.62`).

### Até 24/12/2026

- [x] 13/12: correção de cache stampede (plano 43, E1 a E3, `v0.2.5-beta.24`)
- [x] 22/12: imagem colada no chat, aprovada (`beta.41`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/50948147557))
- [x] 22/12: auditoria do servidor, 1ª e 2ª rodadas (`beta.42` e `beta.43`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/50961095529))
- [x] 22/12: encaminhamento de mídia, aprovado (`beta.44`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/50971964626))
- [x] 22/12: reserva da transcrição (desligada), agenda no app e renovação de sessão (`beta.45`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51066302416))
- [x] 22/12: CNPJ na ficha, aviso de atualização e encaminhamento de várias mensagens (`beta.46` a `beta.48`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51080859929))
- [x] 22/12: contatos F0 a F6 (`beta.49` a `beta.55`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51156599933))
- [x] 22/12: sugestão de escrita, F1 a F7 e alertas (até `beta.59`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51192725850); medição é o B2)
- [x] 23/12: Maritaca como padrão de texto na dev (`beta.60` e `beta.61`), retomada automática na sessão aberta e vigia sem alarme falso
- [x] 24/12: chaves da Maritaca e da Groq mantidas na dev por decisão do dono (o par do MCP passou ao item X1)

## 5. Decisões da lista anterior

Numeração de 24/12, para rastrear. As escolhas e os motivos estão na seção 4 do plano.

| Decisões | Destino |
|---|---|
| 1, 5 | Resolvidas em 27/12 (conta do Google e tetos) |
| 2, 3 | Reservas de imagem e de áudio no Google; OpenAI desligada (A13, A14) |
| 4 | Liberar por atendente na dev se passar na medição; padrão global bloqueado (A15) |
| 6 | Resolvida em 24/12; par do MCP em X1 |
| 7, 8 | Teste no Windows (A6); os 4 contatos são corrigidos sem o dono (A7) |
| 9 a 13 | A9, A10, A5 e A8 |
| 14, 15 | Reinício do VPS (A11); login (A1) |
| 16, 20 | Certificado próprio (A23); backup cifrado no bucket atual, sem recurso pago (A18) |
| 17, 18 | Histórico por fluxo, responsável ou administrador (A19); branches mescladas excluídas com lista de SHA (A22) |
| 19 | Resolvida: só CI compila |
| 21, 22, 25 | C5 não será feito; Gemini para mídia; Maritaca sem compra de créditos |
| 23, 24 | Desligar o fallback junto do B3 (A21); correções do `prompt-audit` aplicadas nos documentos do projeto (A20) |
