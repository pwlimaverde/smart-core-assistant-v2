# 47 — Plano: reformulação dos contatos

> **Status:** F0 a F6 implementadas em 2026-12-22 (migrações 0071 a 0074), com revisão e auditoria de segurança da F3 e da F5. Falta o teste com um aparelho real e dois números, que depende do dono.
> **Canonizado:** a fonte da verdade é `.context/plans/contatos-reformulacao.md` (plano completo, info_aux e pesquisa na pasta `.context/plans/contatos-reformulacao/`); este arquivo é cópia de referência.

---

# Plano completo — Reformulação dos contatos

Slug: `contatos-reformulacao` · revisão 1 em 2026-12-22 · base: `dev` em `fb1ca04f`.
Pesquisa: `.context/plans/contatos-reformulacao/pesquisa.md`. Referências: `info_aux_contatos-reformulacao.md`, na mesma pasta.

> Etapa só de planejamento. Nenhum código ou ambiente foi alterado, nenhum banco foi consultado, nada foi compilado nem testado. O estado atual foi conferido lendo o código. As contagens de contatos vêm da pesquisa.

## 1. Objetivo e critérios de aceite

O contato passa a ser uma pessoa com cadastro completo, vários números e vínculo visível com a empresa. Dois cadastros da mesma pessoa podem ser juntados, e a junção pode ser desfeita.

1. Editar um contato em qualquer tela, ou por agente do MCP, nunca apaga um campo que aquela tela não mostra.
2. A lista e a edição mostram cargo, setor, segmento, observações, e-mails, números e empresas.
3. A lista carrega todos os contatos, por páginas. A busca acha por nome, empresa, e-mail e qualquer número, com ou sem máscara, acento e nono dígito.
4. Dá para vincular, criar e desvincular cliente no atendimento, na lista e na edição.
5. O quadro, o modo atendimento e o destino do encaminhamento mostram nome do contato e nome da empresa.
6. Um contato pode ter vários números, e cada conversa responde sempre pelo número em que acontece.
7. Um cartão do celular com vários números vira um contato só.
8. Dá para juntar dois contatos com prévia e confirmação. Nenhuma mensagem, conversa, e-mail ou observação se perde.
9. A junção pode ser desfeita por 30 dias.
10. O sistema sugere duplicados com o motivo, nunca junta sozinho e não repete a sugestão recusada.
11. As migrações rodam a partir da 0054, onde a produção está, e a partir da última da dev.
12. CI verde, revisão sem achado aberto e beta publicada (servidor e instalador Windows). Sem deploy de produção.

## 2. O que foi conferido no código

### 2.1 Afirmações da pesquisa que se confirmam

| Afirmação | Evidência |
|---|---|
| A edição pela lista apaga cargo, segmento e observações | `runtime_api/src/grpc_web.rs` (`update_my_contato`) sempre repassa os três; `data_postgres/src/main.rs` (`handler_update_contato`) grava campo presente, mesmo vazio |
| O envio usa o telefone do contato | `atendimentos/mensagens.rs` (`resolver_destino_envio_outbound`), e também leitura, presença, foto e reprocesso |
| Conversa ativa é buscada só por contato | `atendimentos.rs` (`buscar_ativo_por_contato`), na ingestão e no "Iniciar atendimento" |
| Contato com conversa não troca de telefone | `adapters/cliente.rs` (`TelefoneTravado`) |
| Cada número do cartão vira um contato | `domain_contatos/src/leitura.rs` (`registro`) |
| A ficha mostra só o cliente de menor id | `atendimentos.rs` (`contato_do_atendimento`) |
| Produção na migração 54 | A versão em uso é `v0.2.4` (link `current` e `deploys.log`), e a última migração dessa tag é a `0054_contrato_de_canal.sql` |

### 2.2 Correções e achados novos

| # | Achado | Efeito no plano |
|---|---|---|
| A1 | **O MCP também apaga campos.** `update_contato` (`mcp_server/.../cadastros.py`) não conhece cargo, segmento e observações, e e-mail omitido vai como vazio | Entra na F0 |
| A2 | **O mesmo defeito está em produção** (`v0.2.4`) | F0 pode ir como hotfix, sem migração (§9) |
| A3 | **Não é só o número: a conexão também é escolhida por contato** (`conexao_do_contato`, 0050). Com dois números em duas conexões, a resposta sairia pela conexão errada | F3 resolve número **e** conexão pela conversa |
| A4 | **Origem provável dos "telefones" de 14 ou 15 dígitos:** quando o WhatsApp manda só o LID, sem o número, `webhook_ingress::extrair_sender` corta o `@lid` e os dígitos seguem como se fossem telefone | F3 fecha a entrada, além de tratar os existentes |
| A5 | `rbac.rs` tem teste que **proíbe** declarar `tenant:admin` numa rota, porque ele já é implícito | A rota de juntar declara só `operacional:admin` |
| A6 | A importação do histórico também escolhe a conversa só por contato (`atendimento_do_contato_no_instante`) | Passa a usar o número (F3) |
| A7 | Mesmo e-mail nem sempre é a mesma pessoa: e-mail geral de empresa é compartilhado | A regra de sugestão forte muda (D13) |
| A8 | A imagem antiga **não sobe** num banco com migração que ela não conhece: não há `set_ignore_missing` e há incidente registrado em `migrations/README.md`. O `aceito_migracao: sim` do runbook não resolve isso | Voltar versão depois de migrar exige restaurar o dump; o caminho normal é corrigir para frente |
| A9 | Em dev e prod, o usuário de `DATABASE_URL` é o mesmo `POSTGRES_USER` do container, que o Postgres cria como superusuário (nomes comparados nos arquivos de ambiente, sem conectar no banco). Superusuário ignora RLS, então hoje o isolamento entre empresas depende só do `WHERE tenant_id` | Toda consulta deste plano filtra `tenant_id`; a troca da role é assunto à parte (§11) |
| A10 | O app Dart envia campo preenchido com vazio de propósito e omite o que não foi informado (conferido no fonte de `protobuf` 6.1.0) | `optional` corrige também o app já instalado, sem impedir a ficha de limpar um campo |

Por causa de A9, nenhuma consulta ao banco foi feita: a conta que a aplicação usa é a do administrador, que não podia ser usada.

## 3. Decisões

| # | Decisão | Motivo |
|---|---|---|
| D1 | **Adotar o modelo da pesquisa**: tabela de números, empresa principal e sugestão em duas forças | É o padrão de vCard, celulares e CRMs, e resolve o envio errado. A alternativa, só agrupar contatos de um número cada, manteria cadastro, IA e empresa duplicados |
| D2 | `oraculo_contato.telefone` e `email` continuam como espelho do principal, mantidos por **gatilho no banco** | Há várias portas que gravam telefone; no gatilho nenhuma escapa. Já há gatilho no projeto (outbox, 0011) |
| D3 | Número único por empresa usuária, comparado por `telefone_chave` | Leva ao banco a regra do nono dígito, que hoje só o código garante |
| D4 | A conversa guarda o próprio número, e há uma conversa aberta por número | No WhatsApp, cada número é uma conversa separada |
| D5 | A trava da ingestão passa a ser pelo número, e o contato é relido depois dela | Evita que uma mensagem recebida durante a junção caia no contato que acabou de sair |
| D6 | **Departamento entra já na F1**, com o nome "Setor" na tela e a coluna `setor` | Custa uma coluna na migração que a F1 já terá. "Departamento" já é o nome das equipes de atendimento do sistema |
| D7 | Vários e-mails, em tabela própria, já na F1 | Está no pedido da F1, e a junção precisa guardar os dois |
| D8 | Empresa principal: a mais antiga ligada, trocável à mão. Sem principal marcada, vale a de menor id | Mantém o que a ficha mostra hoje |
| D9 | Card: nome; abaixo, a empresa; sem empresa, o telefone. Contato com mais de um número mostra também o final do número | Dois cartões da mesma pessoa precisam ser distinguíveis |
| D10 | **Juntar, desfazer e tratar sugestões: rota com `operacional:admin`**; o repositório confere `operacional:admin` ou `tenant:admin` | Os dois escopos existem. É o mesmo nível da importação e da lista branca, e juntar move conversas |
| D11 | Editar, vincular e mexer em números: `clientes:write` | É a regra atual do cadastro |
| D12 | Juntar dois contatos por vez, sem "juntar todos" | A prévia cabe na tela e o desfazer fica exato. Para três, repete-se |
| D13 | Sugestão **forte**: mesmo nome e mesma empresa, mesmo e-mail com nomes compatíveis, ou mesmo número em formas diferentes. **Fraca**: só o mesmo nome, com duas palavras ou mais, ou mesmo e-mail com nomes diferentes | Nome comum e e-mail geral não provam identidade |
| D14 | Desfazer por 30 dias; depois, as fotos de antes são apagadas | Mesmo prazo da importação e do Google; a foto tem dado pessoal |
| D15 | Depois de desfeita, a dupla fica marcada como "não são a mesma pessoa" | Senão a sugestão volta na hora. Juntar à mão continua possível |
| D16 | **Telefones de 14 ou 15 dígitos:** entram na tabela como `indefinido`, sem apagar nem converter | Podem ser LID ou, mais raramente, número estrangeiro válido. Não dá para saber o número real a partir deles. Continuam funcionando como hoje, não contam para sugestão, e a tela pede o número certo |
| D17 | Importação: um cartão com números de dois contatos existentes não junta; gera sugestão | Juntar exige pessoa |
| D18 | Do vCard, ler só nome, números e rótulos. E-mail, empresa, nota e aniversário seguem descartados | Mantém a minimização do plano 44; o pedido foi sobre números |
| D19 | Só o número principal renomeia o contato e atualiza o nome de perfil e a foto | A agenda costuma ter "Ana" e "Ana Trabalho" |
| D20 | IA divergente na junção: fica desligada, com aviso na prévia | O erro mais seguro é o robô calado |
| D21 | Lista branca continua **por número**. O selo diz "alguns" ou "todos". O lote de IA só pula quem tem todos ignorados | Um número ignorado não pode calar a pessoa inteira |
| D22 | MCP: `list_contatos` ganha a lista de números; não haverá ferramenta de juntar | Ação de alto impacto fica com uma pessoa vendo a prévia |

## 4. Modelo de dados

Quatro migrações, todas só com acréscimos. Em 2026-12-22 a última é a `0070`, e nenhuma branch remota tem arquivo novo de migração. O plano 46 reservou a `0071` no texto, mas ainda não a criou.

**Regra de numeração:** conferir no momento de cada merge. Se o plano 46 já tiver entrado, as deste plano são 0072 a 0075; se não, 0071 a 0074. O segundo a entrar usa a próxima livre, sempre antes do merge.

### M1 (F1) — `contato_setor_e_emails`
- `oraculo_contato.setor VARCHAR(100) NULL`.
- `oraculo_contato_email`: `id`, `tenant_id`, `contato_id` (cascata), `email VARCHAR(254)`, `rotulo` (`trabalho`, `pessoal`, `outro`), `principal`, `pela_ia`, `criado_em`.
- Único por `(contato_id, lower(email))`, e um principal por contato. **Não** é único por empresa usuária.
- Preenchida com o e-mail atual; gatilho mantém o espelho.

### M2 (F2) — `empresa_principal_do_contato`
- `oraculo_cliente_contatos`: `principal BOOLEAN NOT NULL DEFAULT FALSE` e `criado_em TIMESTAMPTZ NULL`.
- Marca como principal o cliente vivo de menor id de cada contato. Índice único parcial: um principal por contato.

### M3 (F3) — `numeros_do_contato`

```sql
CREATE TABLE oraculo_contato_telefone (
    id            SERIAL PRIMARY KEY,
    tenant_id     UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    contato_id    INT  NOT NULL REFERENCES oraculo_contato(id) ON DELETE CASCADE,
    telefone      VARCHAR(20) NOT NULL CHECK (telefone ~ '^[0-9]{8,15}$'),
    tipo          VARCHAR(12) NOT NULL DEFAULT 'telefone'
                  CHECK (tipo IN ('telefone', 'lid', 'indefinido')),
    rotulo        VARCHAR(12) NOT NULL DEFAULT 'celular'
                  CHECK (rotulo IN ('celular', 'trabalho', 'casa', 'outro')),
    principal     BOOLEAN NOT NULL DEFAULT FALSE,
    nome_perfil   VARCHAR(100) NULL,
    origem        VARCHAR(20) NULL,
    importacao_id INT NULL REFERENCES contato_importacao(id) ON DELETE SET NULL,
    criado_por_id INT NULL REFERENCES auth_user(id) ON DELETE SET NULL,
    criado_em     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    excluido_em   TIMESTAMPTZ NULL
);
CREATE UNIQUE INDEX oraculo_contato_telefone_chave_viva
    ON oraculo_contato_telefone (tenant_id, telefone_chave(telefone)) WHERE excluido_em IS NULL;
CREATE UNIQUE INDEX oraculo_contato_telefone_um_principal
    ON oraculo_contato_telefone (contato_id) WHERE principal AND excluido_em IS NULL;
```

- `oraculo_atendimento.telefone_conversa VARCHAR(20) NULL`, preenchido com o telefone do contato. Quem lê usa `COALESCE(telefone_conversa, contato.telefone)`.
- Função `conexao_da_conversa(tenant, contato, telefone)`: primeiro a conexão ativa por onde **aquele número** escreveu; depois a regra de hoje. A `conexao_do_contato` fica.
- **Preenchimento:** só contatos vivos com telefone no formato aceito. Com 14 ou 15 dígitos, `tipo = 'indefinido'`. Se dois contatos vivos tiverem a mesma chave, o número fica com o mais antigo, sai um aviso só com a contagem, e o outro contato continua como está e aparece como sugestão forte. A migração não falha por isso.
- **Gatilho:** criar contato cria o número principal; trocar o telefone atualiza o principal; excluir o contato libera os números.
- `whatsapp_contact.lid` já existe e passa a ser usado.

### M4 (F5) — `uniao_de_contatos`
- `contato_uniao`: principal, unido, escolhas (só o nome do campo e o lado escolhido), quem, quando, `desfeita_em`, `desfeita_por_id`.
- `contato_uniao_item`: `uniao_id`, `tabela`, `linha_id`, `acao`, `antes JSONB`, `depois JSONB`. Mesmo molde do `telefone_limpeza_log` da 0066.
- `contato_par`: `contato_menor_id < contato_maior_id`, único por par; `situacao` (`sugerido` ou `distintos`), origem, quem e quando.

Tabelas novas: RLS com `FORCE` e a política padrão de tenant, mais filtro explícito por `tenant_id` em toda consulta (A9). As consultas novas usam a API de runtime do sqlx, para não mudar o cache `.sqlx`.

## 5. Fatias

Uma branch e um merge na `dev` por fatia, com CI verde e revisão. Cada fatia pode ficar na beta sem a seguinte.

**Dependências com outras branches:** a F0 pode começar já. O encaminhamento de várias mensagens entrou na `dev` em `fb1ca04f`; F2 e F3 partem dessa versão da consulta e da tela de destinos. O plano 46 toca `admin.proto`, `grpc_web.rs` e os stubs: quem entrar depois atualiza a branch e gera os stubs de novo.

**Todas as fatias:** domínio sem I/O em `domain_contatos`; orquestração em `crates/application`; banco só pelo `data_postgres`. Logs, traces e auditoria levam ids, contagens e nomes de campo, nunca telefone, e-mail, nome ou observação.

### F0 — A edição para de apagar campos (sem migração)

- **Arquivos:** `server/crates/contracts/schemas/queries/admin.proto`; `runtime_api/src/grpc_web.rs`; stubs em `clients/packages/api_client/lib/src/generated/`; `mcp_server/src/mcp_server/tools/cadastros.py`; testes dos quatro lados.
- **Trabalho:**
  1. `optional` em `nome_contato`, `email`, `cargo`, `segmento` e `observacoes` de `UpdateMyContatoRequest`. Os números dos campos não mudam.
  2. O `runtime_api` só repassa o que veio. O `data_postgres` já trata campo ausente como "não mexe".
  3. MCP: `update_contato` passa a aceitar campos opcionais e só envia os informados; ganha cargo, segmento e observações. O texto que manda reenviar tudo é corrigido.
- **Aceite:**
  - contato com cargo "Compras" e observação "Prefere e-mail": trocar o nome pela lista mantém os dois;
  - a mensagem do app já instalado (sem os três campos) também os mantém;
  - a ficha com observação em branco limpa a observação;
  - MCP só com nome altera só o nome;
  - a auditoria lista só os campos que mudaram.
- **Observabilidade:** a auditoria `contato_editado` já existe, com nomes de campo.

### F1 — Cadastro completo, paginação e busca

**F1a, servidor (M1)**
- `MyContato` ganha `setor`, `emails` e `numeros`. Até a F3, `numeros` traz só o principal. Os campos antigos continuam.
- `CreateMyContato` aceita cargo, setor, segmento e observações.
- RPCs `AdicionarEmailDoContato`, `AtualizarEmailDoContato` e `RemoverEmailDoContato`.
- `ListMyContatos` ganha `cursor` e devolve `proximo_cursor` e `total`. O cursor usa última interação e id, para não repetir nem pular linha quando chega mensagem. Sem cursor, responde como hoje.
- `filtro_da_busca!` passa a cobrir empresa, e-mail e números. Ele continua sendo o mesmo da ação "IA de todos desta busca".
- E-mail gravado pela IA entra como principal só se o contato não tiver nenhum.

**F1b, app**
- Lista: nome; "cargo · empresa"; número principal com "+2" quando houver mais; e-mail; ícone quando houver observação, sem mostrar o texto. Carrega mais ao rolar.
- Novo e editar em seções: Identificação, Trabalho, Números, E-mails, Observações. Mesmos campos na ficha do atendimento.
- Aviso junto de Observações: "Não registre saúde, religião, opinião política ou outro dado sensível."
- Quem não tem `clientes:write` só lê.

- **Aceite:**
  - com 450 contatos sintéticos, rolar mostra os 450, sem repetir, mesmo com um deles recebendo mensagem no meio;
  - busca por "(11) 98888-0001", "11988880001" e "551188880001" acha o mesmo contato;
  - "grafica" acha contato ligado a "Gráfica Exemplo"; buscar por e-mail funciona;
  - a contagem de "IA de todos desta busca" bate com o total da lista;
  - remover o e-mail principal promove o seguinte;
  - app antigo com servidor novo, e o contrário, abrem a lista.
- **Observabilidade:** duração e quantidade na listagem, sem o termo buscado. Auditoria `contato.email_adicionado`, `contato.email_alterado` e `contato.email_removido`, só com ids.

### F2 — Vínculo com cliente e empresa nos cards

**F2a, servidor (M2)**
- `ListarClientesDoContato` e `DefinirEmpresaPrincipal`. `VincularContatoCliente` marca como principal o primeiro vínculo e, ao desvincular a principal, promove a mais antiga restante.
- `AtendimentoResumo`, `DestinoDeEncaminhamento`, `MyContato` e `ObterContatoDoAtendimentoResponse` ganham o nome da empresa.
- Busca por empresa no quadro e nos destinos do encaminhamento.
- O preenchimento de endereço pela IA (`clientes.rs`) passa a usar a empresa principal, e não o menor id.
- Evento `contato.atualizado { contato_id }` no tempo real. O quadro já recarrega a cada evento de negócio.

**F2b, app**
- Um seletor de cliente reaproveitado nas três portas: buscar, escolher ou criar (inclusive por CNPJ). A tela pertence ao `tenant_module` e é registrada pelo app hospedeiro, no molde de `CompletarPeloCnpj`.
- Ficha: várias empresas, principal marcada. Lista: item "Vincular a cliente" no menu. Edição: seção Empresas.
- O botão da ficha passa a respeitar `clientes:write`; hoje aparece para quem o servidor recusa.
- "Contatos do cliente" mostra o cargo.
- Card do quadro, card compacto e destino do encaminhamento conforme D9.

- **Aceite:**
  - vincular em cada uma das três portas mostra a empresa no card sem recarregar a tela à mão;
  - contato com duas empresas mostra a principal, e trocar a principal muda o card;
  - cliente excluído some do card, e a próxima empresa aparece;
  - sem empresa, aparece o telefone; sem nome, o telefone é o título e não se repete;
  - sem `clientes:write`, nenhum botão de vínculo aparece nas três portas;
  - contato ou cliente de outra empresa usuária é recusado.
- **Observabilidade:** auditorias de vínculo já existem; nova `contato.empresa_principal_alterada`.

### F3 — Números do contato e conversa por número

**F3a, base (M3), sem mudar comportamento:** tabela, preenchimento, gatilho e `telefone_conversa`. Toda conversa nova já nasce com o número gravado.

**F3b, leitura pelo número:**

| Ponto | Passa a |
|---|---|
| `telefone_gravado`, `buscar_por_telefone`, `salvar` | achar o contato por qualquer número e devolver o **id** |
| Ingestão e "Iniciar atendimento" | trava por número, relê o contato, busca conversa aberta por contato **e** número |
| Envio, reprocesso, leitura, presença, encaminhamento | número da conversa e `conexao_da_conversa` |
| "Digitando" recebido e histórico do aparelho | conversa daquele número |
| Selo e ação de lista branca, lote de IA | por número (D21) |
| Pedido de avaliação | número da conversa, com o nono dígito, ignorando entrada excluída |
| Importação e agenda | reconhecer qualquer número; só o principal renomeia |
| Desfazer importação | não apagar contato que ganhou número depois |
| Excluir contato | a confirmação informa quantos números e conversas |
| Ficha, card e "Não atender este número" | mostrar e usar o número da conversa |
| MCP `list_contatos` | devolver também a lista de números |

**F3c, LID:**
- a entrada deixa de tratar LID como telefone: a origem segue marcada até o `data_postgres`;
- quando o evento traz LID e número, o par é guardado em `whatsapp_contact.lid`;
- mensagem só com LID conhecido cai no contato certo; com LID desconhecido, a conversa é criada como hoje, com `tipo = 'lid'`. Nenhuma mensagem se perde;
- se mais tarde o par ligar dois contatos, vira sugestão forte. A tabela de sugestões é da F5; até lá, só o par fica guardado.

- **Aceite:**
  - contato com números A (conexão 1) e B (conexão 2): resposta na conversa de A sai por A e pela conexão 1; na de B, por B e pela conexão 2;
  - o mesmo vale para mídia, encaminhamento, "digitando", leitura e reprocesso;
  - mensagem de B, já cadastrado, não cria contato;
  - duas mensagens simultâneas do mesmo número criam uma conversa só;
  - trocar o principal não muda o destino das conversas existentes;
  - ignorar B não ignora A;
  - teste de salto **54 → última**: `run_to(54)`, dados sintéticos e `run`. Os dados incluem dois contatos com a mesma chave, telefone de 15 dígitos, nulo, fora do formato, contato excluído e contato com duas empresas;
  - a suíte atual passa; os testes que gravam dois contatos vivos com o mesmo número em formas diferentes são ajustados, porque o banco passa a recusar isso.
- **Observabilidade:** span `contato.resolver_numero` com `resultado` (`principal`, `secundario`, `lid`, `novo`); alerta se surgir `tipo = 'lid'` novo. F3b e F3c: sem evento de auditoria novo, de propósito.

### F4 — Adicionar número e importar vários

**F4a, tela**
- RPCs `AdicionarNumeroDoContato`, `AtualizarNumeroDoContato` (rótulo e principal) e `RemoverNumeroDoContato`. Teto de 10 números por contato.
- Antes de trocar o principal, preenche `telefone_conversa` das conversas antigas que estiverem sem ele.
- Número com conversa não pode ser removido, só deixar de ser principal.
- Número de outro contato: a recusa diz de quem é e, com a F5, oferece "Juntar" a quem tem permissão.
- A mensagem de telefone travado passa a orientar: "Adicione o número novo em Números."
- "Iniciar atendimento" pede o número quando há mais de um. `IniciarAtendimentoManual` ganha `telefone_id` opcional; ausente, vale o principal.
- Número `lid` ou `indefinido` aparece como "Número não reconhecido", com o atalho "Informar o número".

**F4b, importação**
- `ItemDeAgenda` passa a ter vários números com rótulo. vCard: `CELL`, `WORK`, `HOME` e `PREF`. CSV: coluna de tipo e ` ::: `.
- Regras por cartão, nesta ordem:

| Situação dos números | Resultado |
|---|---|
| Todos na lista branca | cartão ignorado, contado à parte |
| Nenhum conhecido | um contato com todos; principal = `PREF`, senão o primeiro celular, senão o primeiro |
| Conhecidos de **um** contato | os números novos entram nele; renomeia só se o principal estiver no cartão |
| Conhecidos de **dois ou mais** contatos | nada é gravado nesse cartão; conta como "a revisar" e, com a F5, vira sugestão |
| Só de contato excluído | não recria, como hoje |

- Número ignorado dentro de um cartão com outros válidos é deixado de fora e contado.
- A prévia mostra contatos novos, números a acrescentar e cartões a revisar. O número confirmado continua sendo exato.
- Desfazer o lote também tira os números que ele acrescentou e que não têm conversa.
- Agenda do WhatsApp: segue com um item por número, porque a fonte não informa mais que isso.

- **Aceite:**
  - cartão "Ana Exemplo" com três números cria um contato com três números e os rótulos certos;
  - importar o mesmo arquivo de novo não muda nada;
  - cartão com um número novo e um conhecido acrescenta só o novo;
  - cartão com números de dois contatos não altera nenhum;
  - desfazer devolve o estado anterior;
  - adicionar o mesmo número com e sem o nono dígito é recusado.
- **Observabilidade:** auditoria `contato.numero_adicionado`, `contato.numero_alterado` e `contato.numero_removido`, com ids; contagens novas na auditoria do lote.

### F5 — Juntar contatos

**F5a, servidor (M4)**
- `domain_contatos/src/uniao.rs`: regra pura de conflito, resultado e reversão.
- RPCs: `PreverUniaoDeContatos`, `JuntarContatos`, `ListarUnioesDeContatos`, `DesfazerUniaoDeContatos`, `ListarSugestoesDeUniao`, `MarcarContatosDistintos`.
- A prévia devolve um resumo do estado (hash). Se algo mudou até a confirmação, a junção é recusada e a prévia é refeita.
- Tudo numa transação, com trava de todos os números dos dois contatos em ordem fixa, a mesma da ingestão.

| Dado | Resultado |
|---|---|
| Nome, cargo, setor, segmento | o preenchido; com dois diferentes, a pessoa escolhe (padrão: o do principal) |
| Números, e-mails, empresas | todos; principal = o do contato principal |
| Observações | as duas, separadas, com a data da junção |
| Conversas e mensagens | todas, cada conversa com o seu número; abertas dos dois lados continuam abertas |
| Lista branca | não muda, por número |
| IA | igual nos dois: mantém; diferente: desligada |
| Foto | a do principal; sem ela, a do outro |
| Nomes anteriores, identificadores do WhatsApp | passam ao principal |
| Contato que saiu | fica excluído, com `metadados.unido_a`, e não aparece na aba "Excluídos" |

**Desfazer (30 dias):** devolve cada item ao dono anterior. Campo editado depois da junção não é sobrescrito, e a tela avisa quais ficaram. Conversa criada depois volta com o contato dono daquele número. Recusa, com motivo, se um número já não estiver no principal ou se houver junção mais nova envolvendo o principal: essa tem de ser desfeita antes.

**Limpeza:** tarefa diária no `scheduler` do worker apaga `antes` e `depois` com mais de 30 dias. Excluir o contato principal apaga na hora.

**F5b, app**
- Entradas: marcar dois contatos na lista, menu do contato, número repetido (F4) e faixa "Possíveis duplicados".
- Prévia: principal sugerido = o mais antigo, trocável; escolha só nos conflitos; quantas conversas mudam de lugar; avisos de IA e de número ignorado. O botão diz "Juntar em Ana Exemplo".
- "Junções" lista as recentes, com Desfazer e o prazo.

**F5c, sugestões**
- Calculadas na consulta (D13), até 50 por vez, com o motivo escrito. Ficam de fora os pares "distintos" e os números `lid` ou `indefinido`.
- "Não são a mesma pessoa" grava o par. Inclui os pares vindos da importação e do LID.

- **Aceite:**
  - depois de juntar, cada conversa continua respondendo pelo próprio número, e mensagem nova do segundo número cai no contato unido;
  - a soma de conversas e mensagens antes e depois é igual;
  - mensagem que chega durante a junção não cria contato nem se perde (teste concorrente);
  - falha no meio não deixa nada pela metade;
  - juntar e desfazer em seguida devolve o estado original, tabela por tabela;
  - desfazer depois de mensagens novas e de uma edição segue a regra acima;
  - no dia 31, desfazer é recusado e as fotos já foram apagadas;
  - o par recusado não volta como sugestão;
  - sem `operacional:admin`, as seis rotas recusam e a tela não oferece; contato de outra empresa usuária é recusado;
  - dois contatos sem nome nunca são sugeridos por nome.
- **Observabilidade:** span `contato.unir` com ids e contagens; métrica `smartcore_contato_uniao_total{acao,resultado}`; auditoria `contato.unido`, `contato.uniao_desfeita` e `contato.marcado_distinto`, com nomes de campo e lado escolhido, nunca o valor.

### F6 — Fechamento
1. `code-review` até não restar achado; `security-auditor` na F3 e na F5.
2. Beta do servidor com smoke verde e instalador Windows (`win-vX.Y.Z-beta.N`).
3. Teste com um aparelho real e dois números (depende do dono).
4. Atualizar `modelagem_dados/02_modulo_clientes.md` e `04_modulo_atendimentos.md`, `.context/docs/{data-flow,security}.md`, `migrations/README.md`, a D-D6 do plano 44 e a regra de rollback do `RUNBOOK_DEPLOY.md` (A8).

## 6. Ordem

`F0 → F1a → F1b → F2a → F2b → F3a → F3b → F3c → F4a → F4b → F5a → F5b → F5c → F6`

- F0 primeiro e sozinha: hoje há perda de dados.
- F3 completa antes de F4 e F5. Sem ela, um segundo número faria a resposta sair no número errado.
- F4b pode andar em paralelo com F5a. A sugestão gerada pela importação só é gravada depois da M4.

## 7. LGPD

- **Finalidade:** cadastro para atender e vender. Aniversário, endereço pessoal e foto da agenda ficam fora.
- **Observações:** aviso na tela, fora de log e auditoria, e a lista só indica que existe.
- **Fotos de antes da junção:** 30 dias, e apagadas se o contato for excluído.
- **Eliminação a pedido do titular:** precisa alcançar números, e-mails, histórico de nome, itens de união e `telefone_limpeza_log`. O plano registra a lista em `migrations/README.md`; não cria a ferramenta de anonimização, que não existe hoje.

## 8. Riscos

| Risco | Tratamento |
|---|---|
| Responder no número ou na conexão errada | número gravado na conversa, `conexao_da_conversa`, teste com duas conexões, F3 antes de F4 |
| Contato duplicado renascer depois da junção | busca pela tabela de números e trava por número |
| Juntar pessoas diferentes | sem junção automática, prévia, motivo da sugestão, permissão de administrador, desfazer |
| Migração falhar em produção | teste de salto 54 → última; conflito vira aviso, não erro; dump antes do deploy |
| Voltar versão depois de migrar | a imagem antiga não sobe (A8); corrigir para frente ou restaurar o dump |
| Gatilho recusar um lote de importação por corrida | o lote exclui antes os números já cadastrados; se ainda assim colidir, a transação volta inteira e a tela pede nova prévia |
| Consulta sem filtro de empresa usuária | a RLS hoje não protege (A9): teste de isolamento por RPC nova |
| Lista mais lenta com empresa, e-mails e números | busca por página, índices por `contato_id`; medir com 5.000 contatos sintéticos: até 300 ms |
| App antigo com servidor novo | campos antigos mantidos; só acréscimos no contrato |
| Stubs divergentes entre branches | gerar com `protoc_plugin` 25.0.0 (`/opt/dart-sdk`), depois de atualizar a branch |

## 9. Produção e RC

| Situação | RC |
|---|---|
| Betas na dev, qualquer fatia | não |
| F0 sozinha como hotfix a partir da `main` | não é obrigatório: não tem migração |
| Próxima release de produção vinda da `dev` | **obrigatório**, mesmo só com a F0: leva da 0055 à última, já pendentes |
| Releases seguintes com M1, M2, M3 ou M4 | obrigatório, um por release |

- Várias fatias na mesma release pedem **um** RC verde, não um por migração.
- O RC não roda migração em banco nenhum; ele só as lista. A prova do salto é o teste 54 → última no CI.
- F1 a F5 não dependem de uma ida intermediária à produção: tudo pode subir de uma vez.
- **Recomendação:** levar a F0 como hotfix, porque o defeito já está em produção e a release com migrações pode demorar.

## 10. Fora desta versão

Juntar três ou mais de uma vez; separar um número em contato novo; "juntar todos"; aniversário, endereço e etiquetas de contato; ler e-mail e empresa do vCard; exportar contatos para o celular; juntar clientes (empresas); ferramenta de anonimização; ferramenta de juntar no MCP; envio para LID.

## 11. Pontos que dependem do dono

Nenhum impede de começar.

1. **F0 em produção.** O defeito existe na `v0.2.4`. Levar a correção exige tag e aprovação, que são só suas. Sem isso, em produção, editar pela tela de Contatos continua apagando cargo, segmento e observações.
2. **Release com as migrações.** Depois da beta aprovada: RC, tag e aprovação.
3. **Teste com aparelho real e dois números.** Os testes automáticos não provam o caminho completo pelo WhatsApp.
4. **Números não reconhecidos.** Os 4 contatos com 14 ou 15 dígitos precisam que alguém da equipe informe o número certo; o sistema não tem como descobrir.
5. **Duplicados antigos.** Cartões já importados em contatos separados não guardam a ligação. Alguém com permissão de administrador precisa revisar as sugestões.
6. **Conta do banco (fora deste plano).** Dev e prod usam a conta de administrador para tudo, o que desliga a proteção do banco entre empresas. O script `infra/provision-db-role.sh` já existe; trocar exige mudar o secret e reimplantar, com sua aprovação em produção.
7. **Prazo de 30 dias das fotos da junção.** É escolha técnica, igual à da importação. Se houver orientação jurídica diferente, basta mudar o número.

## 12. O que não foi verificado

- Nada foi executado: o defeito da F0 foi confirmado por leitura, não reproduzido.
- Contagens de contatos, inclusive os 4 com 14 ou 15 dígitos, vêm da pesquisa e não foram refeitas. A origem por LID é o caminho encontrado no código, não a prova de cada caso.
- Quantos contatos existem na produção e quantos já perderam dados.
- Os pontos do código citados na F3 foram localizados pelo nome da função; o comportamento de cada um deve ser relido no início da fatia, também porque a `dev` recebeu o encaminhamento de várias mensagens no dia do plano.
- Se a Evolution aceita envio para LID; por isso ficou fora.
- Tempo da busca nova com volume alto: medir na F1.

## Correções aplicadas em relação à pesquisa

| Pesquisa | Plano | Fonte |
|---|---|---|
| Rota de juntar com `operacional:admin` ou `tenant:admin` | declarar só `operacional:admin` | teste em `rbac.rs` |
| Mesmo e-mail = sugestão forte | só com nomes compatíveis | e-mail geral de empresa |
| Risco descrito só para o número | número e conexão | migração 0050 |
| `optional` em três campos | cinco campos, e correção no MCP | `cadastros.py` |
| E-mails junto com a junção | e-mails na F1 | escopo pedido para a F1 |
| Origem dos 14/15 dígitos em aberto | caminho identificado e fechado | `extrair_sender` |
| Leitura com o administrador do banco | não repetida; plano feito só pelo código | restrição do pedido |

## Pedido literal do dono

> "dispare outro agente para ajustar o cadastro dos contatos. precisa ter opção de vincular a cliente tanto no atendimento quanto na lista dos contatos ou na edição. os contatos vinculados a empresa precisam mostrar o nome do contato e o nome da empresa na pré-visualização dos cards. o cadastro dos contatos estão muito pobres. precisa ter campos como cargo, obs, e campos uteis, não lembro os campos nas tabelas, mas na tela só mostra nome telefone e email. temos um problema pra resolver tambem. alguns contatos tem mais de um numero. inclusive se não me engano quando exporta do celular vai esses numeros. então precisa ter opção de adicionar numero e tambem consolidar ex: tem dois contatos da mesma pessoa com numero diferente, precisa ter opção para juntar esses contatos. estilo como os celulares já fazem. acho que toda a parte de contato precisa ser reformulado. dispare um agente para pesquisar sobre o assunto, depois um para planejar a implementação e por fim um para implementar de ponta a ponta"
