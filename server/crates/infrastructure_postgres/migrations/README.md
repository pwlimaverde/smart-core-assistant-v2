# Migrations

## Regra que não tem exceção: migration aplicada é imutável

O `sqlx::migrate!` guarda em `_sqlx_migrations` o SHA-384 do arquivo. Alterar um
arquivo já aplicado — **inclusive só um comentário** — faz todo serviço que roda
migrations recusar subir:

```
Error: erro de migração: migration 32 was previously applied but has been modified
```

Não é aviso: é fatal, e por bom motivo. O sqlx não tem como saber se a mudança
foi um comentário ou um `DROP COLUMN`.

Isto aconteceu em 2026-09-11. O commit `07a15fd` acrescentou seis linhas de
comentário à `0032_mcp_oauth_grant.sql`, que já estava aplicada no banco de dev
desde 06:17 do mesmo dia. A imagem que aplicou a migration tinha sido construída
antes do commit, e os deploys seguintes falharam no `pull` por outro motivo — o
arquivo modificado só chegou ao servidor à noite, e aí `data_postgres`,
`worker` e `webhook_ingress` entraram em crash loop. A correção foi restaurar o
conteúdo exato e trazer a explicação para cá.

Três dias antes, 08 a 11 de setembro, a variante inversa causou uma interrupção
de três dias: a `0030` foi aplicada no banco de dev pela máquina do
desenvolvedor antes de a imagem publicada conter o arquivo, e todo restart
morria com `migration 30 was previously applied but is missing in the resolved
migrations`.

### Na prática

- Errou numa migration já aplicada? **Crie a próxima**, não edite a anterior.
- Precisa documentar algo sobre uma migration antiga? Escreva aqui.
- Aplicou uma migration de branch no banco compartilhado de dev? Ela precisa
  chegar à `dev` **antes** do próximo deploy, senão a stack não sobe.

## Notas por migration

### `0032_mcp_oauth_grant.sql` — sem `GRANT` explícito, de propósito

A migration `0018` configurou `ALTER DEFAULT PRIVILEGES IN SCHEMA public` para a
`smartcore_app_rt`, então toda tabela criada depois dela pela mesma role já
nasce com DML concedido. Verificado contra o banco de dev: `tenants_voucher`
(criada na `0027`, também sem `GRANT`) tem SELECT/INSERT/UPDATE/DELETE para a
role de runtime.

### `0063_origem_lote_e_historico_do_contato.sql` — histórico de nome e LGPD

`contato_nome_historico` guarda o nome anterior de cada troca (importação de
arquivo, sincronização da agenda e edição manual) e segue o contato por
`ON DELETE CASCADE`. Se um dia houver anonimização por pedido do titular sem
apagar a linha do contato, ela precisa limpar também
`contato_nome_historico` daquele contato — senão o nome antigo continua lá.
O arquivo importado nunca é gravado: `contato_importacao` guarda só formato,
contagens e o SHA-256 do conteúdo.

### `0069_encaminhamento_de_midia.sql` — envio agendado

`outbox.disponivel_em` diz a partir de quando o relay pode publicar o evento;
`NULL` publica já, como antes. É o que espaça os envios de um encaminhamento sem
ocupar o worker, que trata um evento por vez. Voltar para uma imagem anterior a
esta migration não é seguro: além de o sqlx recusar subir, o relay antigo
publicaria os agendados de uma vez.

### `0073_numeros_do_contato.sql` — números, espelho e LGPD

`oraculo_contato.telefone` é espelho do número principal de
`oraculo_contato_telefone`, mantido por gatilho nos dois sentidos. Código novo
lê e grava pela tabela; a coluna continua valendo para quem só precisa do
principal. O mesmo celular (com ou sem o nono dígito) em dois contatos vivos do
mesmo tenant passa a ser recusado pelo banco.

Eliminação de dados a pedido do titular precisa alcançar, além de
`oraculo_contato`: `oraculo_contato_telefone`, `oraculo_contato_email`,
`contato_nome_historico`, `oraculo_atendimento.telefone_conversa`,
`whatsapp_contact`, `telefone_limpeza_log` e `contato_uniao_item` (o antes e o
depois das junções, 0074).

### `0074_uniao_de_contatos.sql` — juntar, desfazer e LGPD

`contato_uniao_item` guarda o antes e o depois da ficha do contato principal
para o desfazer. O worker apaga os dois depois de 30 dias, e excluir o contato
principal apaga na hora. A linha do contato que saiu continua em
`oraculo_contato`, excluída e com `metadados.unido_a`: a eliminação a pedido do
titular precisa alcançar também essas linhas.

Os gatilhos de espelho não agem quando a transação liga `app.sem_espelho`
(`set_config(..., true)`). Só `clientes/uniao.rs` usa isso, e grava os dois
lados: ligar em outro lugar deixa a coluna e a tabela diferentes.

### `0075_sugestao_de_escrita.sql` — nasce bloqueada

`tenants_tenantconfig.sugestao_escrita_modo` nula herda o global
`SUGESTAO_ESCRITA_MODO`, que nasce `bloqueada`: a sugestão chama um provedor de
IA pago, então ligar é decisão de um administrador. `oraculo_sugestao_escrita_pref`
guarda só se o atendente quer a sugestão, nunca o texto digitado, e some com a
conversa ou com o usuário. Voltar para uma imagem anterior a esta migration não
funciona (o sqlx recusa subir); prefira corrigir com uma versão nova.

A **0077** guarda a fila da reanálise de mídia (`midia_analise_*` em
`oraculo_mensagem`). As colunas só somam; para desligar, use
`SMARTCORE_MIDIA_REANALISE=false` no worker.

A **0079** cadastra a reserva da visão (`VISION_RESERVA_*`) e da transcrição
(`TRANSCRICAO_RESERVA_*`), as duas no Google. Para desligar, deixe o valor vazio.

### `0078_modelos_de_ia_e_fallback_de_papel.sql` — padrões globais de IA

Troca os modelos que a OpenAI desliga em 2027 pelos já usados na dev, só onde o
par provedor e modelo ainda é o da 0009 (ou o vazio da 0076). Também grava
`AUTH_FALLBACK_ROLE_HABILITADO=false` se a chave não existir: vínculo sem
`module_permissions` passa a só leitura. Crie vínculos sempre com permissões
explícitas.
