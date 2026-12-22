# Pesquisa: reformulação dos contatos

Data: 22/12/2026. Base: `dev` em `3ba8cdbe`. Só pesquisa: nenhum código, banco ou plano foi alterado.

Marcação usada: **[código]** foi lido no repositório; **[banco]** é contagem feita no banco; **[web]** vem da página citada; **[inferência]** é conclusão minha, a confirmar em teste.

Abreviações de caminho:
- `mig/` = `server/crates/infrastructure_postgres/migrations/`
- `repo/` = `server/crates/infrastructure_postgres/src/`
- `dom/` = `server/crates/domain_contatos/src/`
- `proto` = `server/crates/contracts/schemas/queries/admin.proto`
- `tenant/` = `clients/modulos/tenant_module/lib/src/features/`
- `oper/` = `clients/modulos/operacional_module/lib/src/features/atendimento/`

## 0. Resumo para quem vai planejar

1. **Cargo, segmento e observações já existem** no banco, no contrato e na ficha do atendimento. A tela de Contatos é que não os mostra nem edita.
2. **Há um defeito de perda de dados hoje.** Editar um contato pela tela de Contatos apaga cargo, segmento e observações gravados pela ficha. Corrigir primeiro (§1.3).
3. **O sistema guarda um número por contato.** Na importação, um contato com dois números vira dois contatos com o mesmo nome. É decisão registrada (D-D6 do plano 44), não falha.
4. **O vínculo com cliente já existe (muitos para muitos)**, com duas portas: a ficha do atendimento e a tela de Clientes. Faltam a lista e a edição de contatos, e nenhum card mostra a empresa.
5. **Não existe juntar contatos na tela.** A migração 0066 já fez uma fusão, só para o mesmo número escrito de formas diferentes, e serve de molde.
6. **O maior risco técnico é responder no número errado.** O envio usa sempre `oraculo_contato.telefone`. Vários números exigem saber por qual deles cada conversa acontece (§3.1).

## 1. Estado atual

### 1.1 Tabelas e campos

**`oraculo_contato`** (`mig/0004_clientes_contatos.sql:6-21` e migrações seguintes) [código]

| Campo | Origem | Opcional? |
|---|---|---|
| `id`, `tenant_id` | 0004:7-8 | não |
| `telefone` VARCHAR(20) | 0004:9 | aceita nulo; CHECK de 8 a 15 dígitos (`0067:19`) |
| `nome_contato` VARCHAR(100) | 0004:10 | sim |
| `slug` | 0004:11 | não (padrão vazio) |
| `email` VARCHAR(254) | 0004:12 | sim; um só |
| `nome_perfil_whatsapp` VARCHAR(100) | 0004:13 | sim |
| `data_cadastro`, `ultima_interacao`, `ativo` | 0004:14-16 | não (têm padrão) |
| `metadados` JSONB | 0004:17 | não (padrão `{}`); guarda `entidades` extraídas pela IA |
| `foto_perfil`, `foto_perfil_url_origem` | 0004:18-19 | sim |
| `foto_verificada_em` | 0039 | sim |
| `excluido_em`, `excluido_por_id` | 0045:21 | sim |
| `cargo` VARCHAR(100), `segmento` VARCHAR(100), `observacoes` TEXT | 0052:6-9 | sim |
| `campos_pela_ia` TEXT[] | 0053 | não (padrão `{}`) |
| `ia_ativa` | 0055 | não (padrão desligada) |
| `origem` | 0063 | sim: `mensagem`, `manual`, `agenda_whatsapp`, `arquivo`; nulo = legado |
| `importacao_id` | 0063 | sim |

Unicidade: índice parcial `(tenant_id, telefone)` só entre não excluídos (`0045:52`). Ele compara a forma exata; a equivalência com e sem o nono dígito é garantida só pelo código (`repo/clientes/contatos.rs:230`).

**Telefones e e-mails:** não há tabela própria. Cada contato tem uma coluna de telefone e uma de e-mail.

**`oraculo_cliente`** (empresa ou pessoa; `0004:33-58`) [código]: só `nome_fantasia` é obrigatório. Opcionais: `razao_social`, `tipo`, `cnpj`, `cpf`, `telefone`, `site`, `ramo_atividade`, `observacoes`, endereço completo, `cargo_responsavel` (0052), `email` e retrato do cartão CNPJ (0065). CNPJ e CPF são únicos por tenant quando preenchidos.

**`oraculo_cliente_contatos`** (`0004:78-84`) [código]: `cliente_id` e `contato_id`, únicos em par. Não tem indicação de empresa principal, cargo no vínculo nem data. As chaves estrangeiras não conferem o tenant; o código confere (`repo/clientes/clientes.rs:979`).

**`whatsapp_whitelist`** (lista branca, chamada também "Números ignorados") [código]: `phone_number` e `name` obrigatórios, `contact_id` opcional, `active`. A entrada é por **número**. O selo da tela casa por `contact_id` **ou** por telefone (`repo/integracoes/whitelist.rs:278-285`).

**`whatsapp_contact`** (`0008`) [código]: JID do contato em cada conexão, com `contact_id` opcional. Um contato pode ter várias linhas.

**`contato_importacao` e `contato_nome_historico`** (`0063`) [código]: lote de importação, com desfazer por 30 dias, e nomes anteriores.

**Quem aponta para o contato:** `oraculo_atendimento`, `oraculo_cliente_contatos`, `whatsapp_contact`, `whatsapp_whitelist` e `contato_nome_historico`. As mensagens pendem do atendimento, não do contato.

### 1.2 Telas

| Tela | Mostra hoje | Falta |
|---|---|---|
| Lista de contatos (`tenant/contatos/presentation/pages/contatos_page.dart:307-436`) | foto, nome, selos (sem cadastro, origem, lista branca), telefone e e-mail (`:361-365`), miniatura, última interação, IA | empresa, cargo, outros números, vincular, juntar |
| Novo/editar contato (`tenant/contatos/presentation/widgets/dialogo_contato.dart:67-95`) | telefone, nome, e-mail | cargo, segmento, observações, empresa, mais números |
| Card do quadro (`oper/presentation/widgets/atendimento_card_content.dart:44-66`) | foto, nome, telefone, prévia, prioridade, atendente | empresa |
| Card compacto do modo atendimento (`oper/presentation/pages/kanban_page.dart:1718-1740`) | foto, nome, detalhe | empresa |
| Ficha do atendimento (`oper/presentation/widgets/painel_ficha.dart:2063-2190`) | nome, telefone, nome no WhatsApp, e-mail, cargo, segmento, observações, cliente; edita contato e cliente; vincula, desvincula e cria cliente; sugere cliente por CPF/CNPJ | mais números, mais de uma empresa, juntar |
| Clientes (`tenant/clientes/presentation/pages/clientes_page.dart`) | nome, razão social, detalhes e quantidade de contatos | nomes dos contatos na linha |
| Contatos do cliente (`tenant/clientes/presentation/widgets/dialogo_contatos_do_cliente.dart`) | nome e telefone; liga e desliga | cargo, criar contato novo ali |

Outros limites [código]:
- O modelo Dart da lista não tem cargo, segmento nem observações (`tenant/contatos/domain/model/contato.dart`), embora o servidor já os envie (`proto`, `MyContato` 9 a 11).
- A lista traz 50 contatos por padrão e no máximo 200, sem paginação (`proto`, `ListMyContatosRequest`; `server/apps/data_postgres/src/adapters/cliente.rs:252`). Um tenant da dev já tem 223.
- A busca cobre nome, telefone e nome de perfil (`repo/clientes/contatos.rs:14-22`). Não cobre e-mail nem empresa, e um telefone digitado com máscara não casa.
- Quadro e destino do encaminhamento também não buscam por empresa.

### 1.3 Defeito encontrado: edição apaga campos

Lendo o caminho inteiro [código]; não reproduzi em execução:
1. A tela de Contatos envia só id, nome, e-mail e telefone (`tenant/contatos/data/datasources/contatos_datasources.dart:83-90`).
2. No contrato, `cargo`, `segmento` e `observacoes` são `string` sem `optional`: não enviado chega como vazio.
3. O `runtime_api` sempre repassa os três (`server/apps/runtime_api/src/grpc_web.rs:6620-6627`).
4. O `data_postgres` trata campo presente e vazio como "apagar" (`server/apps/data_postgres/src/main.rs:7987-7990`).

Efeito: corrigir um nome na lista zera o que o atendente anotou na ficha. Na dev não há dano visível: nenhum contato tem esses campos preenchidos.

**Correção recomendada:** `optional` nos três campos do contrato e repasse só do que veio. Motivo: protege também versões antigas do app que continuam instaladas.

### 1.4 Números

- **Canônico** [código]: só dígitos, com DDI, sem sufixo de aparelho (`server/crates/domain_whatsapp/src/telefone.rs`: `canonico:103`, `validar:154`, `chave:171`, `variantes:227`).
- **0059** tirou o sufixo de aparelho do **remetente das mensagens**; não mexeu em contatos.
- **0066** normalizou contatos e lista branca e uniu os repetidos. **0067** criou o CHECK. **0068** valida o CHECK quando não sobra linha fora do padrão.
- **Contato com conversa não troca de telefone**: o servidor recusa e manda cadastrar outro contato (`main.rs:8026-8031`). Essa regra **cria** os duplicados que o dono descreve.
- **Importação de um contato com dois números** [código]: cada número válido e distinto vira um item com o mesmo nome (`dom/leitura.rs:64-118`; teste `varios_numeros_viram_varios_itens_com_o_mesmo_nome`). Saem **dois contatos sem ligação entre si**.
- O leitor de vCard descarta tipo do número, e-mail, empresa, cargo, nota e aniversário (`dom/vcard.rs:59-101`), por minimização. Fax fica de fora.
- **Agenda do WhatsApp**: cada JID é um item; a fonte só traz número e nomes. Não informa que dois números são da mesma pessoa.

### 1.5 Duplicidade

- **Mesmo número:** criação, edição e importação comparam com e sem o nono dígito e recusam ou reaproveitam.
- **Mesma pessoa com números diferentes:** nada detecta e nada junta.
- **Limpeza já feita (0066):** principal = o mais antigo; atendimentos, vínculos, JIDs, lista branca e histórico passam para ele; campos vazios são completados; o duplicado fica excluído com `metadados.unido_a`. Cada linha tem foto de antes em `telefone_limpeza_log`, com roteiro de reversão.

### 1.6 Vínculo com empresa

- Ficha: vincula, desvincula, cria e sugere. O botão **Vincular a cliente** aparece sem checar permissão (`painel_ficha.dart:2154-2161`), mas o servidor exige `clientes:write` (`server/apps/runtime_api/src/rbac.rs:204`).
- O banco aceita vários clientes por contato, mas a ficha mostra só o de menor id (`repo/atendimentos/atendimentos.rs:1704-1713`).
- O resumo do quadro não leva cliente (`proto`, `AtendimentoResumo`; consulta em `atendimentos.rs:1611`). É ali que o nome da empresa entra.

### 1.7 Contagens no banco

Um tenant da dev, o único com atividade nos logs consultados [banco]:

| Item | Quantidade |
|---|---|
| Contatos vivos / excluídos | 223 / 8 |
| Com nome | 166 |
| Com e-mail, cargo, segmento ou observações | 0 |
| Clientes / vínculos | 2 / 2 |
| Máximo de clientes por contato | 1 |
| Grupos com o mesmo nome | 1 (2 contatos) |
| Contatos vivos com a mesma chave de telefone | 0 |
| Contatos unidos pela 0066 | 2 |
| Importações registradas | 0 |
| Contatos com mais de um atendimento aberto | 1 |
| Contatos com `metadados.entidades` | 113 |

- As entidades são de pedido (tiragem, produto, prazo). Não há cargo nem empresa a aproveitar.
- 4 contatos têm "telefone" de 14 ou 15 dígitos. Pode ser LID do WhatsApp gravado como telefone [inferência]: passa no CHECK e não é número de verdade. Conferir antes da migração.
- **Produção:** o banco está na migração 54, então nada de 0055 em diante existe lá. As estatísticas do Postgres estimam zero linhas nas tabelas de contato; não confirmei com contagem exata.

**Como li:** não existe usuário de leitura no banco. Entrei pelo usuário administrador do container e troquei para o papel padrão `pg_read_all_data`, em sessão somente leitura. A exceção foi a primeira consulta, de versão do Postgres, papéis e última migração, feita como administrador e sem dado de cliente.

## 2. Pesquisa na web

### 2.1 Celulares e WhatsApp

| Tema | iPhone | Google Contacts / Android | WhatsApp |
|---|---|---|---|
| Vários números | o cartão aceita vários (vCard: `TEL` sem limite) [R1] | idem; formato vCard com tipos | uma conta por número [R7] |
| Sugerir duplicados | mesmo nome e sobrenome; faixa no topo da lista [R2] | "Merge & fix": um a um ou todos [R3] | manda usar a agenda do celular (resumo de busca) [R7] |
| Juntar à mão | Editar > Vincular Contatos [R2] | marcar os contatos e juntar [R3] | não tem |
| O que "juntar" faz | vincular mostra um cartão unificado, sem fundir os cartões; escolhe-se o nome exibido [R2] | um contato só | não se aplica |
| Desfazer | a página não explica | separar o contato; desfazer tudo dos últimos 30 dias [R3][R4] | não se aplica |
| Lembrar "não são a mesma pessoa" | "Não mesclar" (TechRepublic, via resumo de busca) | regra `TYPE_KEEP_SEPARATE` no Android [R5] | não tem |

- **Rótulos:** o vCard 4.0 define `work`, `home`, `cell`, `voice`, `fax` e outros, e `PREF` de 1 a 100, em que 1 é o preferido [R1][R6].
- As páginas do Google e da Apple **não dizem** o que acontece com números e e-mails ao juntar. Que todos sejam mantidos é o comportamento esperado, mas não achei fonte oficial.

### 2.2 CRMs

| Sistema | Campos de contato | Empresa | Juntar |
|---|---|---|---|
| HubSpot | telefone, celular, cargo, endereço, cidade, origem, fase; aniversário não é padrão [R8] | várias, com uma **principal** (resumo de busca) [R9] | vale o principal; o vazio é completado; o segundo e-mail vira secundário; históricos somados; **não desfaz** [R10] |
| Pipedrive | não conferi | uma organização | **prévia** antes de confirmar; vale o principal; permissão própria; **não desfaz** [R11] |
| Zoho | cargo, departamento, nascimento, origem, celular, descrição, endereço, conta [R12] | uma conta | registro mestre escolhido em conflito; até 3 por vez; **não desfaz** (resumo de busca) [R13] |
| Chatwoot | nome, e-mail, telefone, foto, empresa, atributos, notas [R14] | seção própria | conversas, etiquetas e atributos vão para o contato base; o outro é apagado; **não desfaz** [R15] |
| Odoo | não conferi | empresa-mãe | destino padrão = o mais antigo, trocável; **não desfaz** [R16] |

Sobre pré-visualização de cards, não achei documentação que descreva o layout. O padrão "nome e, abaixo, empresa" é recomendação minha e atende ao pedido do dono.

### 2.3 Deduplicação segura

- O Pipedrive só sugere pessoas com **mesmo nome e mais um sinal**: telefone, e-mail ou organização [R17].
- A Apple usa só o nome, o que é arriscado para nomes comuns.
- Pipedrive e Odoo avisam que é irreversível e pedem certeza antes.

### 2.4 Bibliotecas (context7)

- **sqlx:** `Transaction` desfaz tudo se sair de escopo sem `commit`; usa-se `&mut *tx` como executor. Serve para a fusão atômica.
- **Flutter:** `Autocomplete` tem exemplo oficial com busca em rede e espera de digitação; `RadioGroup` com `RadioListTile` atende à escolha de valor por campo. Conferir a versão do Flutter do projeto antes de usar `RadioGroup`.

## 3. Riscos

### 3.1 Perda ou troca de dados na fusão

| Risco | Por quê | Tratamento recomendado |
|---|---|---|
| **Responder no número errado** | o envio lê `oraculo_contato.telefone` (`repo/atendimentos/mensagens.rs:679-691`); leitura e foto fazem igual | gravar o número em cada atendimento e enviar por ele |
| **Duplicado renasce** | o número do contato unido fica numa linha excluída, e a mensagem seguinte só procura contatos vivos (`contatos.rs:230-254`) | a busca passa a ser pela tabela de números |
| Conversas abertas dos dois lados | a busca de atendimento ativo é por contato e pega o mais recente (`atendimentos.rs:729-746`) | buscar por contato **e** número; manter as duas abertas |
| Lista branca se espalha | o selo casa por `contact_id`; com um número ignorado, a pessoa toda parece ignorada | estado por número; a prévia avisa |
| IA muda de estado | `ia_ativa` é por contato | se divergirem, fica desligada, e a prévia mostra |
| E-mail ou observação perdidos | há uma coluna de cada | guardar os dois e-mails; somar as observações com data |
| Desfazer importação apaga demais | o desfazer dá DELETE no contato criado pelo lote (`repo/clientes/importacao.rs:487-495`) | não remover contato que participou de fusão ou ganhou número |
| Excluir contato | leva junto todas as conversas (`repo/exclusao.rs:296-314`) | a confirmação deve citar todos os números |

Dois pontos menores: a busca da presença ("digitando") e a do pedido de avaliação também comparam `c.telefone`. Esta última compara só a forma exata do número e não olha `excluido_em` (`server/apps/data_postgres/src/adapters/atendimento.rs:198-200`).

### 3.2 LGPD

- A lei exige finalidade e o mínimo necessário (art. 6º, I e III), dados exatos (art. 6º, V) e correção ou eliminação a pedido (art. 18) [R18].
- **Observações** é texto livre: pode receber dado sensível (saúde, religião, opinião política; art. 5º, II). A gráfica atende campanhas, então o risco de opinião política é concreto [inferência]. Recomendo aviso curto no campo e nunca enviar o conteúdo a log ou auditoria.
- A foto de antes da fusão contém dado pessoal. Precisa de prazo e de limpeza quando o titular pedir eliminação.
- Ler empresa, cargo e e-mail do vCard muda a decisão de minimização do plano 44 (D-D10 e o cabeçalho de `vcard.rs`). Nota, aniversário, endereço e foto devem continuar descartados.

### 3.3 Sincronização e importação

- A agenda do WhatsApp continua trazendo um item por número. Ela deve reconhecer **qualquer** número do contato, ou recria duplicados.
- Renomear por número secundário pode trocar o nome da pessoa: a agenda costuma ter "Ana" e "Ana Trabalho" [inferência]. Só o número principal deve renomear.
- Um cartão com dois números que já pertencem a dois contatos **não** deve juntá-los sozinho; deve gerar sugestão.
- Telefone fixo da empresa aparece em vários cartões. O número fica com o primeiro contato, como hoje.

## 4. Decisões recomendadas

| # | Decisão | Motivo |
|---|---|---|
| 1 | Tabela nova de números do contato: telefone, rótulo (celular, trabalho, casa, outro), principal, origem | um contato com vários números é o padrão de vCard, celulares e CRMs |
| 2 | Unicidade por `(tenant_id, telefone_chave(telefone))` entre vivos | leva ao banco a regra do nono dígito, que hoje só o código garante |
| 3 | `oraculo_contato.telefone` continua como espelho do principal | não quebra telas, MCP e consultas de uma vez |
| 4 | Atendimento guarda o número da conversa; uma conversa aberta por número | no WhatsApp cada número é uma conversa separada |
| 5 | Tabela de e-mails no mesmo molde | juntar dois contatos com e-mails diferentes não pode perder um deles |
| 6 | Manter o vínculo muitos para muitos e marcar uma empresa principal | é o modelo do HubSpot e define qual nome vai ao card |
| 7 | Card: nome, depois empresa principal; o telefone aparece quando não há empresa | atende ao pedido sem aumentar o card |
| 8 | Campos na tela: cargo, departamento (novo), segmento, observações, empresas, números, e-mails | úteis em contato de empresa |
| 9 | Aniversário, endereço e etiquetas de contato ficam fora da primeira entrega | minimização; o endereço já existe no cliente |
| 10 | Juntar só com confirmação; sem "juntar todos" | nome igual não prova que é a mesma pessoa |
| 11 | Sugestão forte: mesmo e-mail, ou mesmo nome e mesma empresa. Fraca: só o mesmo nome | segue a regra do Pipedrive; a tela mostra o motivo |
| 12 | Guardar "não são a mesma pessoa" | sem isso a sugestão volta sempre |
| 13 | Principal sugerido = o mais antigo, trocável; escolha por campo só onde há conflito | é a regra da 0066 e do Odoo |
| 14 | Desfazer por 30 dias, com foto de antes | melhor que os CRMs; mesmo prazo do Google e do desfazer de importação |
| 15 | Juntar exige `operacional:admin` ou `tenant:admin`; editar e vincular seguem em `clientes:write` | move conversas; é o mesmo nível da importação |
| 16 | Importação: um cartão vira um contato com vários números, com o rótulo do arquivo | corrige a origem do problema |
| 17 | Lista com paginação e busca por empresa, e-mail e qualquer número | 223 contatos já passam do teto de 200 |

**Desfazer a fusão:** mensagens que chegarem depois ficam no atendimento do próprio número (decisão 4), então a separação sabe para onde devolvê-las.

## 5. Ordem sugerida

1. Corrigir a edição que apaga campos (§1.3), sozinha e já.
2. Mostrar o que já existe: campos na lista e na edição, vínculo com cliente nas três portas, empresa nos cards.
3. Tabela de números, preenchimento a partir da coluna atual, busca, envio e lista branca por número.
4. Adicionar número na tela e importar vários números por contato.
5. Juntar, desfazer e sugestões de duplicados.

A etapa 3 vem antes da 5: juntar sem ela causa resposta no número errado e contato duplicado de novo.

## 6. Pontos em aberto para o planejamento

- Conferir os 4 contatos com 14 ou 15 dígitos antes de preencher a tabela de números.
- Contatos já separados por importação antiga não guardam a informação de que vieram do mesmo cartão. Só a sugestão por nome os alcança.
- A migração precisa funcionar também na produção, que ainda vai receber de 0055 em diante.
- As ferramentas do MCP devolvem contato com um telefone (`mcp_server/src/mcp_server/tools/leitura.py:218`); decidir se passam a listar todos.

## 7. Referências

- [R1] vCard 4.0, RFC 6350: https://www.rfc-editor.org/rfc/rfc6350.html
- [R2] Apple, contatos duplicados: https://support.apple.com/guide/iphone/merge-or-hide-duplicate-contacts-iph2ab28320d/ios
- [R3] Google, juntar duplicados: https://support.google.com/contacts/answer/7078226?hl=en
- [R4] Google, desfazer alterações: https://support.google.com/contacts/answer/7280886?hl=en
- [R5] Android, regras de agregação: https://developer.android.com/reference/android/provider/ContactsContract.AggregationExceptions
- [R6] IANA, elementos do vCard (via resumo de busca): https://www.iana.org/assignments/vcard-elements/vcard-elements.xhtml
- [R7] WhatsApp, vários números ou contas: https://faq.whatsapp.com/1068436057886812/?cms_platform=web
- [R8] HubSpot, propriedades padrão: https://knowledge.hubspot.com/properties/hubspots-default-contact-properties
- [R9] HubSpot, associar registros (via resumo de busca): https://knowledge.hubspot.com/records/associate-records
- [R10] HubSpot, juntar registros: https://knowledge.hubspot.com/records/merge-records
- [R11] Pipedrive, juntar duplicados: https://support.pipedrive.com/en/article/merge-duplicates
- [R12] Zoho, campos dos módulos: https://www.zoho.com/developer/help/api/modules-fields.html
- [R13] Zoho, juntar duplicados (via resumo de busca): https://help.zoho.com/portal/kb/articles/merge-duplicate-record
- [R14] Chatwoot, contexto do cliente: https://www.chatwoot.com/hc/user-guide/articles/1677237449-lesson-3-b-mastering-core-features
- [R15] Chatwoot, API de fusão (via resumo de busca): https://developers.chatwoot.com/api-reference/contacts/merge-contacts
- [R16] Odoo, juntar contatos: https://www.odoo.com/documentation/master/applications/essentials/contacts/merge.html
- [R17] Pipedrive, critérios de duplicado: https://support.pipedrive.com/en/article/how-does-the-merge-duplicates-feature-identify-duplicates-in-pipedrive
- [R18] LGPD, Lei 13.709/2018: https://www.planalto.gov.br/ccivil_03/_ato2015-2018/2018/lei/L13709.htm
- TechRepublic, duplicados no iOS 16 (via resumo de busca): https://www.techrepublic.com/article/merge-duplicate-contacts-ios-16/
- sqlx `Transaction`: https://docs.rs/sqlx/latest/sqlx/struct.Transaction.html
- Flutter `Autocomplete`: https://api.flutter.dev/flutter/material/Autocomplete-class.html
