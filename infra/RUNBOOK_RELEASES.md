# Runbook: servidor de releases do app Windows

Serve o feed do Velopack e os instaladores em `releases.smartcoreassistant.com.br`. É
infraestrutura compartilhada: só muda pelo `deploy-infra.yml` (componente `releases`), com
aprovação do environment `prod`.

| O quê | Onde |
|---|---|
| Compose e imagem | `docker/releases/` |
| Bundle no servidor | `/opt/smartcore/infra/releases/releases/<id>/`, link `current` |
| Ambiente | secret `RELEASES_ENV_FILE_B64` (environment `prod`), gravado em `/opt/smartcore/infra/releases/env/releases.env` |
| Dados | `/opt/smartcore/releases-data/{beta,stable}/` (dono: uid 10001) |
| Cópia externa | R2, `backups-db/releases/`, cifrada, 30 dias |

## Publicar

Nunca à mão: a tag `win-vX.Y.Z-beta.N` (ou `win-vX.Y.Z`, com aprovação) roda o
`release-windows.yml`. O servidor recusa versão fora do formato do canal, pacote que não
confere com o índice (SHA-256 e tamanho), instalador com hash diferente do informado e token
do outro canal. Ficam as 5 últimas versões por canal; as demais continuam na GitHub Release.

## Conferir

```bash
curl -fsS https://releases.smartcoreassistant.com.br/health
curl -fsS https://releases.smartcoreassistant.com.br/feed/beta/releases.beta.json | head -c 300
docker logs --tail 50 smart-core-v2-releases
```

## Voltar

- O smoke reprovou: o deploy volta sozinho para o bundle anterior. No primeiro deploy por
  bundle, volta para o container antigo, que fica parado como `smart-core-v2-releases-antigo`
  até o smoke passar.
- Defeito achado depois: reverter o commit e aprovar o novo `deploy-infra.yml`.

## Trocar um token

1. `openssl rand -hex 32` (o mínimo aceito é 32 bytes; os dois canais têm de ser diferentes).
2. Gravar o arquivo inteiro no secret `RELEASES_ENV_FILE_B64` e o token novo em
   `RELEASES_UPLOAD_TOKEN` (do repositório para o beta, do environment `production-windows`
   para o estável).
3. `deploy-infra.yml`, componente `releases`.

## Restaurar a cópia externa

Com o ambiente do `releases_backup_remoto` (credencial e `BACKUP_REMOTO_SENHA`), num
container `rclone` descartável: configurar o remoto `crypt` sobre `backups-db/releases` como
em `docker/backup/enviar_remoto.sh`, `rclone copy cofre: /destino`, conferir o SHA-256 de um
`.nupkg` contra o `releases.beta.json`, `chown -R 10001` e trocar a pasta de dados.
