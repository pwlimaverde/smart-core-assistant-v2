# Pendências do Smart Core v2

**Última atualização:** 24/12/2026

**Como atualizar:** marque `[x]` ao concluir e escreva ao lado a data e o link do CI ou do
deploy. Pendência nova entra no fim da seção certa (nos agentes, no fim do tema certo). O item
concluído pode ficar marcado onde está ou passar para o histórico (seção 3).

- [1. Pendências dos agentes](#1-pendências-dos-agentes-técnicas-sem-depender-do-dono)
- [2. Pendências que dependem da sua decisão](#2-pendências-que-dependem-da-sua-decisão)
- [3. Concluídas (histórico resumido)](#3-concluídas-histórico-resumido)
- [4. Revisão de pedidos](#4-revisão-de-pedidos)

## 1. Pendências dos agentes (técnicas, sem depender do dono)

### Contatos

Plano 47 (`planejamento/47-plano-reformulacao-contatos.md`): nada técnico pendente. Os testes em
aparelho são do dono (decisão 7).

### Conversa e atendimento

- [ ] Conferir critério a critério os planos antigos com critérios em aberto (N9 a N13, CRM, regras do bot, tempo real). Motivo: não se sabe o que falta de fato. Ref.: `.context/plans/`.

### IA e mídia

Fonte: relatório de IA de 24/12/2026 ("como a IA funciona hoje e o ideal"). A referência `R24` abaixo aponta para ele.

**Falhas sem aviso**

- [ ] Tratar o erro 402 (crédito do Google esgotado) como "sem crédito", e não como erro interno, com alerta próprio. Motivo: a IA para sem ninguém saber. Ref.: R24.
- [ ] Dar nova tentativa à mídia que falha, parar de registrar "analisada e anexada" quando a análise falhou e criar alerta próprio de mídia. Motivo: a mídia some, e o alerta atual só dispara com 20% de erro por 10 min. Ref.: R24, `server/apps/worker/src/main.rs`.
- [ ] Reprocessar a mídia que ficou sem análise (imagens de 22 e 23/12) e recuperar as que falharam. Motivo: conteúdo de cliente ficou sem leitura. Ref.: R24.
- [ ] Apurar a mídia recebida entre 15 e 19/12 sem análise. Motivo: a causa não está confirmada. Ref.: R24.

**Resposta do robô e prazos**

- [ ] Responder sem a base de conhecimento quando o embedding estiver fora do ar. Motivo: hoje a falha derruba a resposta. Ref.: R24.
- [ ] Rever a soma dos prazos, que passa de 8 s, e a repetição que refaz tudo até 3 vezes. Motivo: atraso e gasto repetido. Ref.: R24.
- [ ] Dar prazo à reserva do texto e à reserva da transcrição. Motivo: se a chamada travar, a reserva não entra a tempo. Ref.: R24.
- [ ] Evitar que o prazo da chamada completa do Jev (8 s) repita a chamada quando há escalada. Motivo: chamada em dobro.

**Modelo, provedor e reserva**

- [ ] Recuperar o modelo maior na escalada: o nome `gemini-*` é descartado sem aviso quando o provedor é a Maritaca. Limpar esses nomes da configuração da empresa e revisar o `gemini-2.5-flash` (desligado em 01/12/2026, redireciona para `gemini-3.5-flash-lite`). Motivo: a perda é silenciosa. Ref.: R24.
- [ ] Herdar classe e modelo juntos. Motivo: empresa só com `model` manda nome errado ao provedor global. Ref.: R24.
- [ ] Completar a verificação de nome no provedor do Jev e validar o par provedor/modelo. Motivo: provedor desconhecido cai na OpenAI, com a chave da OpenAI. Ref.: R24.
- [ ] Manter a reserva quando o principal voltar a ser o Google. Motivo: hoje a reserva some. Ref.: R24, `ia_engine/src/ia_engine/config/models.py`.
- [ ] Reserva de imagem em outra conta (OpenAI `gpt-5.6-luna`, enviando `reasoning` `none`); depende da decisão 2. Vídeo fica sem reserva: se falhar, reprocessar depois. Motivo: texto e mídia dependem da mesma chave do Google. Ref.: R24.
- [ ] Deixar a reserva da transcrição pronta na OpenAI e trocar `gpt-4o-mini-transcribe` antes de 26/02/2027 (o parâmetro de idioma muda); a ativação depende da decisão 3. Motivo: o modelo sai do ar. Ref.: R24.
- [ ] Conferir se `gpt-4o-mini` está configurado em algum ponto e trocar antes de 14/01/2027. Motivo: o modelo sai do ar. Ref.: comparativo do GPT-6 Luna de 23/12.

**Custo e dados pessoais**

- [ ] Medir tokens e gasto por função e por provedor, e ajustar o alerta do Jev. Motivo: hoje só a sugestão de escrita e o Jev contam, e o alerta só dispara em 50 milhões de tokens por dia. Ref.: R24.
- [ ] Impedir que o link assinado da mídia vá para o log (LGPD). Motivo: o link dá acesso ao arquivo. Ref.: R24.
- [ ] Mascarar telefone, documento e e-mail também na conversa, na imagem e no áudio, ou registrar por que não dá. Motivo: só a sugestão de escrita mascara. Ref.: R24.
- [ ] Entregar ao `ia_engine` só as variáveis que ele usa. Motivo: recebe o arquivo de ambiente inteiro. Ref.: R24.

**Limpeza**

- [ ] Ler o `PROMPT_TRANSCRIBE_RESUMO` ou tirá-lo da tela da empresa (prioridade baixa). Motivo: aparece na tela e não é usado. Ref.: R24.
- [ ] Remover `GOOGLE_API_KEY_FREE`, que não tem uso. Motivo: confunde a configuração. Ref.: R24.
- [ ] Corrigir os textos que ainda falam em cota gratuita. Motivo: ela não existe mais para a chave em uso. Ref.: planos 46 e 48, `.context/docs/security.md`, comentário em `responder_jev`.
- [ ] Desligar o fallback de permissões quando houver dados suficientes (o momento é a decisão 23). Motivo: é uma proteção de transição.

Maritaca: a chave cadastrada na dev é a de teste do dono. Não há tarefa técnica; só a decisão 6.

### Sugestão de escrita

- [ ] Medir com 30 frases quando houver cobrança ativa no Google (depende da decisão 1). Motivo: falta a medição da fase F8. Ref.: `planejamento/46-plano-sugestao-de-escrita.md`.

### Infraestrutura

- [ ] Fazer o workflow do Windows falhar quando não publicar no feed. Motivo: hoje termina verde sem publicar. Ref.: `.github/workflows/release-windows.yml`.
- [ ] Deixar de usar superusuário no banco da aplicação (dev e prod usam a conta de administrador; a migração de role está prevista e não foi aplicada). Motivo: com superusuário a proteção por empresa não vale.
- [ ] Incluir o banco do Evolution no backup periódico (o deploy depende de aprovação). Motivo: perder o banco obriga a parear o WhatsApp de novo. Ref.: auditoria de logs de 11/12.
- [ ] Definir teto de memória para o container do site (`smart-core-site`). Motivo: hoje não há limite. Ref.: auditoria de logs de 11/12.
- [ ] Conferir se o ruído do `otel-collector` e o erro `regular_low` da sessão do WhatsApp ainda aparecem, e tratar. Motivo: apontados em 11/12, sem confirmação de correção.
- [ ] Levar à `main`, com a próxima release, a correção dos 8 avisos de segurança do Rust (job de advisories no PR 22). Motivo: os avisos seguem na `main`.

### Continuidade e vigia

- [ ] Conferir a instalação do vigia no servidor. Motivo: foi copiado à mão, porque o instalador não pode ser usado para teste local.
- [ ] Confirmar, na próxima parada por limite, que o relatório da retomada chega sozinho à sessão aberta. Motivo: a correção ainda não foi vista em uso real. Ref.: branch `fix/continuidade-wake-sessao-aberta`.

### Documentação

- [ ] Fechar as marcações do plano 43 (cache stampede): o código está na `dev` (E1 a E3) e o `.context/docs/architecture.md` já descreve os caches, mas o plano segue na fase E com 0%. Motivo: parece inacabado sem estar.
- [ ] Manter este arquivo em dia ao fim de cada entrega. Motivo: é a lista única de pendências.

### Organização do repositório

- [ ] Fechar o controle do dotcontext do workflow de encaminhamento, parado na fase E em `wt-docs`. Motivo: a entrega está pronta; falta só o registro.
- [ ] Listar as branches remotas já mescladas (cerca de 105), sem apagar. Motivo: a exclusão depende da decisão 18.

## 2. Pendências que dependem da sua decisão

- [ ] **1. Conferir a conta do Google.** No AI Studio: se o saldo voltou (a última imagem analisada com sucesso foi em 22/12), se a chave está no plano pago, teto do projeto e recarga automática; se as duas chaves são do mesmo projeto; quem mais usa a conta de faturamento. Com crédito, mídia e medição voltam; sem crédito, continuam falhando. Custo: a recarga que você fizer.
- [ ] **2. Autorizar a OpenAI (`gpt-5.6-luna`) como reserva de imagem.** Se autorizar, a imagem tem segunda opção, mas fotos de clientes vão a mais um provedor; se não, a imagem depende só do Google. Custo: cobrança por uso.
- [ ] **3. Cadastrar a chave de reserva da transcrição na OpenAI.** Com a chave, o áudio tem segunda opção; sem ela, a reserva segue desligada. Custo: cobrança por uso.
- [ ] **4. Ligar a sugestão de escrita para as empresas, só depois da medição.** Ligando, os atendentes passam a usar; não ligando, o recurso fica parado. Custo: uso da IA.
- [ ] **5. Aprovar os tetos de gasto:** Google US$ 10 (aviso em US$ 5), Maritaca R$ 50, Jev US$ 5, OpenAI e Groq US$ 3. Aprovando, há limite e aviso; não aprovando, o gasto segue sem o teto proposto. Custo: até os valores acima.
- [x] **6. Trocar as chaves da Maritaca, da Groq e o par do MCP da dev.** Resolvido em 24/12/2026 por sua decisão: o sistema está em dev, as chaves atuais ficam e a troca será feita no futuro. Sem custo.
- [ ] **7. Testar a beta no Windows:** contatos com aparelho real e dois números; sincronizar contatos; importar arquivo; foto em "Não atender"; "Completar pelo CNPJ"; aviso de atualização na próxima beta; correção de digitação ("nao" vira "não") e sublinhado; encaminhamento de várias mensagens; bot ligado e desligado por contato e "ativar/desativar todos"; mensagens do WhatsApp erradas ou faltando (queixa de 15/12). Aprovando, os itens seguem para a release; achando erro, ele entra na seção 1. Sem custo.
- [ ] **8. Informar o número certo dos 4 contatos com 14 ou mais dígitos.** Informando, são corrigidos; sem a informação, ficam como estão. Sem custo.
- [ ] **9. Autorizar a release v0.2.5 de produção** (RC, tag e aprovação do environment `prod`). Autorizando, a produção recebe as novidades; a correção de contatos (F0) pode ir antes como hotfix. Sem custo extra.
- [ ] **10. Aprovar o PR 22 (telefones mascarados no Loki) e o deploy de infraestrutura.** Aprovando, os telefones deixam de ficar legíveis no log; não aprovando, continuam. Sem custo. [PR 22](https://github.com/pwlimaverde/smart-core-assistant-v2/pull/22)
- [ ] **11. Aprovar o PR 23 (webhook de produção pelo `provider_edge`) e depois reconectar as instâncias.** Aprovando, a produção passa pelo intermediário, com uma reconexão; não aprovando, segue no caminho atual. Sem custo. [PR 23](https://github.com/pwlimaverde/smart-core-assistant-v2/pull/23)
- [ ] **12. Aprovar a ida do Grafana à `main`.** Aprovando, o webhook de exemplo sai e os alertas novos são ativados; não aprovando, ficam como estão. Sem custo.
- [ ] **13. Autorizar retirar `WEBHOOK_RATE_LIMIT_ENFORCE` do secret de produção.** Autorizando, a variável sai; não autorizando, permanece. Sem custo.
- [ ] **14. Marcar janela para reiniciar o VPS** (o Ubuntu pede). Marcando, a produção sai do ar por alguns minutos; adiando, a atualização fica pendente. Sem custo.
- [ ] **15. Refazer o login do Claude no VPS antes de 11/01/2027** (data a confirmar). Se vencer, as sessões no servidor param. Sem custo extra.
- [ ] **16. Decidir sobre a assinatura do app Windows** (certificado para a versão 1.0.0). Com certificado, o app sai assinado; sem ele, o Windows continua avisando na instalação. Custo: certificado pago.
- [ ] **17. Definir quem pode ver o histórico das conversas.** É regra de produto: restringir protege os dados; liberar facilita o atendimento. Sem custo.
- [ ] **18. Autorizar a exclusão das branches remotas já mescladas.** Autorizando, o repositório fica limpo; não autorizando, elas permanecem. Sem custo.
- [ ] **19. Escolher a regra de build no servidor** (o `CLAUDE.md` global se contradiz: proíbe e autoriza). Proibir protege a memória da produção; liberar permite compilar no VPS, com risco de derrubar a stack. Sem custo.
- [ ] **20. Backup externo no R2: criar bucket e credencial.** Criando, há cópia fora do servidor; sem isso, o backup fica só no VPS. Custo: recurso pago.
- [ ] **21. Decidir sobre o resumo do site do cliente (C5, opcional).** Fazendo, a ficha ganha o resumo; não fazendo, nada muda. Custo: pode ter.
- [ ] **22. Manter o Gemini para mídia ou preparar a Maritaca para PDF.** Recomendação atual: manter o Gemini; preparar a Maritaca exige desenvolvimento. Custo: uso do provedor escolhido.
- [ ] **23. Decidir quando desligar o fallback de permissões.** Desligando, vale só a permissão configurada; adiando, a proteção de transição continua. Sem custo.
- [ ] **24. Aplicar as correções apontadas pela análise do `/doctor prompt-audit`** (links quebrados no `CLAUDE.md` do projeto, instrução que manda apagar um arquivo hoje versionado, aviso de arquivo "auto-gerado", documentação de ferramentas antiga). Aplicando, os agentes param de seguir instrução errada; não aplicando, o risco continua. A contradição de build é a decisão 19. Sem custo.
- [ ] **25. Confirmar o contrato e os créditos da Maritaca** (aceite do DPA, nota fiscal, validade dos créditos e saldo). Com créditos, o limite sobe; sem compra, fica em 60 requisições por minuto. Custo: a compra de créditos.

## 3. Concluídas (histórico resumido)

- [x] 13/12/2026: correção de cache stampede (plano 43, E1 a E3, merges `53870480` e `c75b14ad`)
- [x] 22/12/2026: imagem colada no chat, aprovada (`v0.2.5-beta.41`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/50948147557))
- [x] 22/12/2026: auditoria do servidor, 1ª rodada (`beta.42`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/50953386829))
- [x] 22/12/2026: auditoria do servidor, 2ª rodada (`beta.43`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/50961095529))
- [x] 22/12/2026: encaminhamento de mídia, aprovado (`beta.44`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/50971964626))
- [x] 22/12/2026: reserva da transcrição entregue desligada; agenda no app e renovação de sessão (`beta.45`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51066302416))
- [x] 22/12/2026: completar CNPJ na ficha (`beta.46`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51068947447))
- [x] 22/12/2026: aviso de atualização do app (`beta.47`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51078149319))
- [x] 22/12/2026: encaminhamento de várias mensagens (`beta.48`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51080859929))
- [x] 22/12/2026: contatos F0 a F6 (`beta.49` a `beta.55`, [último deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51156599933))
- [x] 22/12/2026: sugestão de escrita, F1 a F7 e alertas (até `beta.59`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51192725850); medição pendente na seção 1)
- [x] 23/12/2026: retomada automática acorda a sessão aberta com o relatório ([deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51238786383))
- [x] 23/12/2026: Maritaca como padrão de texto na dev (`beta.60` e `beta.61`, [deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51248021638))
- [x] 23/12/2026: vigia sem alarme falso ([deploy](https://github.com/pwlimaverde/smart-core-assistant-v2/actions/runs/51246524022))
- [x] 24/12/2026: lista de pendências organizada neste arquivo

## 4. Revisão de pedidos

Conferência, em 24/12/2026, dos pedidos desta conversa que ainda não têm confirmação sua ou
decisão registrada. Os já confirmados (avatares, lista branca, imagem colada e encaminhamento de
mídia) não aparecem. As caixas de marcar ficam nas seções 1 e 2; aqui só a situação.

| Pedido | Status | O que falta |
|---|---|---|
| Intermediário de webhooks para dev e prod | Pendente do dono | Dev concluída; produção no PR 23 (decisão 11) |
| Levar para produção o que foi aprovado (pedido de 11/12) | Pendente do dono | A produção segue na `v0.2.4`; falta tag e aprovação da `v0.2.5` (decisão 9) |
| Corrigir o que os logs do servidor apontarem | Pendente técnico | Backup do banco do Evolution, teto do site, ruído de log (seção 1, Infraestrutura) |
| Bot ligado e desligado por contato, com "todos" | Concluído na dev, sem seu teste | Testar (decisão 7) |
| Corrigir mensagens erradas ou faltando no WhatsApp | Concluído na dev, sem sua confirmação | Conferir no uso (decisão 7) |
| Auditoria de cache stampede e correção | Concluído (merges `53870480`, `c75b14ad`) | Só fechar as marcações do plano 43 (seção 1) |
| Sincronizar contatos, importar arquivo e buscar CNPJ | Concluído (`beta.45` e `beta.46`) | Testar (decisão 7) |
| Plano de contatos: lista, vínculo com cliente, vários números, juntar | Concluído (`beta.49` a `beta.55`) | Testar (decisão 7) e informar 4 números (decisão 8) |
| Encaminhar várias mensagens | Concluído (`beta.48`) | Testar (decisão 7) |
| Aviso de atualização do app | Concluído (`beta.47`) | Ver o aviso na próxima beta (decisão 7) |
| Sugestão de escrita (plano 46) | Entregue até `beta.59`; medição pendente | Crédito no Google (decisão 1), medir, depois ligar (decisão 4) |
| Maritaca como padrão de texto | Concluído na dev (`beta.60` e `beta.61`) | Contrato e créditos (decisão 25); ajustes da seção 1 |
| Reserva da transcrição na OpenAI | Entregue desligada (`beta.45`) | Cadastrar a chave (decisão 3) |
| Retomada automática e "continue" na sessão aberta | Concluído, falta ver em uso real | Próxima parada por limite (seção 1) |
| Correção do vigia | Concluído (merge `e50028e2`) | Conferir a instalação no servidor (seção 1) |
| Análise da dica de auditoria (`/doctor prompt-audit`) | Análise entregue; nada aplicado | Decidir se aplica (decisões 19 e 24) |
| Comparativos de Groq, Maritaca, GPT-6 Luna e Gemini | Recomendações entregues | Sua decisão (decisões 2 e 22) |
| Relatório da IA e o ideal para deixar (24/12) | Relatório entregue; correções não iniciadas | Seção 1, IA e mídia; decisões 1, 2, 3 e 5 |
| Organizar as pendências e encerrar o que estiver ok | Concluído neste arquivo | Nenhuma execução em curso no registro; o que resta está nas seções 1 e 2 |
