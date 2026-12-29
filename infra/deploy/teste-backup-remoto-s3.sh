#!/usr/bin/env bash
# Teste do docker/backup/enviar_remoto.sh contra um servidor S3 de verdade.
#
# Dev e prod dividem o bucket com a mídia dos clientes. Este teste monta um bucket
# com mídia antiga, backup antigo de outro ambiente e arquivos alheios, roda o
# script no MESMO container do compose e compara a lista de objetos antes e
# depois: só o dump vencido do próprio ambiente pode sumir.
#
# Servidor: versitygw (o MinIO deixou de publicar imagem e binário). Precisa de
# Docker; roda só na CI.
set -euo pipefail

RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
# A imagem sai do compose: o teste roda com a versão que vai para o servidor.
IMG_RCLONE="$(sed -nE 's/^ *image: (rclone\/rclone:.*)$/\1/p' "$RAIZ/docker/stack/docker-compose.base.yml" | head -n1)"
IMG_S3="ghcr.io/versity/versitygw@sha256:6c597c8e9f7aa4ea25ebc1c414349949d1b385a08eac84705e1ec2a876bb8158"
NOME="s3-teste-backup-$$"
PORTA=17070
TMP="$(mktemp -d)"
trap 'docker rm -f "$NOME" >/dev/null 2>&1 || true; rm -rf "$TMP"' EXIT

falha() { echo "FALHA $*"; [ ! -s "$TMP/saida" ] || sed 's/^/      /' "$TMP/saida"; exit 1; }
ok() { echo "ok    $*"; }

[ -n "$IMG_RCLONE" ] || falha "imagem do rclone não encontrada no compose"
docker run -d --name "$NOME" -p "127.0.0.1:$PORTA:7070" \
  -e ROOT_ACCESS_KEY=teste -e ROOT_SECRET_KEY=segredo-teste -e VGW_PORT=:7070 \
  -e VGW_BACKEND=posix -e VGW_BACKEND_ARG=/dados --tmpfs /dados "$IMG_S3" >/dev/null

cat > "$TMP/env" <<EOF
RCLONE_CONFIG_R2_TYPE=s3
RCLONE_CONFIG_R2_PROVIDER=Other
RCLONE_CONFIG_R2_ENDPOINT=http://127.0.0.1:$PORTA
RCLONE_CONFIG_R2_ACCESS_KEY_ID=teste
RCLONE_CONFIG_R2_SECRET_ACCESS_KEY=segredo-teste
EOF
rc() { docker run --rm -i --network host --env-file "$TMP/env" -v "$TMP:$TMP" "$@"; }
rclone() { rc "$IMG_RCLONE" "$@"; }
SENHA="senha do teste com espaço"
OBSCURA="$(printf '%s\n' "$SENHA" | rclone obscure -)"
cofre() { # <ambiente> <comando do rclone...>
  local amb="$1"; shift
  rc -e RCLONE_CONFIG_COFRE_TYPE=crypt -e "RCLONE_CONFIG_COFRE_REMOTE=r2:balde/backups-db/$amb" \
    -e "RCLONE_CONFIG_COFRE_PASSWORD=$OBSCURA" -e RCLONE_CONFIG_COFRE_FILENAME_ENCRYPTION=off \
    -e RCLONE_CONFIG_COFRE_DIRECTORY_NAME_ENCRYPTION=false "$IMG_RCLONE" "$@"
}
objetos() { rclone lsf -R --files-only r2:balde | sort; }
enviar() { # <pasta dos dumps> <prefixo> [args do docker run...] -> $codigo
  local pasta="$1" prefixo="$2"; shift 2
  set +e
  rc --entrypoint /bin/sh -v "$RAIZ/docker/backup:/opt/backup:ro" -v "$pasta:/backups:ro" \
    -e BACKUP_REMOTO=1 -e BACKUP_REMOTO_UMA_VEZ=1 -e BACKUP_REMOTO_BUCKET=balde \
    -e "BACKUP_REMOTO_PREFIXO=$prefixo" -e "BACKUP_REMOTO_SENHA=$SENHA" -e BACKUP_REMOTO_RETENCAO_DIAS=14 "$@" \
    "$IMG_RCLONE" /opt/backup/enviar_remoto.sh > "$TMP/saida" 2>&1
  codigo=$?
  set -e
}

for _ in $(seq 1 30); do rclone mkdir r2:balde 2>/dev/null && break; sleep 1; done
rclone lsf r2: | grep -qx 'balde/' || falha "o servidor S3 não subiu"

# --- cenário: tudo com 400 dias, menos o dump novo -------------------------------
mkdir -p "$TMP/dumps" "$TMP/vazia" "$TMP/fonte"
printf 'PGDMP conteudo em claro do dump novo' > "$TMP/dumps/smartcore-20270102-000000.dump"
printf 'incompleto' > "$TMP/dumps/smartcore-20270102-010000.dump.parcial"
printf 'conteudo antigo' > "$TMP/fonte/velho"
touch -d '400 days ago' "$TMP/fonte/velho"
rclone copyto "$TMP/fonte/velho" "r2:balde/11111111-1111-1111-1111-111111111111/midia/foto.jpg"
rclone copyto "$TMP/fonte/velho" "r2:balde/smartcore-20250101-000000.dump"
rclone copyto "$TMP/fonte/velho" "r2:balde/backups-db/smartcore-20250101-000000.dump.bin"
rclone copyto "$TMP/fonte/velho" "r2:balde/backups-db/dev/anotacao.txt"
rclone copyto "$TMP/fonte/velho" "r2:balde/backups-db/development/smartcore-20250101-000000.dump.bin"
cofre prod copyto "$TMP/fonte/velho" "cofre:smartcore-20250101-000000.dump"
cofre evolution copyto "$TMP/fonte/velho" "cofre:evolution-evogo_auth-20250101-000000.dump"
cofre dev copyto "$TMP/fonte/velho" "cofre:smartcore-20250101-000000.dump"
objetos > "$TMP/antes"
[ "$(wc -l < "$TMP/antes")" -eq 8 ] || falha "cenário incompleto: $(tr '\n' ' ' < "$TMP/antes")"

# --- 1. sem dump recente: nada é apagado -----------------------------------------
enviar "$TMP/vazia" backups-db/dev
[ "$codigo" -eq 1 ] || falha "sem dump recente deveria sair 1 (saiu $codigo)"
objetos | cmp -s - "$TMP/antes" || falha "sem dump recente a retenção apagou algo"
ok "sem dump recente nada é apagado"

# --- 2. prefixo vazio ou alheio: recusa sem tocar o bucket -------------------------
for prefixo in "" backups-db 11111111-1111-1111-1111-111111111111; do
  enviar "$TMP/dumps" "$prefixo"
  [ "$codigo" -eq 2 ] || falha "prefixo '$prefixo' deveria sair 2 (saiu $codigo)"
  objetos | cmp -s - "$TMP/antes" || falha "prefixo '$prefixo' alterou o bucket"
done
ok "prefixo fora da lista não toca o bucket"

# --- 3. envio da dev: entra o novo, sai só o vencido da própria dev -----------------
enviar "$TMP/dumps" backups-db/dev
[ "$codigo" -eq 0 ] || falha "envio saiu $codigo"
{ grep -vx 'backups-db/dev/smartcore-20250101-000000.dump.bin' "$TMP/antes"
  echo 'backups-db/dev/smartcore-20270102-000000.dump.bin'; } | sort > "$TMP/esperado"
objetos > "$TMP/depois"
diff "$TMP/esperado" "$TMP/depois" || falha "a lista de objetos difere do esperado"
ok "retenção apagou só o dump vencido do próprio ambiente (mídia e prod intactas)"

# --- 4. cifrado no bucket, igual depois de decifrar --------------------------------
rclone cat r2:balde/backups-db/dev/smartcore-20270102-000000.dump.bin > "$TMP/bruto"
if grep -q 'em claro' "$TMP/bruto"; then falha "o dump está legível no bucket"; fi
cofre dev cat cofre:smartcore-20270102-000000.dump | cmp - "$TMP/dumps/smartcore-20270102-000000.dump" \
  || falha "o dump decifrado difere do original"
ok "dump cifrado no bucket e íntegro ao decifrar"

# --- 5. repetir o ciclo não muda nada ---------------------------------------------
enviar "$TMP/dumps" backups-db/dev
[ "$codigo" -eq 0 ] || falha "segundo ciclo saiu $codigo"
objetos | cmp -s - "$TMP/depois" || falha "o segundo ciclo alterou o bucket"
ok "segundo ciclo não altera o bucket"
if grep -qE 'senha do teste|segredo-teste' "$TMP/saida"; then falha "segredo no log"; fi

# --- 6. releases (árvore viva): sobe os canais, atualiza o índice, apaga só o vencido
arv=(-e BACKUP_REMOTO_ARVORE=1 -e 'BACKUP_REMOTO_PADRAO=/{beta,stable}/**')
mkdir -p "$TMP/rel/beta/feed" "$TMP/rel/.staging/x"
echo pacote > "$TMP/rel/beta/feed/App-1.nupkg"; echo indice-1 > "$TMP/rel/beta/feed/releases.beta.json"
echo parcial > "$TMP/rel/.staging/x/App-2.nupkg"
cofre releases copyto "$TMP/fonte/velho" "cofre:beta/feed/App-0.nupkg"
objetos > "$TMP/antes"
enviar "$TMP/rel" backups-db/releases "${arv[@]}"
[ "$codigo" -eq 0 ] || falha "envio dos releases saiu $codigo"
{ grep -vx 'backups-db/releases/beta/feed/App-0.nupkg.bin' "$TMP/antes"
  echo 'backups-db/releases/beta/feed/App-1.nupkg.bin'
  echo 'backups-db/releases/beta/feed/releases.beta.json.bin'; } | sort > "$TMP/esperado"
objetos > "$TMP/depois"
diff "$TMP/esperado" "$TMP/depois" || falha "releases: a lista de objetos difere do esperado"
echo indice-2-maior > "$TMP/rel/beta/feed/releases.beta.json"
enviar "$TMP/rel" backups-db/releases "${arv[@]}"
[ "$codigo" -eq 0 ] || falha "segundo envio dos releases saiu $codigo"
[ "$(cofre releases cat cofre:beta/feed/releases.beta.json)" = indice-2-maior ] || falha "o índice não foi atualizado"
ok "releases: canais copiados, índice atualizado, só o vencido apagado e nada do .staging"
echo "todas as verificações passaram"
