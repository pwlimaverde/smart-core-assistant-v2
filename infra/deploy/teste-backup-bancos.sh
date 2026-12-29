#!/usr/bin/env bash
# Teste do docker/backup/backup.sh contra um Postgres de verdade, nos dois modos:
# banco único (aplicação) e lista de bancos (Evolution). Precisa de Docker; só CI.
# Os comandos do `no_pg` expandem dentro do container, não aqui.
# shellcheck disable=SC2016
set -euo pipefail

RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
# A imagem sai do compose do Evolution: testa a que vai para o servidor.
IMG="$(sed -nE '/^  pg_backup_evolution:/,/^  [a-z_]+remoto:/s/^ *image: (.*)$/\1/p' "$RAIZ/docker/evolution/compose.yml" | head -n1)"
NOME="pg-teste-backup-$$"
trap 'docker rm -fv "$NOME" >/dev/null 2>&1 || true' EXIT
falha() { echo "FALHA $*"; exit 1; }
[ -n "$IMG" ] || falha "imagem do backup não encontrada no compose do Evolution"

docker run -d --name "$NOME" -e POSTGRES_USER=evolution -e POSTGRES_PASSWORD=teste \
  -e POSTGRES_DB=evogo_auth -v "$RAIZ/docker/backup:/opt/backup:ro" "$IMG" >/dev/null
# -h 127.0.0.1: o servidor temporário do initdb só escuta no socket.
for _ in $(seq 1 60); do
  docker exec "$NOME" pg_isready -q -h 127.0.0.1 -U evolution -d evogo_auth && break; sleep 1
done
docker exec "$NOME" psql -qU evolution -d evogo_auth -c 'CREATE TABLE sessoes AS SELECT 1 AS id' -c 'CREATE DATABASE evogo_users'
docker exec "$NOME" psql -qU evolution -d evogo_users -c 'CREATE TABLE usuarios AS SELECT 1 AS id'

ciclo() { # <pasta> <VAR=valor...>
  local pasta="$1"; shift
  local args=(); for v in "$@"; do args+=(-e "$v"); done
  docker exec -e PGHOST=127.0.0.1 -e PGUSER=evolution -e PGPASSWORD=teste -e BACKUP_UMA_VEZ=1 \
    -e "BACKUP_DIR=$pasta" "${args[@]}" "$NOME" sh /opt/backup/backup.sh
}
no_pg() { docker exec "$NOME" sh -c "$1"; }

saida="$(ciclo /tmp/evo "BACKUP_BANCOS=evogo_auth evogo_users" BACKUP_PREFIXO_ARQUIVO=evolution BACKUP_SERVICO=pg_backup_evolution)" \
  || falha "ciclo do Evolution: $saida"
echo "$saida"
[ "$(grep -c '"service":"pg_backup_evolution","event":"backup.concluido"' <<<"$saida")" -eq 2 ] || falha "log dos dois dumps"
no_pg 'pg_restore --list /tmp/evo/evolution-evogo_auth-*.dump | grep -q "TABLE public sessoes"' || falha "dump do evogo_auth"
no_pg 'pg_restore --list /tmp/evo/evolution-evogo_users-*.dump | grep -q "TABLE public usuarios"' || falha "dump do evogo_users"
no_pg 'test -s /tmp/evo/.ultimo_sucesso' || falha "marca de sucesso ausente"
echo "ok    lista de bancos: dois dumps válidos"

# Um banco falha: o outro é copiado, sai 1 e a marca não avança.
if ciclo /tmp/meio "BACKUP_BANCOS=nao_existe evogo_users" BACKUP_PREFIXO_ARQUIVO=evolution; then falha "falha parcial saiu 0"; fi
no_pg 'ls /tmp/meio/evolution-evogo_users-*.dump >/dev/null && ! test -e /tmp/meio/.ultimo_sucesso' || falha "falha parcial"
echo "ok    falha de um banco não impede o outro nem avança a marca"

# Banco único com retenção por quantidade: fica o novo, e só mexe no próprio prefixo.
no_pg 'mkdir /tmp/app && touch -d "2 days ago" /tmp/app/smartcore-antigo.dump /tmp/app/evolution-alheio.dump'
ciclo /tmp/app PGDATABASE=evogo_auth BACKUP_RETENCAO_MAX_ARQUIVOS=1
no_pg 'test "$(ls /tmp/app/smartcore-2*.dump | wc -l)" = 1 && ! test -e /tmp/app/smartcore-antigo.dump && test -e /tmp/app/evolution-alheio.dump' \
  || falha "banco único ou retenção"
echo "ok    banco único mantém o nome smartcore-<data>.dump e a retenção"
