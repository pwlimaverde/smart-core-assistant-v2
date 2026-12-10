# Plano completo — Fotos de perfil dos contatos e beta do app Windows

Slug: `avatares-contatos-e-beta-windows` · criado em 2026-12-10 · origem: conversa
(diagnóstico do agente de investigação, confirmado no código).
Docs externas: `info_aux_avatares-contatos-e-beta-windows.md` (mesma pasta).

## Objetivo

O app (Windows incluso) mostra as iniciais de todos os contatos porque nenhum
tem foto guardada (dev: 209 contatos ativos, 0 com `foto_perfil`). Religar a
sincronização da foto de perfil — Evolution `/user/avatar` → CDN do WhatsApp →
R2 → `foto_perfil` — com proteção contra o provedor travado, e fazer o app
Windows mostrar o avatar também na lista de contatos, publicando a beta
`win-v0.2.4-beta.5`.

## Causa raiz (confirmada)

1. **A sincronização está desligada de propósito** desde 09/10 (commits
   `16c51978` no `runtime_api` e `2a083e7d` no worker): a Evolution 0.7.2 não
   respondia ao avatar (issue upstream #176) e cada pedido segurava o
   consumidor do worker, que é **sequencial** (`Consumer::run` processa um
   evento por vez), por até 15 s. Ninguém publica mais `contato.foto.sincronizar`.
2. **Erro transitório vira "sem foto"**: `get_profile_picture` devolve
   `Ok(None)` para erro de rede/timeout e para qualquer não-2xx; o worker
   registra `sem_foto` e carimba `foto_verificada_em` (7 dias sem tentar).
3. **Eventos `Picture`, `Contact` e `PushName` são descartados** no
   `webhook_ingress` (`canonical_event` só conhece `CONTACTS`) e nem são
   assinados (`EVENTOS_DO_WEBHOOK` não tem `PICTURE`).
4. **Hipótese da URL em maiúscula: refutada para a build em uso.** O binário
   da imagem `0.7.3-wa2` serializa `types.ProfilePictureInfo` com tag
   `json:"url"`; o parser atual lê `url`. Aceitar `URL` fica como defesa (a
   documentação pública mostra `URL`).

## Fases PREVC

| Fase | Conteúdo | Critério de aceite |
|---|---|---|
| P | Diagnóstico confirmado, este plano e o `info_aux` | Plano canônico + artefatos em `.context/plans/` |
| R | Revisão das decisões abaixo contra o código e a fonte da evolution-go 0.7.3 | Decisões registradas com motivo |
| E | Três entregas (E1, E2, E3), uma branch cada, pelo pipeline `entrega-continua` | CI verde na branch e na `dev`, deploy da dev verde, review sem achados abertos |
| V | Verificação ponta a ponta na dev (avatar de contato de teste) e beta Windows verde | `foto_perfil` preenchido e objeto no R2; tag `win-v0.2.4-beta.5` publicada |
| C | Relatório ao dono e arquivamento do plano | Relatório entregue; plano em `archive/` |

---

## E1 — Parser e cliente do `/user/avatar` (`fix/avatar-parser-evolution`)

**Arquivos**
- `server/crates/infrastructure_evolution/src/client.rs` — `AvatarResp`.
- `server/crates/infrastructure_evolution/src/provider.rs` — `get_profile_picture`.
- `server/crates/infrastructure_evolution/tests/client_tests.rs` — testes.

**Passos**
1. `AvatarResp`: `url` com `#[serde(alias = "URL")]`; `profilePictureUrl`
   mantido (legado Evolution v2). Campos extras (`id`, `type`,
   `direct_path`, `hash`) ignorados.
2. Prazo próprio do avatar: `RequestBuilder::timeout(25 s)` (o cliente geral
   tem 60 s; a evolution-go espera o IQ até 80 s). Configurável por
   `SMARTCORE_EVOLUTION_AVATAR_TIMEOUT_SECS`.
3. Separar "sem foto" de "falha transitória":
   - 2xx com URL → `Ok(Some(url))`; 2xx sem URL ou `data: null` → `Ok(None)`;
   - 4xx → `Ok(None)` (número inválido etc.);
   - 5xx cujo `error` indica foto inexistente/oculta → `Ok(None)`;
   - 5xx de instância desconectada, IQ estourado ou outro → `Err(ProviderApi)`;
   - erro de transporte (timeout, conexão) → `Err(Network)`.
   Assim o worker não carimba `foto_verificada_em` numa falha passageira.
4. Testes com o JSON real (`{"message":"success","data":{"url":…,"id":…,"type":"image","direct_path":…,"hash":null}}`),
   com `URL` maiúscula, `data: null`, 500 "does not have a profile picture",
   500 "hidden", 500 "not connected" (erro), 500 "info query timed out" (erro)
   e atraso maior que o prazo (erro de rede).

**Observabilidade & Auditoria**
- a) Span existente `get_profile_picture` (`skip_all`, `provider`,
  `instance_name`; `err` registra só a falha transitória, que agora é erro de
  verdade). Sem novo campo.
- b) Sem evento de auditoria (foto de perfil não é estado crítico do 08 §4.2).
- c) O corpo de erro do provedor é reduzido a uma classe (`sem_foto` /
  transitório) — o `body` do `ProviderApi` leva só a mensagem curta do
  provedor, nunca o número; a URL do CDN não é logada.

**Aceite**: testes novos e antigos verdes no CI (`cargo test -p infrastructure_evolution`).

---

## E2 — Sincronização religada (`feature/avatar-sincronizacao-religada`)

**Arquivos**
- `server/apps/runtime_api/src/grpc_web.rs` — reverte `16c51978` (agendamento
  pelo quadro e pela abertura do contato).
- `server/apps/worker/src/main.rs` — fila própria da foto, pausa, prazo, Picture, Contact/PushName.
- `server/apps/webhook_ingress/src/main.rs` — `Picture`, `Contact`, `PushName`.
- `server/crates/infrastructure_evolution/src/provider.rs` — assina `PICTURE`.

**Passos**
1. **Gatilho "primeiro contato sem foto"** (reverte `16c51978`): o
   `runtime_api` volta a publicar `contato.foto.sincronizar` quando o contato
   nunca foi verificado ou a verificação tem mais de 7 dias — ao listar o
   quadro (teto de 20 por listagem) e ao abrir o contato (`forcar` com piso de
   10 min). O provedor continua fora do caminho da requisição.
2. **Fora do laço do consumidor**: `despachar_evento` não espera mais a foto.
   `agendar_foto_do_contato` pega uma vaga de admissão (`try_acquire`, teto
   32); sem vaga, descarta com `debug` e métrica `fila_cheia` (o próximo
   gatilho pede de novo, porque a trava só é gravada quando o trabalho começa).
   A tarefa espera a vaga de execução (2 simultâneas) e roda
   `processar_foto_do_contato`, instrumentada com o span herdado.
3. **Pausa por tenant**: falha de download (`download_falhou`) grava
   `tenant:{id}:foto:pausa` por 5 min; enquanto existir, a sincronização é
   descartada (`resultado=pausada`). Um provedor travado custa no máximo 2
   pedidos a cada 5 min por tenant.
4. **Prazo** `PRAZO_BAIXAR_FOTO` 15 s → 40 s (25 s do avatar + 8 s do CDN +
   folga). Seguro porque a foto não ocupa mais o consumidor.
5. **Evento `Picture`**: `webhook_ingress` normaliza `Picture`/`PICTURE` para
   o tópico `whatsapp.contact.picture`; o worker extrai o telefone do `JID`
   (`@s.whatsapp.net`; LID e grupo são ignorados), obtém o `contato_id` com
   `AtualizarPerfilDoContato` (nome vazio não altera nada e só existe contato
   que já fala com o tenant) e publica `contato.foto.sincronizar` com
   `forcar: true` (ignora a trava de 10 min: a foto mudou de fato).
   `EVENTOS_DO_WEBHOOK` ganha `PICTURE`; instâncias existentes passam a
   recebê-lo na próxima reconexão/reconciliação.
6. **`Contact` e `PushName` no singular**: normalizados para `CONTACTS`. O
   worker lê `JID`/`JIDAlt` e `NewPushName`; itens `FromFullSync` são
   ignorados; o `fullName` da agenda do aparelho **não** vira nome de perfil.
   `CONTACT` não é assinado (ver decisões).
7. Testes: unitários do mapeamento (`canonical_event`), da extração de
   telefone/nome dos novos formatos, do `Picture` → evento de sincronização,
   da pausa e da admissão; os testes de sincronização existentes continuam.

**Observabilidade & Auditoria**
- a) Span `contato.foto.sincronizar` com novos valores de `resultado`
  (`pausada`, `fila_cheia`); `warn` com `error_code` na falha; span
  `contato.foto.alterada` (`tenant_id`, `service=worker`) para o `Picture`;
  span `runtime.fotos_do_quadro` volta a ter `agendadas`.
- b) Sem evento de auditoria (estado não crítico).
- c) Nem telefone, nem JID, nem URL em log/span: só ids.

**Aceite**: CI verde; deploy da dev verde; no log do worker da dev,
`foto do contato sincronizada` com `resultado=ok` para um contato de teste.

---

## E3 — App Windows: avatar no lugar das iniciais (`feature/avatar-windows-contatos`)

Pontos do Flutter que mostram iniciais: o quadro, o chat, a mini barra e a
ficha já usam `AvatarDoContato` com `fotoUrl` (mostram a foto assim que ela
existir no servidor — E2 resolve). Ficaram só com iniciais: a **lista de
contatos** (`tenant_module/.../contatos_page.dart`, `CircleAvatar` com a
primeira letra) — sem foto no contrato.

**Arquivos**
- `server/crates/contracts/schemas/queries/admin.proto` — `MyContato.foto_url = 12`.
- `server/apps/runtime_api/src/grpc_web.rs` — `list_my_contatos` assina em lote
  as chaves `foto_perfil` (`presign_em_lote`, TTL 3600 s).
- `clients/packages/api_client/lib/src/generated/queries/admin.pb{,json}.dart` — campo 12.
- `clients/modulos/operacional_module/lib/operacional_module.dart` — exporta `AvatarDoContato`.
- `clients/modulos/tenant_module/lib/src/features/contatos/...` — `Contato.fotoUrl`,
  datasource e `contatos_page.dart` com `AvatarDoContato`.
- Testes Dart do mapeamento e do widget.

**Observabilidade & Auditoria**
- a) `warn` "falha ao assinar as fotos dos contatos" quando o storage falha; a
  lista sai sem foto, nunca com erro.
- b) Sem evento de auditoria.
- c) A URL assinada não é logada no app (`AvatarDoContato` já segue a regra).

**Release**: após o merge na `dev` e o deploy da dev, tag `win-v0.2.4-beta.5`
no merge → `release-windows.yml` (build DEV, canal beta). **Aceite**: run verde
e GitHub Release da tag.

---

## Validação (sem compilar no servidor)

- Rust e Flutter: só pelo CI (`ci.yml` na branch e na `dev`), `deploy-dev.yml`
  e `release-windows.yml`.
- Ponta a ponta na dev: chamada controlada a `/user/avatar` pela instância da
  dev para um contato de teste (sem expor número), conferência de
  `foto_perfil` no banco da dev e do objeto no R2. Sem dados de produção.

## Riscos

| Risco | Mitigação |
|---|---|
| Evolution volta a travar no avatar | Prazo de 25 s, 2 em execução, pausa de 5 min por tenant; o consumidor nunca espera |
| Rajada do quadro (20 por listagem) | Trava de 10 min por contato + admissão de 32 |
| Erro transitório carimbar "sem foto" | E1 separa erro de ausência |
| Prod e dev compartilham a Evolution | A prod só recebe o código numa release aprovada pelo dono; a dev usa só a instância dela |
| Campo proto editado à mão no Dart | Mesmo padrão dos campos vizinhos; CI do Flutter (`analyze` + testes) |

## Reversão

- Código: `git revert -m 1 <merge>` de cada entrega na `dev` (deploy automático).
- Rápida, sem deploy de código: nada a desligar por variável — o gatilho
  depende do barramento; em emergência, reverter E2 restaura o estado atual
  (iniciais).
- Windows: o canal beta recebe a próxima beta; a stable não é tocada.

## Decisões (motivo em uma linha)

1. Não religar com o código antigo puro: o consumidor é sequencial, e a foto lenta parava as mensagens.
2. Fila própria com 2 em execução e 32 de admissão: limita memória e chamadas sem nova infraestrutura.
3. Prazo de 25 s no avatar: o IQ normal leva poucos segundos; esperar os 80 s da evolution-go só prende recurso.
4. Pausa por tenant de 5 min após falha: protege a instância compartilhada sem desligar a função.
5. Não assinar `CONTACT`: a sincronia completa da agenda manda um POST por contato no pareamento; o nome de perfil já vem nas mensagens.
6. `fullName` da agenda não vira nome de perfil: é o rótulo do dono do aparelho, não o nome que a pessoa usa.
7. Gatilho do "primeiro contato sem foto" pelo quadro e pela abertura do contato (P6 original): cobre todo contato novo, que aparece no quadro, sem tocar o caminho da mensagem.
8. Miniatura de imagem (`JPEGThumbnail`) fica para a segunda fase: é outro fluxo (mídia), fora do escopo das fotos de perfil.
9. Docs externas lidas da fonte (evolution-go 0.7.3 e whatsmeow fixado), não de documentação pública: a pública diverge (`URL` vs `url`).

## Segunda fase (fora deste plano)

- Miniatura de imagem (`JPEGThumbnail`) nas mensagens de mídia.
- Foto na lista de clientes (`clientes_page.dart`) e no `usuarios_page` do admin (usuário não tem foto de WhatsApp).

## Correções aplicadas (frente ao diagnóstico base)

- A hipótese "URL em maiúscula" não se confirma no binário em uso; mantida só como defesa.
- Faltava no diagnóstico: o erro transitório virar "sem foto" (E1) e o consumidor sequencial (E2).
- O app Windows já mostra a foto no quadro/chat/ficha; o ponto sem foto era a lista de contatos.
