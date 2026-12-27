# Checklist completo: Smart Core v2 (27/12/2026)

Na ordem de execução. IDs `A`/`B` são do balanço de 27/12; `X` são pontos achados na varredura. **[DONO]** marca o que só o dono faz (roteiro no fim do plano). O resto é dos agentes.

## F0. Imediato
- [ ] **X2.** URGENTE: subir de 30 para 45 dias a retenção de mídia da dev até B6 terminar; o descarte já começou em 27/12 e avança a cada dia
- [ ] **X1.** Trocar o par de chaves do MCP da dev, exposto em 27/12 no registro local da sessão, e apagar essas saídas (há também telefones nelas)
- [ ] **A25.** **[DONO]** Aprovar no GitHub o deploy de infra do PR 22
- [ ] **B31.** Conferir máscara de telefones no Loki e saúde da infra após A25
- [ ] **B1.** Atualizar o `PENDENCIAS.md` com o balanço e este plano; encerrar os registros já resolvidos
- [ ] **B29.** Registrar os tetos de gasto aprovados
- [ ] **B4.** Aplicar o teto de 128 MB ao container do site
- [ ] **B21.** Remover `GOOGLE_API_KEY_FREE` do banco da dev e `HUGGINGFACE_API_KEY`, se sem uso
- [ ] **A20.** Corrigir os 8 links e avisos errados dos `CLAUDE.md` e do `AGENTS.md`
- [ ] **B2.** Medir a sugestão de escrita com 30 frases
- [ ] **A15.** Aplicar o resultado de B2: liberar por atendente na dev ou manter bloqueada
- [ ] **B26.** Fechar os registros do plano 43 e do encaminhamento
- [ ] **X3.** **[DONO]** Limpar segredos antigos do `settings.local.json` da máquina local e revogar o token do GitHub que estava nele
- [ ] **A1.** **[DONO]** Refazer o login do Claude no VPS até 11/01/2027

## F1. CI e entrega
- [ ] **X4.** Fixar a versão do Rust no repositório e nos workflows (causa do CI vermelho)
- [ ] **X5.** Atualizar as actions em Node 20, ligar o Dependabot e reduzir o cache
- [ ] **X6.** Tornar bloqueante a auditoria de dependências (Rust, Python, Dart) e varrer as imagens
- [ ] **B7.** Workflow do Windows falhar quando não publicar no feed
- [ ] **X7.** Portões do canal estável do Windows: environment com aprovação, CI verde, token e identificador próprios
- [ ] **X8.** Impedir a volta automática inútil quando há migração, e testar a recusa de tag inválida no CI
- [ ] **X9.** Fechar o CORS por lista e informar o ambiente certo na telemetria

## F2. Mídia
- [ ] **B10.** Tirar o link assinado dos logs (dois motores e coletor)
- [ ] **B5.** Tratar 402 como sem crédito, parar o falso "analisada", criar métricas e alertas
- [ ] **B6.** Reanálise automática e reprocessamento do acervo ainda guardado, incluindo os áudios de 27/11 a 11/12

## F3. IA
- [ ] **B12.** Entregar aos motores só as variáveis usadas
- [ ] **B25.** Conferir no banco que ninguém depende do fallback de permissões
- [ ] **B3.** Trocar os modelos padrão da produção (migração 0078)
- [ ] **A21.** Desligar o fallback de permissões (mesma migração do B3)
- [ ] **B17.** Corrigir herança de modelo e provedor desconhecido
- [ ] **B15.** Responder sem a base quando o embedding falhar
- [ ] **B16.** Aplicar os novos prazos e repetições
- [ ] **B18 / A13.** Reserva de imagem no Google, em outro modelo; OpenAI desligada
- [ ] **B19 / A14.** Reserva da transcrição no Google; código da OpenAI atualizado e desligado
- [ ] **B20.** Medir tokens e gasto por função e provedor
- [ ] **B13.** Mascarar onde é viável e registrar onde não é
- [ ] **B22.** Fazer o `PROMPT_TRANSCRIBE_RESUMO` valer
- [ ] **B23.** Corrigir os textos sobre cota gratuita
- [ ] **A16.** Usar só modelos `-br-sp` da Maritaca e registrar o acordo de dados
- [ ] **A17.** Registrar o Gemini como padrão de mídia
- [ ] **A24.** Encerrar o resumo do site do cliente como "não fazer"

## F4. Dados, permissões e backup
- [ ] **A19.** Histórico visível só a quem acessa o fluxo, ao responsável e a administradores
- [ ] **A7.** Juntar os 4 contatos ao número real (são identificadores do WhatsApp) e barrar novos casos
- [ ] **B11.** Corrigir o script e tirar o superusuário da aplicação na dev, com 48 h de observação
- [ ] **B14.** Incluir o banco do Evolution no backup periódico
- [ ] **A18.** Ligar o backup externo cifrado no bucket atual, sem custo previsto
- [ ] **A18 (parte 2).** **[DONO]** Guardar fora do VPS a senha do backup e a `ENCRYPTION_KEY`
- [ ] **X10.** Ensaiar a restauração do backup externo, do Evolution e do dump da v1

## F5. Lacunas dos planos antigos (B24)
- [ ] **X11.** Auditar prioridade e filtros da exportação; teto de disparos não falhar aberto
- [ ] **X12.** Renomear conexão e distinguir "religando" de "precisa do celular"
- [ ] **X13.** Consultar auditoria por usuário e período
- [ ] **X14.** Testes de banco: busca, prioridade, atribuição, campos da IA, enriquecimento, roteamento por conexão
- [ ] **X15.** Testes de OAuth/MCP, `dry_run`, versão do app e permissões por papel
- [ ] **X16.** Testes de que valor, link e telefone não vão ao log
- [ ] **X17.** App reabrir oculto na bandeja após atualizar
- [ ] **X18.** Rajada e queda simulada no CI, para fechar os planos de desempenho e timeout
- [ ] **X19.** Ensaio sintético ponta a ponta na dev: assunto, etiqueta, campos, PDF, agente
- [ ] **B24.** Fechar critério a critério os planos antigos

## F6. App Windows no CI
- [ ] **X20.** Criar o teste de integração do app em Windows, cobrindo 7 dos 10 testes do A6

## F7. Preparo da produção
- [ ] **A11.** Atualizar e reiniciar o VPS às 02:30 (Brasília)
- [ ] **X21.** Ensaiar no CI as 20 migrações novas e as 0077 e 0078 sobre o esquema da produção
- [ ] **A8.** Tirar `WEBHOOK_RATE_LIMIT_ENFORCE` do secret da produção, com as demais mudanças
- [ ] **X22.** Criar a conta restrita na produção e ligar cotas e transcrição no mesmo secret
- [ ] **B7 (parte 2).** Publicar a próxima beta do Windows com tudo isso, para o teste do A6

## F8. Release `v0.2.5`
- [ ] **A6.** **[DONO]** Teste curto no aparelho real
- [ ] **B8.** Gerar o RC `v0.2.5-rc.1`
- [ ] **A9.** **[DONO]** Pedir a tag `v0.2.5` e aprovar a produção
- [ ] **A10.** **[DONO]** Aprovar o deploy de infra da release
- [ ] **B9.** Conferir a produção, subir o `VERSION` e atualizar o `CLAUDE.md`
- [ ] **B27.** Gerar a lista final de branches mescladas, com o SHA de cada uma
- [ ] **A22.** Excluir as branches listadas e ligar a exclusão automática
- [ ] **B28.** Confirmar a retomada na próxima parada por limite

## F9. Pacote de infraestrutura `v0.2.6`
- [ ] **X23.** Trocar o Promtail pelo Alloy, com métricas e alertas de host
- [ ] **X24.** Sonda externa gratuita e alerta do servidor de releases
- [ ] **X25.** Socket do Docker só por proxy e regras de firewall do Docker
- [ ] **X26.** Site por versão na stack da produção, com CSP e teste dos botões
- [ ] **X27.** Servidor de releases endurecido, versionado e com cópia externa
- [ ] **X28.** Tirar a web do tenant da produção e revisar os tetos de memória
- [ ] **X29.** **[DONO]** Pedir a tag `v0.2.6` e aprovar produção e infra
- [ ] **X30.** **[DONO]** Pedir a tag de ensaio `v0.2.7` e aprovar rollback, volta e hotfix

## F10. Operação real e evolução
- [ ] **A12.** **[DONO]** Criar as chaves de IA da produção antes da primeira empresa
- [ ] **X31.** **[DONO]** Parear o primeiro número da produção; o agente prova o isolamento
- [ ] **X32.** 72 h de tráfego real sem alerta; runbooks revistos
- [ ] **A23.** **[DONO]** Aprovar a publicação do app estável com o certificado próprio, SHA-256 e instruções; compra fora do escopo
- [ ] **X33.** Motor Jev como padrão, após 7 dias medidos na dev, e remoção do motor antigo
- [ ] **X34.** Sincronização de nomes de contatos com o WhatsApp
- [ ] **X36.** **[DONO]** Pedir e aprovar a `v0.3.0` e, após 72 h sem alerta, a `v1.0.0`
- [ ] **X35.** Limpar documentação antiga e arquivar os planos concluídos
