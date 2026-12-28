---
type: doc
name: security
description: Security policies, authentication, secrets management, and compliance requirements
category: security
generated: 2026-05-29
status: filled
scaffoldVersion: "2.0.0"
---

## Security Model

O isolamento multi-tenant é a preocupação central. Dois mecanismos em profundidade:

1. **Filtro obrigatório por `tenant_id`** em toda consulta na aplicação (primeira barreira).
2. **Row-Level Security (RLS) do PostgreSQL** — banco recusa leitura/escrita sem `tenant_id` no contexto da sessão.

## Multi-Tenant Isolation

- `tenant_id UUID NOT NULL` em **todas** as tabelas de domínio.
- Ao abrir uma conexão: `SET app.current_tenant = '<uuid>'` antes de qualquer query.
- Policies RLS por tabela rejeitam rows sem `tenant_id` correspondente.
- Redis: namespace por tenant (`tenant:<id>:*`) em cache e presença.
- Event bus: envelope Redis Streams sempre carrega `tenant_id`; consumers validam antes de processar.
- Storage de mídia: prefixo/bucket segregado por tenant.

## Dados pessoais dos contatos

- **Escopos:** editar, vincular empresa e mexer em números pede `clientes:write`. Prévia, juntar,
  desfazer, listar junções, sugestões e "não são a mesma pessoa" pedem `operacional:admin`, na
  borda **e** no `data_postgres`.
- **Log, trace, métrica e auditoria** levam só ids, contagens e nomes de campo. Nunca telefone,
  e-mail, nome ou observação.
- **Eliminação a pedido do titular** alcança `oraculo_contato` (inclusive as linhas com
  `metadados.unido_a`), `oraculo_contato_telefone`, `oraculo_contato_email`,
  `contato_nome_historico`, `oraculo_atendimento.telefone_conversa`, `whatsapp_contact`,
  `telefone_limpeza_log` e `contato_uniao_item`.
- **Fotos das junções** (`contato_uniao_item.antes/depois`) vivem no máximo 30 dias; o worker as
  apaga todo dia e a exclusão do contato as apaga na hora.
- **Filtro explícito:** a conta do banco de hoje ignora a RLS, então toda consulta, subconsulta e
  gatilho filtra `tenant_id` por conta própria. A RLS das tabelas novas é a segunda barreira.

## Texto digitado e IA (sugestão de escrita)

- **O recurso nasce bloqueado.** Ligar por empresa é decisão do dono, e só com chave de IA paga, em
  que os textos não servem para treino. A conta do Google em uso é paga (item A3, 27/12/2026).
- **O que sai:** o texto da mensagem em digitação, depois da pausa, para o provedor configurado.
  Telefone, documento, número de 5 dígitos ou mais, e-mail e link viram marcadores antes do envio.
  **Nome de pessoa, endereço por extenso e assunto da conversa não são mascarados.**
- **Outras funções de IA que mascaram:** o resumo da transcrição e o sentimento usam os mesmos
  marcadores, devolvidos ao texto depois; o texto de busca na base e o do score da resposta vão sem
  telefone, documento e e-mail.
- **O que não é mascarado, e por quê:** a resposta do robô e a extração de dados (o robô precisa
  confirmar o telefone ou o documento com o cliente, e a extração existe para lê-los) e imagem e áudio
  (o dado está dentro do arquivo). Por isso essas chamadas só usam provedor pago, sem treino.
- **Maritaca (texto padrão na dev):** dado de cliente só em modelo com sufixo `-br-sp`
  (`S5-br-sp`), com inferência e processamento no Brasil. Condições publicadas, na seção
  "Provedores de IA e dados" abaixo. A chave é global (`MARITACA_API_KEY`), cifrada, e vazia
  deixa o provedor inativo.
- **Reserva do robô:** com `LLM_RESERVA_CLASS` preenchida, a conversa vai a um segundo provedor quando o
  primeiro falha. A chave do Google é paga: o conteúdo não é usado para melhorar os produtos dele.
  O texto da sugestão de escrita nunca vai à reserva.
- **Reserva de imagem, vídeo e áudio:** `VISION_RESERVA_*` e `TRANSCRICAO_RESERVA_*` nascem no Google, com
  a mesma chave que já descreve as imagens. Com isso, um áudio que a Groq não transcrever vai ao Google, e a
  foto de uma empresa que use outro provedor de visão também, quando ele falhar. Valor vazio desliga; pôr
  OpenAI na visão leva a mídia a mais um operador.
- **O que fica no nosso lado:** nada. O texto e a sugestão não vão a log, trace, métrica, auditoria, banco nem
  Redis. O cache é memória do `runtime_api`, com 10 minutos de validade e chave em SHA-256.
- **Aviso:** no primeiro uso em cada aparelho a pessoa lê que o texto vai à IA antes do primeiro
  envio, e pode desligar ali mesmo.
- **Texto do atendente é entrada não confiável:** vai delimitado, com a instrução de só revisar, e a
  resposta passa por conferência em código.
- **Limite conhecido:** a conferência garante números, links e tamanho, não o sentido. Uma negação
  perdida passa; por isso a prévia é inteira e a troca exige clique.

## Provedores de IA e dados

Decisões de 27/12/2026 (plano `fechamento-completo-v2`, A16, A17 e A24).

- **Maritaca:** só modelos `-br-sp`. Conferido em 27/12/2026 na
  [política de privacidade](https://www.maritaca.ai/en/privacy) (versão de 08/12/2026) e no
  [DPA](https://www.maritaca.ai/en/dpa) públicos:
  - o DPA é emitido sob a LGPD (Lei 13.709/2018); o cliente é o controlador e a Maritaca, a
    operadora;
  - entrada e saída ficam guardadas por até 30 dias e não são usadas para treino nem avaliação;
    há registros de infraestrutura, sem conteúdo, guardados por até 18 meses;
  - os logs do tráfego `-br-sp` são guardados e processados só no Brasil. O DPA lista nuvem no
    Brasil, nos EUA e na União Europeia, por isso o sufixo é obrigatório.
- **Sem compra de créditos:** a conta fica na faixa inicial, com 60 requisições por minuto
  ([limites](https://docs.maritaca.ai/pt/rate-limits), conferidos em 27/12/2026). Comprar
  créditos é custo novo e exige pedido do dono.
- **Mídia (imagem, vídeo e áudio de reserva):** segue no Gemini, em plano pago. A Maritaca só faz
  OCR, não substitui a leitura de imagem e vídeo.
- **Resumo do site do cliente (C5):** não será feito. Retomar exige plano novo.

## Tetos de gasto de IA

Aprovados pelo dono em 27/12/2026 e aplicados por ele no painel de cada provedor (não há como
conferir a partir do repositório nem do servidor).

| Provedor | Teto | Observação |
|---|---|---|
| Google (Gemini) | US$ 10 | aviso em US$ 5 |
| Maritaca | R$ 50 | |
| Jev (TypeSafe) | US$ 5 | |
| OpenAI | US$ 3 | |
| Groq | US$ 3 | |

O sistema ainda não mede o gasto de todas as chamadas. O alerta em 80% de cada teto entra com o
item B20 do plano.

## Webhook Security

- `messaging_gateway` valida assinatura/origem do Evolution Go antes de processar qualquer payload.
- Payload bruto persistido antes de qualquer processamento de domínio (auditoria).
- Nunca executa regra pesada no caminho do webhook.

## Credential Handling

- Tokens, chaves de API e credenciais: **somente em variáveis de ambiente** (`.env` git-ignored).
- `.env.example` documenta variáveis necessárias sem valores reais.
- Arquivos sensíveis no `.gitignore`: `.env*`, `*.pem`, `*.key`, `credentials.json`.
- Tokens de LLM isolados no `ia_engine` via variáveis de ambiente; override por tenant via `tenant_config.api_keys` (cifradas em repouso).
- O `ia_engine` é stateless quanto a tenant e **não acessa o banco multi-tenant**. Conteúdo do cliente é input não confiável (anti prompt injection).
- **Config de tenant (incluindo chaves de LLM) trafega pelo Redis, decifrada.** O Rust resolve a cascata `TenantConfig > CoreSettings`, decifra as chaves com a `ENCRYPTION_KEY` e publica o `RuntimeConfig` em `tenant:config:<uuid>` (TTL 24h); o `ia_engine` lê de lá e mantém cópia em RAM (ver [gerenciamento_configuracoes_ia.md](file:///C:/PROJETOS/FULL-STACK/smart-core-assistant-v2/smart-agent-config/doc_dev/modelagem_dados/gerenciamento_configuracoes_ia.md), seção 4.4).
  - **Consequência aceita conscientemente**: o Redis passa a ser um armazenamento de segredos em claro, não só um cache. Antes as chaves só existiam em trânsito (payload gRPC por request).
  - **Controles que sustentam a decisão**: `REDIS_PASSWORD` obrigatório, Redis sem porta publicada no host (rede interna do compose), TTL curto e nenhum log do payload — as mensagens de erro dos dois lados citam só o tipo da exceção, nunca o conteúdo.
  - **Ao expor o Redis** (réplica gerenciada, monitoramento externo, dump de RDB para backup), tratar o dump como material de credencial: rotacionar as chaves de LLM se vazar.

## Segredos dos ambientes e governança de deploy

- **Fonte dos segredos**: secret `ENV_FILE_B64` (o `.env` inteiro, base64) do GitHub
  Environment `dev` e do `prod` — **secret de ambiente**, não de repositório: só chega ao
  job que declarou o environment e passou pelas regras dele. Cópia do `prod.env` no cofre do
  dono (sem a `ENCRYPTION_KEY` os dados cifrados se perdem).
- **Materialização** (`infra/deploy/deploy.sh`): `umask 077`, escrita atômica em
  `/opt/smartcore/<env>/env/<env>.env` (600, `gh-runner`), conteúdo decodificado nunca vai ao
  log, sem `set -x`; validação de chaves obrigatórias (`required-keys.<env>`) e proibidas
  (`COMPOSE_PROJECT_NAME`; `MINIO_*` na prod).
- **Environment `prod`**: revisor obrigatório (o dono) e implantação só a partir de tags
  `v*` e da `main`. Vale para release, rollback e infra compartilhada.
- **Rulesets**: `main` só por PR (merge commit), sem force-push/exclusão — o único bypass é a
  deploy key do runner (`/home/gh-runner/.ssh/smartcore_main_ff`), usada para o fast-forward
  pós-release; `dev` sem force-push/exclusão; tags `vX.Y.Z` só o dono cria, nenhuma tag `v*`
  é movida ou apagada.
- **Versionamento**: imagens sempre com tag exata (`X.Y.Z` / `X.Y.Z-beta.N`), nunca `latest`
  em ambiente (a CI reprova tag móvel em `docker/stack/`). O `gate-origem` do `deploy-prod`
  só aceita tag em commit com beta testada na dev ou já na `main` (hotfix).
- **Sem ambiente local**: Postgres e Redis da dev não publicam porta no host; o túnel SSH foi
  removido (uma rota de acesso direto ao banco a menos).
- **Ponto aberto**: o runner self-hosted (`gh-runner`, grupo `docker` = root efetivo) atende
  dev e prod; a contenção é o revisor do environment `prod`. Runner separado para prod é a
  decisão D3 do go-live.

> Diretrizes completas de segurança: [seguranca.md](file:///C:/PROJETOS/FULL-STACK/smart-core-assistant-v2/smart-agent-config/doc_dev/padroes_linguagens/seguranca.md).

## Risks & Open Decisions

- **RLS já coberta por testes de integração reais** (cross-tenant negado, fail-closed); manter cobertura a cada nova tabela/policy.
- **Auth**: fundação pronta (Argon2, refresh com rotação/reuse-detection + blocklist); falta o módulo `user-auth-module` (JWT no `runtime_api`) e o RBAC do Flutter.
- **Retenção de mídia**: política de expiração deve equilibrar custo × disponibilidade multi-operador/Web.
- **FFI dual-target**: somente lógica válida offline/cache entra no `local_engine` — nada multi-tenant sensível.

## Related Resources

- [Architecture](architecture.md)
- [Data Flow](data-flow.md)
