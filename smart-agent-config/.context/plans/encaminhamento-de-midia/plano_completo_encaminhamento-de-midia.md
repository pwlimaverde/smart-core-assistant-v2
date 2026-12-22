# Plano completo — Encaminhamento de mídia para atendimentos em aberto

Slug: `encaminhamento-de-midia` · revisão 1 em 2026-12-22 · base: `dev` em `cbc540ec` (v0.2.5-beta.43).
Referências externas: `.context/plans/encaminhamento-de-midia/info_aux_encaminhamento-de-midia.md`.

> Etapa só de estudo e planejamento: nenhum código, banco ou ambiente foi alterado. O estado atual foi conferido lendo o código; nada foi compilado nem testado.

## 1. Objetivo e critérios de aceite

Na conversa, o atendente clica em **Encaminhar** numa mídia (imagem, áudio, vídeo ou documento), procura pelo nome ou número do contato, marca até 5 atendimentos em aberto e envia. O arquivo já guardado é reaproveitado: ninguém baixa nem sobe de novo.

1. Mídia recebida ou enviada, ainda disponível, mostra "Encaminhar". Texto, figurinha, mídia expirada e mensagem ainda não gravada no servidor não mostram.
2. A busca acha por nome, nome de perfil ou número, com ou sem acento e com ou sem máscara (`(11) 9…`, `+55…`). Só aparecem atendimentos `fila`, `em_atendimento` e `pendencia` dos fluxos que o usuário enxerga.
3. Dá para marcar de 1 a 5. A confirmação mostra a prévia do arquivo e quem vai receber.
4. Cada destino recebe a mídia no WhatsApp e ela aparece na conversa dele com o selo "Encaminhada" e os ticks de entrega. A conversa de origem não muda.
5. Destino que não pode receber é recusado com motivo e não impede os demais.
6. Repetir o mesmo pedido (clique duplo, queda de rede) não envia duas vezes.
7. Os envios saem com 3 a 7 segundos entre eles, sem atrasar mensagens de outras conversas ou de outros tenants.
8. Apagar por retenção a mídia de origem não quebra a mídia encaminhada.
9. A auditoria registra quem encaminhou, de onde e para quais atendimentos, sem telefone, nome, nome do arquivo ou legenda.
10. CI verde, revisão sem achados abertos e beta publicada: servidor na dev e instalador Windows no canal beta.

## 2. Estado atual (evidência no código)

| Peça | Como é hoje | Consequência |
|---|---|---|
| Envio de mídia | `runtime_api/src/grpc_web.rs`: `solicitar_upload_midia` → PUT direto no R2 → `enviar_midia_atendimento`, que confere o arquivo no `data_storage` (`InspecionarMidia`, correção da beta.41) e só então chama o `data_postgres` | O encaminhamento reusa a conferência e pula o upload |
| Trava da chave | `chave_de_upload_do_atendimento` só aceita `outbound/{atendimento}/{uuid}` | Mandar a chave de outra conversa pela rota atual é recusado, e deve continuar assim. É preciso uma rota própria |
| Gravação | `data_postgres/src/adapters/atendimento.rs::enviar_midia`: mensagem, uso de armazenamento, `outbox` e idempotência na mesma transação | Extrair a parte interna para uso comum |
| Permissão na gravação | `enviar_midia` **não** chama `exigir_fluxo`; só `autorizar_upload_midia` (passo 1) chama. Quem perdeu o fluxo entre os passos ainda envia | Corrigir na F3, porque a função será compartilhada |
| Envio ao WhatsApp | `worker::processar_mensagem_persistida` → `enviar_midia_outbound` (URL assinada de 15 min) → `SendWhatsappMedia` → Evolution | Reaproveitado |
| Consumo de eventos | `transport::bus::Consumer::run` trata **um evento por vez**, para todos os tenants | Esperar dentro do worker pararia o atendimento inteiro. O intervalo tem de ficar antes do barramento |
| Outbox | `outbox_relay.rs` só acorda por `NOTIFY` e publica tudo que está pendente; não há agendamento | Exige coluna nova e um despertador |
| Retenção | `scheduler::processar_midia_expirada` apaga **o objeto** da mensagem vencida, sem ver se outra mensagem usa a mesma chave; o bucket tem ainda expiração de 90 dias pela data do objeto | Encaminhar por referência quebraria a cópia do destino |
| Mídia recebida | chave `media/{tenant}/{instancia}/{tipo}/{hash}`; a miniatura só é assinada se a chave começa com `media/` | A cópia nasce sem miniatura, como todo envio atual |
| Busca | `listar_ativos_do_tenant` já busca nome, perfil, telefone e assunto, mas inclui `resolvido`/`cancelado`, não trata máscara nem acento e aplica o filtro de fluxo **depois** do `LIMIT` | Consulta própria |
| Atendimento ativo | um por contato (`buscar_ativo_por_contato`) | "Selecionar atendimentos" equivale a selecionar contatos, sem duplicar |
| App | `chat_message_bubble.dart`: toque longo e botão direito já respondem citando; não há menu | Virar menu quando houver mídia encaminhável |
| Provedor | Evolution 0.7.3 aceita `forwardingScore` em `/send/media` e exibe "Encaminhada"; aceita só jpeg/png/webp e mp4 | Recusar GIF, WebM e 3GP antes, com motivo claro |
| Dead-letter | `reprocessar_dead_letter` recria o evento **sem** o bloco `midia`: o anexo sai como texto com o nome do arquivo | Corrigir na F4 |

Última migração: `0068_valida_telefone_canonico.sql`. Este plano usa a **0069**.

## 3. O que outras plataformas fazem

| Plataforma | Comportamento | O que adotamos |
|---|---|---|
| WhatsApp | Até 5 conversas por vez; conteúdo já encaminhado só vai a mais um grupo por vez; selo "Encaminhada" e "Encaminhada muitas vezes" | Limite de 5 e selo |
| Telegram | Para bots: cerca de 1 mensagem/s por conversa e 30/s no total; acima disso, erro 429 | Espaçar os envios |
| Chatwoot | Não tem; o pedido #11487 está aberto, com seta ao lado da mensagem e seleção múltipla. Um fork reenvia a mídia pelo fluxo normal e abandonou a referência à mensagem original, que não resolvia na outra conversa | Botão na mensagem, envio pelo fluxo normal, conversa existente |
| Intercom | Não tem; pedido aberto da comunidade para reusar anexo sem baixar e subir | Confirma a necessidade |
| Zendesk | Conversas paralelas levam anexos, mas a comunidade relata dificuldade em mover arquivos entre elas e o ticket | Nada a copiar |
| whatsmeow (base da Evolution) | Sem limite oficial. A comunidade sugere 1 a 3 s entre envios de texto e avisa que mídia tem limite mais baixo | Intervalo maior: 3 a 7 s |

## 4. Decisões

| # | Decisão | Motivo |
|---|---|---|
| D1 | **Cópia no servidor (S3 `CopyObject`)**, um objeto por destino, sem download nem novo upload | A referência quebraria com a retenção; a cópia mantém cota, retenção e permissão corretas por conversa |
| D2 | Até **5 destinos** por envio, validados no app e no servidor | É o limite que o usuário já conhece do WhatsApp |
| D3 | Intervalo aleatório de **3 a 7 s** por tenant, gravado em `outbox.disponivel_em` | Reduz o padrão de disparo em massa, sobrevive a reinício e não ocupa o worker |
| D4 | Teto de **60 envios encaminhados por hora** por tenant, configurável por ambiente | Impede que lotes de 5 virem disparo em massa |
| D5 | **Resultado por destino**: recusados voltam com motivo; os aceitos entram numa única transação | Falha parcial fica visível e nunca há destino gravado pela metade |
| D6 | **Idempotência** por `action_id` do lote, com chave de cópia derivada de (`action_id`, atendimento) | Repetir devolve o mesmo resultado e não cria objeto extra |
| D7 | Destino precisa estar **em aberto, no fluxo do usuário, com telefone e conexão** | Cumpre o pedido e evita mensagem que nunca sai |
| D8 | Destino encerrado **não é reaberto** | Reabrir mexe na fila sem o atendente perceber |
| D9 | **Não depende** da IA do contato nem da lista branca | São regras do robô; encaminhar é ação humana, como anexar |
| D10 | **Não assume** a conversa, não muda status, não conta como primeira resposta e não encerra revisão da IA | Encaminhar a vários não é atender; evita distorcer indicadores |
| D11 | Aparece como **mensagem na conversa do destino**, não como evento da linha do tempo | A mensagem já guarda autor, hora e entrega; repetir seria ruído |
| D12 | Selo no WhatsApp do cliente só se a mídia veio de um contato ou já era encaminhada; material próprio sai sem selo. Internamente o selo aparece sempre | É honesto sobre conteúdo de terceiros sem marcar catálogo próprio |
| D13 | Legenda opcional; vem preenchida só se a origem foi escrita por atendente | Evita levar texto de um cliente a outro sem querer |
| D14 | Aviso na confirmação quando o arquivo foi enviado por um cliente | Reduz vazamento acidental entre clientes |
| D15 | Uma mídia por vez; sem fila offline | Mantém o risco baixo; no modo offline a lista de abertos estaria velha |
| D16 | Duas RPCs novas, sem alterar as atuais | App antigo segue funcionando e a trava da chave não é afrouxada |

## 5. Experiência no app

1. **Entrada.** Ícone de seta ao lado da bolha com mídia, com texto "Encaminhar" para leitor de tela. Toque longo ou botão direito abre "Responder" e "Encaminhar"; em mensagem sem mídia, o gesto continua respondendo direto. Usuário só de leitura não vê a ação.
2. **Seleção.** Diálogo "Encaminhar mídia" com:
   - prévia do arquivo: imagem reduzida, ou ícone com nome e tamanho;
   - campo "Buscar por nome ou número", com espera de 350 ms;
   - lista com foto, nome, telefone, situação e responsável. Sem busca, os 20 abertos mais recentes;
   - marcados em etiquetas removíveis no topo, mantidos ao mudar a busca, com contador "2 de 5". No quinto, os demais ficam desabilitados;
   - legenda opcional (até 1.024 caracteres; oculta em áudio).
3. **Confirmação no mesmo diálogo.** Botão "Encaminhar para 3 atendimentos" e, quando couber, o aviso "Este arquivo foi enviado por um cliente. Confirme se pode ser compartilhado."
4. **Resultado.** Tudo aceito: fecha e avisa "Encaminhando para 3 atendimentos". Parcial: o diálogo fica aberto só com os recusados e o motivo de cada um. Falha geral: mantém a seleção e "Tentar de novo" usa o mesmo `action_id`. Reenviar só os recusados é um pedido novo, com outro `action_id`.
5. **Falha posterior.** Por 3 minutos o app observa os eventos de status do lote; se um virar `failed`, avisa "Não foi possível entregar a mídia a um atendimento", com atalho para a conversa.
6. Vazio: "Nenhum atendimento em aberto encontrado." A conversa de origem não aparece na lista.

## 6. Desenho técnico

```
App ── EncaminharMidia(origem, destinos, legenda, action_id)
runtime_api
 1. data_postgres.PrepararEncaminhamento → origem, chaves de cópia, recusados
 2. data_storage.InspecionarMidia(origem)      (uma vez)
 3. data_storage.CopiarObjeto(origem → chave)  (por destino, em paralelo)
 4. data_postgres.EncaminharMidia              (uma transação)
outbox (disponivel_em) → relay na hora certa → worker → data_whatsapp → Evolution
```

O webhook não participa. A borda só orquestra; as regras ficam no `data_postgres`, dono do banco, e o S3 no `data_storage`. O app nunca envia nem recebe a chave do objeto: informa a mensagem de origem.

### Contrato (`admin.proto`)

```proto
message ListarDestinosEncaminhamentoRequest {
  int32 mensagem_id = 1;  // origem; a conversa dela sai da lista
  string busca = 2;       // vazio = mais recentes
  int32 limit = 3;        // padrão 20, teto 50
}
message DestinoDeEncaminhamento {
  int32 atendimento_id = 1;
  string contato_nome = 2;
  string contato_telefone = 3;
  string contato_foto_url = 4;
  string status = 5;
  string atendente_nome = 6;
  int64 data_ultima_mensagem = 7;
}
message ListarDestinosEncaminhamentoResponse {
  repeated DestinoDeEncaminhamento destinos = 1;
}
message EncaminharMidiaRequest {
  int32 mensagem_id = 1;
  repeated int32 atendimento_ids = 2;  // 1 a 5, sem repetição
  string legenda = 3;
  string action_id = 4;                // obrigatório (uuid v7)
}
message ResultadoDoEncaminhamento {
  int32 atendimento_id = 1;
  bool aceito = 2;
  int32 message_id = 3;                // 0 quando recusado
  string motivo = 4;                   // texto pronto para a tela
}
message EncaminharMidiaResponse {
  repeated ResultadoDoEncaminhamento resultados = 1;
}
// MensagemThread
bool encaminhada = 19;
```

As duas rotas exigem `atendimentos:write`.

### Migração `0069_encaminhamento_de_midia.sql` (só acréscimos)

```sql
ALTER TABLE outbox ADD COLUMN disponivel_em TIMESTAMPTZ;  -- NULL = publicar já
CREATE INDEX idx_outbox_agendados
    ON outbox (disponivel_em) WHERE published_at IS NULL AND disponivel_em IS NOT NULL;
CREATE INDEX idx_outbox_ultimo_agendado
    ON outbox (tenant_id, disponivel_em DESC) WHERE disponivel_em IS NOT NULL;

ALTER TABLE oraculo_mensagem
    ADD COLUMN encaminhamento_id UUID,
    ADD COLUMN encaminhada_de_id INTEGER REFERENCES oraculo_mensagem(id) ON DELETE SET NULL;
CREATE INDEX idx_mensagem_encaminhamento
    ON oraculo_mensagem (tenant_id, timestamp) WHERE encaminhamento_id IS NOT NULL;
CREATE INDEX idx_mensagem_encaminhada_de
    ON oraculo_mensagem (encaminhada_de_id) WHERE encaminhada_de_id IS NOT NULL;
```

As tabelas já têm RLS. As consultas novas usam a API de runtime do sqlx, então o cache `.sqlx` não muda.

### Regras de gravação

- **Preparar:** se o `action_id` já foi aplicado, devolve o resultado guardado. Valida a origem (existe, tem mídia viva, tipo encaminhável, fluxo permitido) e cada destino; confere a cota para a soma das cópias e o teto por hora.
- **Gravar:** trava consultiva por tenant, nova checagem de idempotência, destinos, cota e teto, porque algo pode ter mudado durante a cópia. Todos os aceitos entram juntos.
- **Repetição:** o resultado do lote é guardado só quando houve ao menos um aceito. A chave de cópia é um UUID montado com os 16 primeiros bytes do SHA-256 de (`action_id`, atendimento), usando o `sha2` que já está no workspace.
- **Horário:** o primeiro sai em `max(agora, último agendado do tenant + intervalo)`; os seguintes somam 3 a 7 s, na ordem da seleção.
- **Motivos ao usuário:** "O atendimento já foi encerrado", "Você não tem acesso a este atendimento" (também para id inexistente), "O contato não tem conexão de WhatsApp ativa", "Não foi possível copiar o arquivo".
- **Erros do pedido inteiro:** arquivo expirado, tipo não aceito pelo WhatsApp, limite de armazenamento, limite por hora, 0 ou mais de 5 destinos.
- **Cópia sem gravação** (queda entre os passos 3 e 4): a repetição usa a mesma chave. Se ninguém repetir, o objeto sai pela expiração do bucket. Não apagamos na hora, porque um tempo esgotado pode esconder uma gravação que deu certo.
- **Relay:** publica só `disponivel_em IS NULL OR disponivel_em <= NOW()`. Uma tarefa separada drena a cada 1 s, com trava compartilhada com a drenagem por `NOTIFY`. Isso também recupera notificações perdidas.

## 7. Fatias de implementação

Branch única `feature/encaminhar-midia`, um commit por fatia, um merge na `dev`. Ordem: **F1 e F2 em paralelo → F3 → F4 → F5 → F6**. F5 pode começar quando o contrato da F3 estiver fechado.

### F1 — Migração e envio agendado
- **Arquivos:** `server/crates/infrastructure_postgres/migrations/0069_encaminhamento_de_midia.sql`; `migrations/README.md`; `server/apps/data_postgres/src/{outbox_relay,lag_filas}.rs`.
- **Trabalho:** migração; filtro por `disponivel_em`; despertador de 1 s; o medidor de atraso ignora o que ainda está no horário futuro.
- **Aceite:** evento futuro não é publicado antes da hora e sai até 2 s depois dela; evento sem agendamento mantém o comportamento; duas drenagens simultâneas não publicam em dobro.
- **Observabilidade:** `debug` com quantidade publicada. Sem evento de auditoria.

### F2 — Cópia no armazenamento
- **Arquivos:** `server/crates/infrastructure_storage/src/lib.rs` (`copiar`) e `tests/objetos/`; `server/apps/data_storage/src/main.rs` (`CopiarObjeto`).
- **Trabalho:** cópia dentro do prefixo do mesmo tenant; destino restrito a `outbound/`; origem restrita a `media/` ou `outbound/`; nomes validados por `file_name_valido`; origem ausente vira erro próprio.
- **Aceite:** a cópia tem os mesmos bytes e `Content-Type`; apagar a origem não afeta a cópia; repetir é seguro; `..` e prefixo indevido são recusados.
- **Observabilidade:** span com `tenant_id` e bytes. Sem auditoria aqui (fica na F3). O uso é contabilizado só na gravação da mensagem, para não contar em dobro.

### F3 — Contrato, regras e rotas
- **Arquivos:** `server/crates/contracts/schemas/queries/admin.proto` (e `generated/fbs`); `server/crates/infrastructure_postgres/src/atendimentos/{mensagens,atendimentos}.rs`; `server/apps/data_postgres/src/{main.rs,ports/atendimento.rs,adapters/atendimento.rs}`; `server/apps/runtime_api/src/{grpc_web.rs,rbac.rs}`; stubs em `clients/packages/api_client/lib/src/generated/`.
- **Trabalho:** as duas RPCs; `ListarDestinosEncaminhamento` filtra situação e fluxo **no SQL, antes do limite**, com busca por dígitos e sem acento (`translate`, pois `unaccent` não está instalado); parte interna de `enviar_midia` compartilhada, agora com `exigir_fluxo`; variáveis `SMARTCORE_ENCAMINHAMENTO_TETO_HORA` (60), `..._INTERVALO_MIN_MS` (3000) e `..._INTERVALO_MAX_MS` (7000), com padrão no código; `MensagemThread.encaminhada`.
- **Aceite (testes):** 5 aceitos geram 5 mensagens e 5 eventos com horários crescentes; 6 destinos, zero ou repetidos são recusados; mesmo `action_id` em paralelo cria um só lote; encerrado, sem fluxo e de outro tenant voltam recusados e os demais seguem; origem sem fluxo é negada; cota e teto estourados não copiam nada; a falha de uma cópia não derruba as outras; origem expirada devolve mensagem clara; upload comum continua recusando chave alheia.
- **Observabilidade:** span `EncaminharMidia` com `tenant_id`, `mensagem_id`, `categoria`, `destinos`, `aceitos`, `error_code`. Auditoria `mensagem.midia_encaminhada`, uma por lote: usuário, `encaminhamento_id`, ids de origem e destino, categoria, bytes. Nunca telefone, nome, arquivo, legenda, chave ou texto da busca.

### F4 — Worker e provedor
- **Arquivos:** `server/apps/worker/src/main.rs` (`corpo_envio_midia`); `server/apps/data_whatsapp/src/main.rs`; `server/crates/infrastructure_messaging/src/{lib,canal}.rs`; `server/crates/infrastructure_{evolution/src/provider,meta_cloud/src/lib}.rs`; `mensagens.rs::reprocessar_dead_letter`.
- **Trabalho:** levar `encaminhada` do evento ao provedor; Evolution manda `forwardingScore: 1`; Meta ignora o campo; o reprocessamento do dead-letter passa a reconstruir o bloco `midia`.
- **Aceite:** o corpo tem `forwardingScore` só quando marcado; envio comum fica idêntico ao atual; mídia reprocessada sai como mídia.
- **Observabilidade:** `encaminhada` no span `outbound.midia`; falha segue auditada por `mensagem.envio_falhou`.

### F5 — App
- **Arquivos** em `clients/modulos/operacional_module/lib/src/`: `operacional_module.dart` e, em `features/atendimento/`: `domain/{gateways,model,parameters,usecases,errors}`; `data/{gateways,datasources,repositories}`; `presentation/controllers/encaminhamento_controller.dart` (novo); `presentation/widgets/dialogo_encaminhar_midia.dart` (novo); `presentation/widgets/chat_message_bubble.dart`; `presentation/pages/chat_page.dart`. Fake em `test/features/atendimento/support/fake_gateway.dart`.
- **Trabalho:** fluxo da seção 5; no desktop, `local_engine_gateway` delega direto ao remoto; resposta de busca atrasada é descartada.
- **Aceite (testes de widget e controller):** a ação aparece só na mídia elegível; busca com espera; seleção preservada entre buscas; trava em 5; parcial mostra só os recusados; nova tentativa reusa o `action_id`; clique duplo gera um pedido; aviso de arquivo de cliente; selo "Encaminhada"; sem permissão de escrita, sem ação; o gesto de responder continua.
- **Observabilidade:** `developer.log` só com contagem e código de erro. Sem auditoria no app.

### F6 — Verificação e beta
1. Revisão com a skill `code-review`, corrigindo os achados confirmados, até não restar nenhum aberto.
2. CI verde na branch; merge na `dev`; deploy automático da beta do servidor com smoke verde. O deploy não publica o instalador: criar a tag seguinte `win-vX.Y.Z-beta.N` (canal beta, build de dev), que aciona `release-windows.yml`, e conferir a versão no feed. É ela que leva a função ao app instalado.
3. Na dev, com tenant e contatos de teste: imagem, PDF, áudio e mp4 para 1 e para 3 destinos; um destino encerrado com o diálogo aberto; intervalo entre envios nos horários gravados; ausência de telefone, nome de arquivo e URL nos logs dos serviços do Smart Core.
4. Atualizar `.context/docs/{architecture,data-flow}.md` e `doc_dev/libs/rust/aws_sdk_s3.md` (`CopyObject`).

**Aceite:** seção 1 completa. Sem deploy de produção.

## 8. Riscos

| Risco | Tratamento |
|---|---|
| Bloqueio do número por aparência de spam | Só atendimentos abertos, até 5 por vez, intervalo de 3 a 7 s, 60 por hora. Reduz o risco, não elimina: o WhatsApp não publica limites |
| Arquivo de um cliente enviado a outro (LGPD) | Aviso, prévia, nomes na confirmação, permissão nos dois lados e auditoria |
| Dado pessoal em log | Só ids e contagens; o texto da busca também não vai para log |
| URL assinada no log da Evolution | A Evolution 0.7.3 já registra a URL de toda mídia enviada. O problema é anterior; a URL vence em 15 min. Fica registrado para tratar à parte |
| Armazenamento | Pior caso de 500 MB por lote (5 documentos de 100 MB); conta na cota e sai pela retenção. Sem recurso pago novo |
| Arquivo grande segura o worker, que é sequencial | Já acontece no envio comum; o intervalo reduz a concentração. Paralelizar o worker fica fora |
| Atendimento encerra entre o aceite e o envio | A mensagem já aceita segue, como no envio comum; a janela é de segundos |
| Voltar a versão depois da 0069 | A versão antiga pode recusar subir com migração desconhecida (caso descrito em `migrations/README.md`). Preferir correção por nova versão; em produção, RC obrigatório |
| Reentrega depois de envio aceito | O evento só é ignorado depois de marcado `sent`; queda entre o envio e a marcação pode duplicar. Limitação atual do sistema, não ampliada |

## 9. Fora desta versão

Figurinha, contato ou localização; destinos sem atendimento aberto, grupos ou listas de transmissão; encaminhar pela galeria; conversão de GIF, WebM e 3GP; cancelar um lote em andamento; fila offline; selo de encaminhada nas mensagens **recebidas**; deduplicação de objetos no bucket; encaminhamento pela IA ou pelo MCP.

## 10. O que não foi verificado

- ~~`CopyObject` com a credencial real do bucket~~: verificado em 2026-12-22 com objeto temporário no R2 (mesmos bytes e `Content-Type`, sobrevive à origem, `NoSuchKey` sem origem).
- Como o WhatsApp rotula mídia própria encaminhada: não achei fonte oficial. A D12 é escolha de produto, não cópia comprovada.
- Limites reais de envio do WhatsApp: não são públicos; 3 a 7 s e 60 por hora são valores conservadores nossos, ajustáveis.
- Geração dos stubs Dart: este servidor tem `protoc`, mas não `dart`; a F3 precisa do `protoc_plugin` compatível com os stubs atuais (referência: commit `4fb297aa`), por container ou outra máquina.

## 11. Complemento: várias mensagens (2026-12-22)

Selecionar texto, imagem, áudio, vídeo e documento na conversa e encaminhar tudo de uma vez.

| # | Decisão | Motivo |
|---|---|---|
| C1 | 1 a 30 mensagens da mesma conversa, até 5 destinos | Metade do teto de 60 envios por hora: uma seleção cheia ainda cabe em dois atendimentos |
| C2 | Saem na ordem da conversa, um destino por vez | É como o WhatsApp entrega; a ordem da marcação não importa |
| C3 | O destino recebe a seleção inteira ou nada | Conversa pela metade perde o sentido sem ninguém perceber |
| C4 | Texto vai como texto; mídia leva a legenda que já tem | Igual ao WhatsApp. Trocar a legenda continua possível com uma mídia só |
| C5 | Cada mensagem conta uma vez por destino no teto por hora e respeita o intervalo de 3 a 7 s | O risco de bloqueio do número vem do volume, não do número de cliques |
| C6 | Rota nova `EncaminharMensagens`; `EncaminharMidia` continua | App antigo segue funcionando; as duas usam o mesmo caminho no servidor |

- **App:** botão direito (ou toque longo) numa mensagem abre Responder, Encaminhar e Selecionar. Na seleção, clicar na linha marca; a barra no lugar do compositor mostra a contagem. `Esc`, o X ou voltar cancelam. O que não pode ser encaminhado aparece apagado.
- **Idempotência:** a chave da cópia deriva de (`action_id`, mensagem, atendimento).
- **Acompanhamento da entrega:** 3 minutos mais 10 s por mensagem adicional; um aviso por conversa, mesmo com várias falhas.

## Pedido literal do dono

> "Em relacao a anexar imagem. Tem uma funcionalidade que seria interessante ter. O encaminhamento de mídia. Estilo o WhatsApp, porem direcionando para os atendimentos em aberto, no caso digita o nome do contato, ou numero e seleciona os atendimentos que quer encaminhar a mídia. Faca um estudo completo, pesquise referências na web e elabore o planejamento. Após o planejamento dispare uma agente para implementar e fazer o revew ate esta tudo ok. So conclua após a publicação do beta. Se precisar de decisão, avalie a melhor e mais robusta e ja aprove"
