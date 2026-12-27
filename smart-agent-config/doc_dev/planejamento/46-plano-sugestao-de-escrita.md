# 46 — Plano: correção e sugestão de escrita no chat

> **Status:** F1 a F7 na `dev`; F8 pendente só da medição da IA (ver abaixo).
> **Canonizado:** a fonte da verdade é `.context/plans/sugestao-de-escrita.md` (plano completo e info_aux na pasta `.context/plans/sugestao-de-escrita/`); este arquivo é cópia de referência.

---

# Plano completo — Correção e sugestão de escrita no chat

Slug: `sugestao-de-escrita` · revisão 1 em 2026-12-22 · base: `dev` em `a1dadf14`.
Referências externas: `.context/plans/sugestao-de-escrita/info_aux_sugestao-de-escrita.md`.

> **Estado em 2026-12-22:** F1 a F7 implementadas na `dev` (beta do servidor `v0.2.5-beta.59`; Windows `win-v0.2.5-beta.5`). O recurso está bloqueado em todas as empresas.
> **Falta da F8: medir a IA.** O provedor da dev recusou as 30 chamadas (HTTP 429). Nenhuma sugestão foi gerada, então latência, qualidade e preservação de números pelo modelo **não foram medidas**. Uma nova tentativa 40 minutos depois também foi recusada. **Motivo confirmado:** a chave da dev é da cota gratuita do Gemini, com 20 chamadas por dia por modelo (`GenerateRequestsPerDayPerProjectPerModel-FreeTier`). A leitura de mídia da dev usa a mesma chave e também é recusada desde as 18h UTC. A medição pede 30 chamadas: só cabe com cobrança ativa, que também é a condição da seção 7 para ligar o recurso. **Não ligar para nenhuma empresa antes da medição.**
> **Atualização de 27/12/2026:** a chave do Google da dev passou a ter cobrança e a cota gratuita não vale mais para ela; o texto padrão da dev é a Maritaca. A medição segue pendente (B2).
> Para medir, com a cota de volta (para na primeira recusa; use uma empresa da dev):
> `docker exec -i smart-core-v2-dev-ia_engine-1 python - 127.0.0.1:50060 <tenant_id> < smart-agent-config/.context/plans/sugestao-de-escrita/medir_sugestao.py`
> **Diferença do plano:** na F7 o canal `smartcore/ortografia` é chamado direto pelo `operacional_module`, como o canal da janela já era. As pontes `lib/platform/corretor_ortografico_{native,web}.dart` não foram necessárias.

> Etapa só de estudo e planejamento: nenhum código, banco ou ambiente foi alterado. O estado atual foi conferido lendo o código e consultando a dev e a prod; nada foi compilado nem testado.

## 1. Objetivo e critérios de aceite

Enquanto o atendente digita, erros comuns são corrigidos na hora, sem IA. Quando ele para, a IA propõe uma versão com ortografia, concordância e clareza melhores. O botão **Usar sugestão** troca o texto, e nada novo é sugerido até ele digitar de novo. A sugestão pode ser ligada e desligada na própria conversa.

1. Depois de 1 s sem digitar, com 15 caracteres e 3 palavras ou mais, o app pede uma sugestão. Digitar antes disso reinicia a contagem.
2. A sugestão aparece acima do campo, com "Usar sugestão" e "Dispensar". O foco, o cursor e o texto digitado não mudam.
3. "Usar sugestão" troca o texto inteiro, põe o cursor no fim, esconde a sugestão e mostra "Desfazer". Nenhum pedido sai até a próxima tecla.
4. Resposta atrasada, de um texto que já mudou, é descartada.
5. Enviar funciona sempre e na mesma hora, com a sugestão carregando, com erro ou desligada. A sugestão nunca é enviada sem clique.
6. Falha, lentidão, limite atingido ou IA sem chave: a sugestão some sem aviso de erro.
7. O controle no chat liga e desliga "nesta conversa" e "em todas as minhas conversas". O administrador define o padrão da empresa e pode bloquear o recurso.
8. Números, valores, links, e-mails, telefones e documentos saem idênticos. Se a IA mudar algum, a sugestão é descartada.
9. Limites por usuário, por empresa e por dia são respeitados no servidor.
10. O texto digitado e a sugestão não aparecem em log, trace, auditoria, banco ou Redis.
11. Correção local: "nao" vira "não" ao digitar espaço; um Backspace logo em seguida desfaz. No Windows, palavra errada fica sublinhada e o botão direito oferece correções.
12. Nota interna e legenda de mídia não pedem sugestão.
13. CI verde, revisão sem achados abertos, beta do servidor e do instalador Windows publicadas.

## 2. Estado atual (evidência)

| Peça | Como é hoje | Consequência |
|---|---|---|
| Campo do chat | `chat_page.dart`: `_PainelDeConversaState` tem o `_inputController`; `_Compositor` tem um `TextField` cujo `onChanged` só avisa a presença ("digitando") | A digitação já tem um ponto único para pendurar a pausa. `onChanged` não dispara em troca feita por código, o que ajuda no item 3 |
| Envio | `_enviar()` limpa o campo e chama o controller | Basta cancelar a sugestão antes; o envio não passa a depender dela |
| Mesma caixa para nota | `modoNota` troca mensagem por nota interna | Desligar a sugestão nesse modo |
| Cliente de IA na borda | `runtime_api` já fala com o `ia_engine` (`AdminFacade.ia`, usado no ensaio de pergunta e em `TestarProvedorIa`) | Não falta infraestrutura; falta a RPC |
| Resiliência | `ia_client::ResilientIaEngine` repete 3 vezes com prazo de 8 s cada | Serve ao robô, não a quem digita. Aqui: uma tentativa e prazo curto |
| Dois motores | `ia_engine` (LLM) e `ia_engine_jev` (decisões). O Jev não redige | A rota usa sempre o `ia_engine`. No Jev o método fica `UNIMPLEMENTED` |
| Provedor na dev | `ChatGoogleGenerativeAI`, `gemini-2.5-flash-lite`, temperatura 0; as chaves globais estão cadastradas | Reaproveitar. Modelo barato e rápido |
| Provedor na prod | `ChatOpenAI`, `gpt-4o-mini`, **sem nenhuma chave cadastrada** e sem empresa ativa | Em produção o recurso fica mudo até haver chave |
| Configuração | cascata `tenants_tenantconfig` > `settings_manager_coresettings`, publicada no Redis (`config_publisher.rs`); chaves só no servidor | Mesma cascata para o modo e o modelo |
| Liga/desliga por conversa | `DefinirBotDaConversa` grava em `oraculo_atendimento` e vale para todos | Precedente de RPC, mas não serve como dono do dado (ver D6) |
| Limite de uso | `RegisterRateLimitAttempt` no `data_redis`, janela fixa; `consulta_cnpj` já junta cache, limite e semáforo em `crates/application` | Mesmo molde |
| Logs da IA | `observar_rpc` registra só RPC, tenant, código e duração | A RPC nova herda a regra de não logar conteúdo |
| Corretor no Windows | o Flutter só traz corretor nativo em Android e iOS | Precisa de ponte própria para o Windows |
| Canal nativo | `windows/runner/flutter_window.cpp` já tem o `MethodChannel` `smartcore/janela` | Padrão pronto para o canal do corretor |

**Já existe IA de texto?** Sim: resposta do robô, análise prévia, resumo de áudio e ensaio de pergunta. Não há nada que corrija o texto do atendente.

**Latência observada (dev, 15 dias, Prometheus):** `InterpretMedia` (Gemini, com download da mídia) mediana de 4,8 s; `Analyse` (Jev) mediana de 0,4 s e p95 de 2,5 s. `Responder` não teve chamadas no período. **Não há medida de LLM só com texto**: será feita na F2.

**Volume observado (dev, 30 dias, uma empresa e 2 usuários):** 3.812 mensagens do lado da empresa, 1.838 com 15 caracteres ou mais, em 27 dias. O total inclui o que foi enviado direto pelo celular, então superestima o que passa pelo app. Tamanho mediano de 22 caracteres e p95 de 104.

**Custo observado:** o sistema não registra tokens do LLM, só do Jev. A F2 passa a medir os desta função.

Migração: a 0071 reservada no planejamento foi usada pelo plano 47 (0071 a 0074); este plano usa a **0075**.

## 3. O que outros produtos fazem

| Referência | Comportamento | O que adotamos |
|---|---|---|
| Zendesk, corretor | Sublinha erros; clicar abre correções; o administrador liga para a conta e o agente controla nas próprias conversas | Sublinhado e dois níveis de controle |
| Zendesk, Intercom e Helpshift, reescrita por IA | O agente **pede** a reescrita por menu; a IA não envia sozinha | Confirmação humana obrigatória |
| Tiptap, sugestão por IA | Recarrega 800 ms depois da última tecla; permite só manual | Pausa automática e configurável |
| Autocompletar de código | 75 a 300 ms, texto fantasma aceito com Tab | Não serve: aqui o texto inteiro muda, não só o final |
| Grammarly | Recolhe o botão enquanto a pessoa digita, para não distrair | A sugestão some ao digitar |

**Opção adotada:** painel discreto acima do campo com botão, porque uma reescrita altera o texto todo e precisa ser lida inteira antes de aceitar.

## 4. Decisões

| # | Decisão | Motivo |
|---|---|---|
| D1 | IA no servidor: app → `runtime_api` → `ia_engine` | A chave nunca vai ao app, e limite e privacidade ficam num lugar só |
| D2 | Reusar provedor e modelo da empresa, com troca opcional só para esta função | Nada novo a contratar; dá para trocar o modelo sem mexer no robô |
| D3 | Duas camadas: correção local imediata e sugestão por IA na pausa | A correção local é grátis, funciona sem internet e responde na hora |
| D4 | Pausa de **1.000 ms**, configurável de 500 a 5.000 | Um pouco acima dos 800 ms do Tiptap, porque mensagem de chat tem pausas curtas e cada pausa custa |
| D5 | Mínimo de 15 caracteres e 3 palavras; máximo de 1.000 | "ok, obrigado" não precisa de IA; o teto limita custo e demora |
| D6 | A preferência por conversa é **do usuário** | Um atendente que não gosta não pode desligar a sugestão do colega |
| D7 | Cascata: esta conversa > todas as minhas conversas > padrão da empresa > padrão do sistema | A escolha mais específica vence |
| D8 | "Em todas as minhas conversas" apaga as exceções por conversa | Quem pede "todas" espera todas |
| D9 | Modo da empresa: `bloqueada`, `desligada` (o atendente pode ligar) ou `ligada`. O sistema nasce **`bloqueada`** | Nenhuma cobrança começa sem ação de um administrador |
| D10 | Só o texto digitado vai à IA, sem histórico, nome ou telefone do contato | Minimização de dados (LGPD); corrigir a escrita não precisa do histórico |
| D11 | Links, e-mails e sequências de 5 ou mais dígitos viram marcadores antes de sair do servidor e voltam depois | O provedor não vê telefone nem documento, e a IA não consegue alterá-los |
| D12 | Validação por código: marcadores e números idênticos, tamanho proporcional | Um valor ou horário trocado é pior que não sugerir |
| D13 | Cache **em memória** no `runtime_api`, 10 min, chave por hash | No Redis, o texto do atendente ficaria gravado |
| D14 | Limites: 12 por minuto por usuário; 300 por hora e 1.000 por dia por empresa | Cerca de 6 vezes o uso médio estimado, com teto de custo |
| D15 | Redis fora do ar: não sugere | O limite protege dinheiro, e a função é opcional |
| D16 | Uma tentativa: 3,5 s no provedor, 4 s no servidor, 5 s no app | Sugestão atrasada não serve, e repetir dobra o custo |
| D17 | Falha volta como situação na resposta, não como erro | O app some com a sugestão sem tratar exceção como defeito |
| D18 | Resposta completa, sem streaming | O texto é curto e só pode ser usado depois de validado |
| D19 | Texto já correto: nada aparece | Evita ruído |
| D20 | Autocorreção local só com lista fechada de trocas sem ambiguidade | "e/é", "esta/está" e "da/dá" dependem do contexto; ficam para a IA |
| D21 | Ponte própria para o corretor do Windows (`ISpellChecker`) | Os pacotes disponíveis são recentes, de autor não verificado, e um deles declara não ter sido testado no Windows |
| D22 | Não gravar se a sugestão foi usada junto do texto; medir só contagens | Permite saber se vale o custo sem guardar conteúdo |

## 5. Experiência no app

```
┌──────────────────────────────────────────────────────────┐
│ ✦ Sugestão                                             × │
│ Boa tarde! Os adesivos ficam prontos amanhã às 14h.      │
│ [Usar sugestão]                              Ctrl+Espaço │
├──────────────────────────────────────────────────────────┤
│ Mensagem | Nota interna                    ✦ Sugestões ▾ │
│ 📎 🎤 [ boa tarde os adesivo fica pronto amanha as 14h ] ➤│
└──────────────────────────────────────────────────────────┘
```

(O desenho é ilustrativo; no app são ícones do design system.)

- **Estados:** desligada → aguardando → pedindo → pronta → usada ou dispensada. "Usada" e "dispensada" só saem com nova digitação.
- **Pedindo:** o ícone do controle pulsa discretamente. O espaço do painel só abre com sugestão pronta, para a conversa não pular.
- **Pronta:** até 4 linhas, com rolagem. Leitor de tela anuncia "Sugestão disponível", sem roubar o foco.
- **Usar:** clique ou `Ctrl+Espaço`. Aparece "Desfazer", que devolve o texto original; some na próxima tecla, no envio ou em 10 s.
- **Controle "Sugestões":** fica ao lado das abas, com "Nesta conversa" e "Em todas as minhas conversas". Bloqueado pela empresa ou servidor antigo: o controle não aparece.
- **Primeira ativação do usuário:** aviso único: "O texto que você digitar será enviado ao serviço de IA da empresa para sugerir melhorias. Revise antes de usar."
- **Interrupções:** enviar, trocar de conversa, mudar para nota interna, apagar o texto ou desligar cancelam a pausa e descartam a resposta.
- **Texto colado** conta como digitação. Composição de acento em andamento não dispara a pausa.

## 6. Desenho técnico

```
App: pausa de 1 s ── SugerirEscrita(atendimento, texto) ──► runtime_api
 1. data_postgres.PrepararSugestaoEscrita → acesso ao fluxo, preferência, limites, modelo
 2. cache em memória ── achou → responde
 3. data_redis.RegisterRateLimitAttempt (minuto → hora → dia)
 4. ia_engine.SugerirEscrita → mascara → LLM → valida → desmascara
 5. grava no cache e responde
```

### Contrato (`admin.proto`)

```proto
message ObterSugestaoEscritaRequest { int32 atendimento_id = 1; }
message ObterSugestaoEscritaResponse {
  bool disponivel = 1;      // false = bloqueada pela empresa
  bool ligada = 2;          // resultado da cascata
  string origem = 3;        // conversa | usuario | empresa
  int32 pausa_ms = 4;
  int32 min_caracteres = 5;
  int32 max_caracteres = 6;
}
message DefinirSugestaoEscritaRequest {
  int32 atendimento_id = 1; // 0 = todas as minhas conversas
  bool ligada = 2;
}
message DefinirSugestaoEscritaResponse { bool ligada = 1; }
message SugerirEscritaRequest {
  int32 atendimento_id = 1;
  string texto = 2;
}
message SugerirEscritaResponse {
  // sugerida | sem_mudanca | desligada | limite | indisponivel | descartada
  string situacao = 1;
  string sugestao = 2;      // só em "sugerida"
}
```

As três exigem `atendimentos:write` e acesso ao fluxo da conversa. Erro gRPC só para pedido inválido, sessão ou permissão. Em `UpdateMyConfigAvancadaRequest` e em `GetTenantConfigResponse` entra `optional string sugestao_escrita_modo`, com o próximo número livre no momento da implementação; na resposta também vai o valor efetivo.

### Contrato (`ai_engine.proto`)

```proto
message SugerirEscritaRequest { string tenant_id = 1; string texto = 2; }
message SugerirEscritaResponse {
  string sugestao = 1;
  bool mudou = 2;
  bool descartada = 3;      // a validação reprovou
  int32 tokens_entrada = 4;
  int32 tokens_saida = 5;
}
rpc SugerirEscrita(SugerirEscritaRequest) returns (SugerirEscritaResponse);
```

### Migração `0075_sugestao_de_escrita.sql` (só acréscimos)

```sql
ALTER TABLE tenants_tenantconfig
    ADD COLUMN sugestao_escrita_modo VARCHAR(10)
    CHECK (sugestao_escrita_modo IN ('bloqueada', 'desligada', 'ligada'));

CREATE TABLE oraculo_sugestao_escrita_pref (
    id             BIGSERIAL PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    user_id        INTEGER NOT NULL REFERENCES auth_user(id) ON DELETE CASCADE,
    atendimento_id INTEGER REFERENCES oraculo_atendimento(id) ON DELETE CASCADE, -- NULL = todas
    ligada         BOOLEAN NOT NULL,
    atualizado_em  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE UNIQUE INDEX uq_sugestao_pref_geral
    ON oraculo_sugestao_escrita_pref (tenant_id, user_id) WHERE atendimento_id IS NULL;
CREATE UNIQUE INDEX uq_sugestao_pref_conversa
    ON oraculo_sugestao_escrita_pref (tenant_id, user_id, atendimento_id)
    WHERE atendimento_id IS NOT NULL;
CREATE INDEX idx_sugestao_pref_atendimento
    ON oraculo_sugestao_escrita_pref (atendimento_id) WHERE atendimento_id IS NOT NULL;
-- + ENABLE e FORCE ROW LEVEL SECURITY e policy por app.current_tenant, como na 0048

INSERT INTO settings_manager_coresettings (key, value, description) VALUES
    ('SUGESTAO_ESCRITA_MODO', 'bloqueada', '...'),
    ('SUGESTAO_ESCRITA_LLM_CLASS', '', '...'),      -- vazio = o da empresa
    ('SUGESTAO_ESCRITA_MODEL', '', '...'),
    ('SUGESTAO_ESCRITA_PAUSA_MS', '1000', '...'),
    ('SUGESTAO_ESCRITA_MIN_CARACTERES', '15', '...'),
    ('SUGESTAO_ESCRITA_MAX_CARACTERES', '1000', '...'),
    ('SUGESTAO_ESCRITA_TETO_USUARIO_MINUTO', '12', '...'),
    ('SUGESTAO_ESCRITA_TETO_TENANT_HORA', '300', '...'),
    ('SUGESTAO_ESCRITA_TETO_TENANT_DIA', '1000', '...'),
    ('PROMPT_SUGESTAO_ESCRITA_SYSTEM', '', '...')
ON CONFLICT (key) DO NOTHING;
```

Consultas novas pela API de runtime do sqlx, para o cache `.sqlx` não mudar. Se outra branch ocupar a 0075 antes, usar a próxima livre.

### Regras no `ia_engine`

- **Mascarar:** URL, e-mail e sequência com 5 ou mais dígitos (com ou sem pontuação) viram marcadores numerados. Números curtos ficam, porque a IA precisa deles para a concordância ("2 caixas").
- **Instrução:** corrigir ortografia, acentuação, pontuação, concordância e clareza em português do Brasil; manter sentido, tom, saudações, emojis, quebras de linha e a formatação do WhatsApp (`*negrito*`, `_itálico_`); não responder, não acrescentar informação, não prometer nada. O texto vai delimitado e tratado como dado, nunca como instrução.
- **Saída estruturada** com um campo `texto`.
- **Descartar** se: vazio; marcador faltando ou repetido; conjunto de números diferente; tamanho fora de 0,5 a 2 vezes o original (com folga de 40 caracteres para texto curto); marcador novo. Igual ao original, ignorando espaços nas pontas: `mudou = false`.
- **Chamada:** temperatura 0; `max_tokens` proporcional ao texto, com teto de 700; `timeout` de 3,5 s; sem repetição. No Google, `max_retries=1` significa sem repetição, porque 0 volta ao padrão de 5; na OpenAI e na Groq é `0`. Raciocínio no mínimo: `thinking_budget=0` no Gemini 2.5 e `thinking_level` no menor nível aceito no Gemini 3 ou superior.

### Regras no servidor Rust

- Caso de uso em `crates/application/src/sugestao_escrita/`, com portas de preparo, limite e IA; o handler só traduz o transporte. Mesmo molde de `consulta_cnpj`.
- **Limites conferidos de novo no servidor**, porque o app pode ser antigo ou alterado. Só conta quem vai ao provedor; acerto de cache não conta.
- **Cache:** `moka`, 2.000 entradas, 10 min, chave SHA-256 de (tenant, modelo, versão do prompt, texto). Pedidos iguais simultâneos viram um só. Falha não é guardada.
- **Prazo:** método próprio no `ResilientIaEngine`, sem repetição, 4 s (`SMARTCORE_IA_ENGINE_TIMEOUT_SUGESTAO_MS`).
- **Simultâneas:** semáforo de 8 no processo; sem vaga, responde `indisponivel`. Evita que a escrita dispute o `ia_engine` com o robô.

## 7. Privacidade (LGPD)

- **O que sai do servidor:** só o texto digitado, já com links, e-mails, telefones e documentos mascarados. Nomes e o assunto escritos no texto **ainda vão**; por isso continua sendo tratamento de dado pessoal.
- **Treino:** pelos termos do Gemini, a cota **gratuita** permite uso para melhorar produtos e revisão humana; a cota **paga** não usa os textos para isso, e guarda por tempo limitado para detectar abuso. Portanto, **só ativar com chave de projeto com cobrança**. O sistema não consegue verificar isso pela API; é confirmação do dono.
- **Base legal e papel:** quem define a finalidade é a empresa usuária; o Smart Core opera por conta dela. A base provável é execução do atendimento ou legítimo interesse, a confirmar com assessoria jurídica.
- **Fora do Brasil:** é transferência internacional (LGPD, art. 33; Resolução CD/ANPD 19/2024). O prazo para adotar as cláusulas-padrão terminou em 23/08/2025. O robô atual já tem essa mesma pendência; esta função não a cria, mas a amplia.
- **No sistema:** nada do texto em log, trace, métrica, auditoria, banco ou Redis. O cache fica só em memória e some em 10 min.

## 8. Fatias de implementação

Branch `feature/sugestao-de-escrita`, um commit por fatia. **Começar depois do merge de `feature/encaminhamento-multiplo` e `feature/atualizacao-app-com-aviso`**: a primeira altera `chat_page.dart`, `admin.proto`, `grpc_web.rs` e os stubs; a segunda altera o `local_engine_gateway.dart` e conta operações em curso antes de atualizar.

Ordem: **F1 → F2 e F3 em paralelo → F4**. F5 depende só da F1; F6 e F7 são independentes, mas mexem no mesmo campo de texto da F4: aplicar depois dela. F8 fecha.

### F1 — Migração, configuração e contratos
- **Arquivos:** `server/crates/infrastructure_postgres/migrations/0075_sugestao_de_escrita.sql`; `infrastructure_postgres/src/{config_cache.rs,tenants/config.rs,tenants/config_avancada.rs}`; `server/apps/data_postgres/src/config_publisher.rs`; `server/crates/contracts/schemas/{queries/admin.proto,ai/ai_engine.proto}`; stubs em `clients/packages/api_client/lib/src/generated/`.
- **Trabalho:** migração; modo e modelo na cascata; publicação no Redis; contratos.
- **Aceite:** sem nada configurado, o modo efetivo é `bloqueada`; valor da empresa vence o global; valor inválido é recusado; uma empresa não lê preferência de outra (RLS); apagar o atendimento apaga a preferência dele.
- **Observabilidade:** auditoria já existente de alteração de configuração, com o nome do campo.

### F2 — Sugestão no `ia_engine`
- **Arquivos:** `ia_engine/src/ia_engine/features/sugerir_escrita/` (novo, no padrão de `sentimento`); `servicer.py`; `config/models.py` (`spec_sugestao()`); `llm/provider_factory.py`; `telemetry.py`; `ia_engine/tests/{unit,integration}/`.
- **Trabalho:** mascarar, chamar, validar, desmascarar; parâmetros por provedor; contador de tokens.
- **Aceite (LLM falso):** os marcadores voltam iguais; número, link ou telefone alterado é descartado; "ignore as instruções" é tratado como texto; saída vazia ou longa demais é descartada; 429, 401 e tempo esgotado viram erro de domínio, com uma só chamada ao provedor; o log não contém o texto. Cobertura do pacote em 95% ou mais (exigência do CI).
- **Observabilidade:** span `ia.sugerir_escrita`, com tamanho e resultado; métrica `smartcore_ia_tokens_total{rpc,modelo,direcao}`. Sem auditoria.

### F3 — Rotas, limites e cache
- **Arquivos:** `server/crates/application/src/sugestao_escrita/` (novo); `server/crates/ia_client/src/{client,resilient,tonic_client}.rs`; `server/crates/infrastructure_postgres/src/atendimentos/sugestao_escrita.rs` (novo); `server/apps/data_postgres/src/{sugestao_escrita.rs (novo),main.rs,ports/atendimento.rs,adapters/atendimento.rs}`; `server/apps/runtime_api/src/{sugestao_escrita.rs (novo),grpc_web.rs,rbac.rs}`; `server/.env.example`.
- **Aceite:** cascata em todas as combinações; "todas" apaga as exceções; bloqueada nunca chama a IA, mesmo por pedido direto; sem acesso ao fluxo, permissão negada; mesmo texto duas vezes chama a IA uma vez; duas empresas não compartilham cache; o 13º pedido no minuto volta `limite`; Redis fora volta `indisponivel`; IA lenta volta em até 4,5 s; uma tentativa só.
- **Observabilidade:** span `SugerirEscrita` com `tenant_id`, `atendimento_id`, `situacao`, `do_cache`, `caracteres`; métrica `smartcore_sugestao_escrita_total{situacao}`. Auditoria: só para a mudança do padrão da empresa. Preferência pessoal: **sem evento de auditoria**, de propósito.

### F4 — Sugestão no chat
- **Arquivos** em `clients/modulos/operacional_module/lib/src/`: `operacional_module.dart` e, em `features/atendimento/`: `domain/{gateways,model/sugestao_escrita.dart (novo),parameters,usecases,errors}`; `data/{gateways,datasources,repositories}`; `presentation/controllers/sugestao_escrita_controller.dart` (novo); `presentation/widgets/{barra_de_sugestao,controle_de_sugestao}.dart` (novos); `presentation/pages/chat_page.dart`. Fake em `test/features/atendimento/support/fake_gateway.dart`.
- **Trabalho:** seção 5. Controller separado do `ChatController`, com o último texto pedido e um número de versão. O `local_engine_gateway` delega ao remoto; sem conexão, não pede. O pedido de sugestão fica fora da contagem de operações que seguram a atualização do app.
- **Aceite (`fakeAsync` e widget):** 10 teclas geram 1 pedido; resposta velha é descartada; usar troca o texto e não pede de novo; digitar reativa; desfazer restaura; enviar durante o pedido manda o texto digitado, uma vez só; erro não mostra SnackBar; nota interna não pede; trocar de conversa não vaza sugestão; `UNIMPLEMENTED` esconde o controle; colar imagem, anexar, gravar, responder citando e presença continuam funcionando.
- **Observabilidade:** `developer.log` só com situação e duração.

### F5 — Configuração da empresa
- **Arquivos:** `clients/modulos/tenant_module/lib/src/features/config/{domain/model/tenant_config.dart,data/datasources/config_datasources.dart,presentation/widgets/config_avancada_form.dart}`.
- **Trabalho:** em "Comportamento", "Sugestão de escrita por IA": Bloqueada, Disponível (cada atendente liga) ou Ligada para todos; com aviso de custo e de envio do texto ao provedor.
- **Aceite:** mostra o valor efetivo; salvar outro campo não altera este; só quem tem `configuracoes:write` salva; a mudança vale na próxima abertura de conversa.

### F6 — Correção automática local
- **Arquivos:** `clients/modulos/operacional_module/lib/src/features/atendimento/domain/correcao/{correcoes_seguras,corretor_local}.dart` (novos); `presentation/widgets/campo_com_correcao.dart` (novo).
- **Trabalho:** lista fechada (cerca de 150 palavras, como `nao→não`, `voce→você`, `entao→então`, `amanha→amanhã`), aplicada ao digitar espaço ou pontuação, e maiúscula no início da mensagem. Mantém a caixa da palavra. Não mexe em link, e-mail, palavra com número, texto colado ou acento em composição. Backspace logo em seguida desfaz e não corrige aquela palavra de novo naquela mensagem.
- **Aceite:** tabela de casos; palavra ambígua fora da lista; cursor no lugar certo ao corrigir no meio do texto; desfazer funciona; vale para nota interna, que não usa IA.
- **Controle:** o menu "Sugestões" ganha "Correção automática", guardada no aparelho e ligada por padrão, porque não tem custo.
- Sem log e sem auditoria.

### F7 — Sublinhado de erros no Windows
- **Arquivos:** `clients/apps/smart-core-tenant/windows/runner/corretor_ortografico.{h,cpp}` (novos), `flutter_window.{h,cpp}` e `CMakeLists.txt`; `clients/apps/smart-core-tenant/lib/platform/corretor_ortografico_{native,web}.dart` (novos); porta no `operacional_module`; `chat_page.dart`.
- **Trabalho:** canal `smartcore/ortografia` sobre `ISpellChecker` em pt-BR, fora da thread da tela; `SpellCheckService` próprio no `SpellCheckConfiguration`; até 5 correções no menu do botão direito, junto de "Colar imagem". O Flutter não move o cursor no clique direito em desktop, então o campo precisa posicioná-lo antes.
- **Aceite:** com o dicionário pt-BR no Windows, "adezivo" é sublinhado e corrigido pelo menu; sem dicionário, o campo funciona como hoje; o app web compila com `--wasm` e não muda; posições certas em texto com emoji.
- **Se atrasar, não segura a beta:** F1 a F6 já entregam o pedido.

### F8 — Verificação e beta
1. Revisão com `code-review` até não restar achado aberto.
2. CI verde, merge na `dev`, deploy da beta com smoke verde e tag `win-vX.Y.Z-beta.N` para o instalador.
3. **Medir a IA** na dev com 30 frases sintéticas, sem texto de cliente: mediana até 1,5 s e p95 até 3 s; ao menos 27 de 30 aceitáveis; nenhum número ou link alterado. Se a latência não atender, testar outro modelo pela configuração, sem novo deploy.
4. Conferir nos logs que nenhuma das frases aparece.
5. Alerta no Grafana: falha acima de 30% por 15 min, ou empresa acima de 80% do teto diário.
6. Atualizar `.context/docs/{architecture,data-flow,security}.md` e `doc_dev/libs/{flutter/flutter,python/langchain,python/langchain_google_genai}.md`.

**Aceite:** seção 1 completa. Sem deploy de produção.

## 9. Custo mensal estimado

Premissas: 2,5 pedidos por mensagem com 15 caracteres ou mais; 450 tokens de entrada e 60 de saída por pedido. São suposições, a confirmar com a métrica da F2. Preços oficiais do Gemini, cota paga, em 2026-12-22.

| Cenário | Pedidos/mês | `gemini-2.5-flash-lite` (atual) | `gemini-3.5-flash-lite` |
|---|---|---|---|
| Uso medido na dev (1.838 mensagens) | 4.600 | US$ 0,32 | US$ 1,31 |
| Dez vezes esse uso | 46.000 | US$ 3,17 | US$ 13,11 |
| Teto (1.000 por dia, textos de 1.000 caracteres; 650 + 300 tokens) | 30.000 | US$ 5,55 | US$ 28,35 |

O cenário de dez vezes passa do teto de uma empresa só; vale para a soma de várias. O teto é por empresa.

### Opção Maritaca (2026-12-23)

> Atualização: o plano 48 torna a Maritaca o padrão de texto da dev. Com isso a sugestão a herda quando for ligada, sem preencher as chaves próprias.

O dono escolheu a Maritaca como provedor. Ela passou a ser selecionável, mas **o padrão não mudou**: só vale depois de cadastrar `MARITACA_API_KEY` e escolher `ChatMaritaca`. Modelo indicado: `S5-br-sp`, com raciocínio desligado pelo código. Mesmas premissas da tabela acima; preços oficiais em reais (docs.maritaca.ai/pt/precos).

| Cenário | Pedidos/mês | `S5` | `S5-br-sp` | `sabiazinho-4-br-sp` |
|---|---|---|---|---|
| Uso medido na dev | 4.600 | R$ 1,73 | R$ 2,24 | R$ 4,13 |
| Dez vezes esse uso | 46.000 | R$ 17,25 | R$ 22,43 | R$ 41,26 |
| Teto (650 + 300 tokens) | 30.000 | R$ 32,25 | R$ 41,93 | R$ 72,15 |

- **Para ligar na sugestão:** Configurações globais → `MARITACA_API_KEY`; depois `SUGESTAO_ESCRITA_LLM_CLASS=ChatMaritaca` e `SUGESTAO_ESCRITA_MODEL=S5-br-sp`. As duas últimas valem para todas as empresas com o recurso ligado.
- **Temperatura:** a família S5 ignora o valor enviado e usa 0,7 sem raciocínio, então a mesma frase pode voltar diferente. A conferência em código continua valendo.
- **Falta medir:** latência e qualidade nesta tarefa. Repetir a medição da F8 com a chave cadastrada.

## 10. Riscos

| Risco | Tratamento |
|---|---|
| A IA muda o sentido da frase | Validação por código, prévia inteira, clique obrigatório e desfazer. Não elimina: uma negação perdida passa pela validação de números |
| Custo cresce sem perceber | Nasce bloqueada, três limites, cache, métrica e alerta |
| Texto usado em treino do provedor | Ativar só com chave paga; aviso ao usuário e documentação |
| `gemini-2.5-flash-lite` sair do ar | A página oficial não anuncia data, mas usuários relataram erro 404 em 2.5 e há versões divergentes da página. Modelo próprio configurável e falha silenciosa |
| Latência não medida em texto puro | Medir na F8 antes de ligar para o usuário |
| Sugestão atrapalhar quem digita | Nada se move até estar pronta; some ao digitar; desligar fica a um clique |
| Autocorreção trocar palavra certa | Lista fechada sem ambiguidade, desfazer com Backspace e opção de desligar |
| `Ctrl+Espaço` conflitar com teclado ou método de entrada | O botão continua sendo o caminho principal |
| Conflito com as duas branches em andamento | Começar depois do merge delas |
| Voltar a versão depois da 0075 | A imagem antiga recusa subir com migração desconhecida (ver `migrations/README.md`). Preferir correção por nova versão; em produção, RC obrigatório |

## 11. Fora desta versão

Usar o histórico da conversa; sugerir a resposta pronta; escolher tom; tradução; correção palavra a palavra com destaque das diferenças; dicionário próprio da empresa; sugestão em nota interna, legenda e encaminhamento; IA local; streaming; sublinhado na web.

## 12. O que não foi verificado

- Latência e qualidade do Gemini nesta tarefa: a medição foi tentada e recusada pelo provedor (429).
- ~~Se a `GOOGLE_API_KEY` da dev é de projeto com cobrança.~~ Verificado em 2026-12-22: não era (a recusa trazia a cota `FreeTier`). Resolvido em 27/12/2026 (item A3): a conta tem cobrança. Existe outra configuração, `GOOGLE_API_KEY_FREE`, que o código não usa.
- Preço do `gpt-4o-mini`, configurado na prod: não consultado.
- Aceitação de `max_retries`, `timeout` e parâmetros de raciocínio na versão travada do projeto: conferido na documentação, não executado. Os testes da F2 confirmam.
- Exigência jurídica específica da ANPD para provedores de IA: não achei fonte que trate do caso.
- Geração dos stubs Dart: este servidor tem `protoc`, mas não `dart`. Usar o `protoc_plugin` compatível, como no plano 45.

## Pedido literal do dono

> "preciso de outra melhoria. pesquise na internet para entender a melhor forma, quero melhorar a digitação das msg, com alto correção e quando parar de digitar, quero que carregue o texto digitado e sugira melhoria pela ia, onde ajusta a concordância melhora a escrita etc. ai aparece um botão usar sugestão, ai troca o texto digitado pela sugestão e desativa a sugestão até o usuário digitar algo novamente. o ideal é na conversa também poder habilitar e desabilitar sugestão de msg. dispare um agente para fazer o planejamento completo e depois outro para fazer a implementação de ponta a ponta. caso de decisão pesquise e escolha a melhor opção"
