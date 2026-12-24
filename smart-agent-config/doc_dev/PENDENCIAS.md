# Pendências do Smart Core v2

**Última atualização:** 24/12/2026

**Como atualizar:** marque `[x]` ao concluir e escreva ao lado a data e o link do CI ou do
deploy. Pendência nova entra no fim da seção certa (nos agentes, no fim do tema certo). O item
concluído pode ficar marcado onde está ou passar para o histórico (seção 3).

- [1. Pendências dos agentes](#1-pendências-dos-agentes-técnicas-sem-depender-do-dono)
- [2. Pendências que dependem da sua decisão](#2-pendências-que-dependem-da-sua-decisão)
- [3. Concluídas](#3-concluídas-histórico-resumido)

## 1. Pendências dos agentes (técnicas, sem depender do dono)

### Contatos

Plano 47 (`planejamento/47-plano-reformulacao-contatos.md`): nada técnico pendente. Os testes em
aparelho são do dono (decisão 7).

### Conversa e atendimento

- [ ] Conferir critério a critério os planos antigos com critérios em aberto (N9 a N13, CRM, regras do bot, tempo real). Motivo: não se sabe o que falta de fato. Ref.: `.context/plans/`.

### IA e mídia

- [ ] Reconhecer o crédito do Google esgotado (erro 402) como "sem crédito". Motivo: hoje a falta de crédito não é identificada.
- [ ] Criar alerta próprio para falha na análise de mídia. Motivo: a falha passa sem aviso.
- [ ] Corrigir a auditoria que registra "analisada e anexada" mesmo quando a análise falha. Motivo: o registro engana o diagnóstico. Ref.: `server/apps/worker/src/main.rs`.
- [ ] Reprocessar a mídia que ficou sem análise (imagens de 22 e 23/12) e recuperar as que falharam. Motivo: conteúdo de cliente ficou sem leitura.
- [ ] Fazer o robô responder sem a base de conhecimento quando o embedding falhar. Motivo: hoje a falha derruba a resposta.
- [ ] Rever os prazos que estouram 8 s: reserva do texto sem prazo, transcrição sem prazo e soma das etapas. Motivo: a resposta pode passar do limite.
- [ ] Impedir que o link assinado de mídia apareça no log. Motivo: o link dá acesso ao arquivo.
- [ ] Avisar quando a escalada da Maritaca perder o modelo maior e limpar nomes `gemini-*` da configuração da empresa. Motivo: a perda é silenciosa.
- [ ] Contar tokens por função e por provedor. Motivo: hoje só a sugestão de escrita e o Jev contam.
- [ ] Validar o par provedor/modelo. Motivo: aceita combinação que não existe.
- [ ] Tratar nome de provedor desconhecido como erro. Motivo: hoje cai na OpenAI com a chave da OpenAI.
- [ ] Remover `GOOGLE_API_KEY_FREE`, que não tem uso. Motivo: confunde a configuração.
- [ ] Corrigir os textos que ainda falam em cota gratuita. Motivo: a cota gratuita não existe mais para a chave em uso. Ref.: planos 46 e 48, `.context/docs/security.md`, comentário em `responder_jev`.
- [ ] Manter a reserva da Maritaca quando o principal for Google. Motivo: hoje a reserva some. Ref.: `ia_engine/src/ia_engine/config/models.py`.
- [ ] Configurar reserva de imagem em outra conta (depende da decisão 2). Motivo: hoje a imagem fica sem leitura se o Google recusar.
- [ ] Avaliar mascarar dado pessoal também na conversa (LGPD). Motivo: só a sugestão de escrita mascara.
- [ ] Entregar ao `ia_engine` só as variáveis que ele usa. Motivo: recebe o arquivo de ambiente inteiro, com credenciais que não usa.
- [ ] Evitar que o prazo da chamada completa do Jev (8 s) repita a chamada quando há escalada. Motivo: chamada em dobro.
- [ ] Desligar o fallback de permissões quando houver dados suficientes (o momento é a decisão 23). Motivo: é uma proteção de transição.

Maritaca: a chave cadastrada na dev é a de teste do dono. Não há tarefa técnica; só a decisão 6.

### Sugestão de escrita

- [ ] Medir com 30 frases quando houver cobrança ativa no Google (depende da decisão 1). Motivo: falta a medição da fase F8. Ref.: `planejamento/46-plano-sugestao-de-escrita.md`.

### Infraestrutura

- [ ] Fazer o workflow do Windows falhar quando não publicar no feed. Motivo: hoje termina verde sem publicar. Ref.: `.github/workflows/release-windows.yml`.
- [ ] Deixar de usar superusuário no banco da aplicação (dev e prod usam a conta de administrador; a migração de role está prevista e não foi aplicada). Motivo: com superusuário a proteção por empresa não vale.
- [ ] Levar à `main`, com a próxima release, a correção dos 8 avisos de segurança do Rust (job de advisories no PR 22). Motivo: os avisos seguem na `main`.

### Continuidade e vigia

- [ ] Conferir a instalação do vigia no servidor. Motivo: foi copiado à mão, porque o instalador não pode ser usado para teste local.
- [ ] Confirmar, na próxima parada por limite, que o relatório da retomada chega sozinho à sessão aberta. Motivo: a correção ainda não foi vista em uso real. Ref.: branch `fix/continuidade-wake-sessao-aberta`.

### Documentação

- [ ] Manter este arquivo em dia ao fim de cada entrega. Motivo: é a lista única de pendências.

### Organização do repositório

- [ ] Fechar o controle do dotcontext do workflow de encaminhamento, parado na fase E em `wt-docs`. Motivo: a entrega está pronta; falta só o registro.
- [ ] Listar as branches remotas já mescladas (cerca de 105), sem apagar. Motivo: a exclusão depende da decisão 18.

## 2. Pendências que dependem da sua decisão

- [ ] **1. Conferir a conta do Google.** No AI Studio: saldo, teto do projeto e recarga automática; se as duas chaves são do mesmo projeto; quem mais usa a conta de faturamento. Com crédito, mídia e medição voltam; sem crédito, continuam falhando. Custo: a recarga que você fizer.
- [ ] **2. Autorizar a OpenAI (`gpt-5.6-luna`) como reserva de imagem.** Se autorizar, a imagem tem segunda opção, mas fotos de clientes vão a mais um provedor; se não, a imagem depende só do Google. Custo: cobrança por uso.
- [ ] **3. Cadastrar a chave de reserva da transcrição na OpenAI.** Com a chave, o áudio tem segunda opção; sem ela, a reserva segue desligada. Custo: cobrança por uso.
- [ ] **4. Ligar a sugestão de escrita para as empresas, só depois da medição.** Ligando, os atendentes passam a usar; não ligando, o recurso fica parado. Custo: uso da IA.
- [ ] **5. Aprovar os tetos de gasto:** Google US$ 10 (aviso em US$ 5), Maritaca R$ 50, Jev US$ 5, OpenAI e Groq US$ 3. Aprovando, há limite e aviso; não aprovando, o gasto segue sem o teto proposto. Custo: até os valores acima.
- [x] **6. Trocar as chaves da Maritaca, da Groq e o par do MCP da dev.** Resolvido em 24/12/2026 por sua decisão: o sistema está em dev, as chaves atuais ficam e a troca será feita no futuro. Sem custo.
- [ ] **7. Testar a beta no Windows:** contatos com aparelho real e dois números; sincronizar contatos; importar arquivo; foto em "Não atender"; "Completar pelo CNPJ"; aviso de atualização na próxima beta; correção de digitação ("nao" vira "não") e sublinhado; encaminhamento de várias mensagens. Aprovando, os itens seguem para a release; achando erro, ele entra na seção 1. Sem custo.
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

## 3. Concluídas (histórico resumido)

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
