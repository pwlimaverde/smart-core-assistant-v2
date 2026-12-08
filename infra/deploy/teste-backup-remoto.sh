#!/bin/sh
# Teste do docker/backup/enviar_remoto.sh (cópia dos dumps para fora da VM).
#
# Sem rede e sem bucket: um `rclone` falso registra os argumentos e devolve o
# código pedido. Cobre: desligado por padrão, BACKUP_REMOTO=0, ligado sem
# configuração (só nomes no log, nunca valores), envio bem-sucedido (argumentos
# e marca do healthcheck) e falha do rclone.
#
# Uso: sh infra/deploy/teste-backup-remoto.sh   (código 0 = tudo passou)
set -eu

RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
SCRIPT="$RAIZ/docker/backup/enviar_remoto.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
falhas=0

cat >"$TMP/rclone" <<'EOF'
#!/bin/sh
printf '%s\n' "$@" >"$RCLONE_ARGS"
exit "${RCLONE_CODIGO:-0}"
EOF
chmod +x "$TMP/rclone"
mkdir -p "$TMP/backups"

# Roda o script num ambiente limpo; variáveis extras vêm como argumentos K=V.
rodar() {
    rm -f "$TMP/args" "$TMP/marca"
    set +e
    env -i PATH="/usr/bin:/bin" HOME="$TMP" \
        BACKUP_DIR="$TMP/backups" BACKUP_REMOTO_UMA_VEZ=1 BACKUP_REMOTO_MARCA="$TMP/marca" \
        RCLONE_BIN="$TMP/rclone" RCLONE_ARGS="$TMP/args" "$@" \
        sh "$SCRIPT" >"$TMP/saida" 2>&1
    codigo=$?
    set -e
}

confere() {
    descricao="$1"
    shift
    if "$@"; then
        echo "ok    $descricao"
    else
        echo "FALHA $descricao"
        sed 's/^/      /' "$TMP/saida"
        falhas=$((falhas + 1))
    fi
}

COMPLETA="BACKUP_REMOTO_BUCKET=smartcore-backup RCLONE_CONFIG_R2_ENDPOINT=https://exemplo.r2.cloudflarestorage.com RCLONE_CONFIG_R2_ACCESS_KEY_ID=chave-de-teste RCLONE_CONFIG_R2_SECRET_ACCESS_KEY=segredo-de-teste-123"

# 1. Sem BACKUP_REMOTO: desligado, sai 0 e não chama o rclone.
# shellcheck disable=SC2086 # COMPLETA são vários K=V de propósito
rodar $COMPLETA
confere "padrão é desligado (código 0)" [ "$codigo" -eq 0 ]
confere "desligado não chama o rclone" [ ! -e "$TMP/args" ]
confere "desligado registra backup.remoto_desligado" grep -q '"event":"backup.remoto_desligado"' "$TMP/saida"

# 2. BACKUP_REMOTO=0 explícito.
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=0 $COMPLETA
confere "BACKUP_REMOTO=0 sai 0" [ "$codigo" -eq 0 ]
confere "BACKUP_REMOTO=0 não chama o rclone" [ ! -e "$TMP/args" ]

# 3. Ligado sem configuração: código 2, nomes do que falta, valor nunca no log.
rodar BACKUP_REMOTO=1 RCLONE_CONFIG_R2_SECRET_ACCESS_KEY=segredo-de-teste-123
confere "ligado sem configuração sai 2" [ "$codigo" -eq 2 ]
confere "ligado sem configuração não chama o rclone" [ ! -e "$TMP/args" ]
confere "lista o que falta pelo nome" grep -q 'BACKUP_REMOTO_BUCKET BACKUP_REMOTO_ENDPOINT BACKUP_REMOTO_ACCESS_KEY_ID' "$TMP/saida"
confere "segredo não aparece no log" sh -c "! grep -q 'segredo-de-teste-123' '$TMP/saida'"

# 4. Ligado e completo: copia só dumps prontos, sem sobrescrever, e grava a marca.
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 BACKUP_REMOTO_PREFIXO=prod $COMPLETA
confere "envio bem-sucedido sai 0" [ "$codigo" -eq 0 ]
confere "rclone copy da pasta de dumps" grep -qx 'copy' "$TMP/args"
confere "destino com bucket e prefixo" grep -qx 'r2:smartcore-backup/prod' "$TMP/args"
confere "só dumps prontos" grep -qx 'smartcore-\*.dump' "$TMP/args"
confere "nunca sobrescreve (--immutable)" grep -qx -- '--immutable' "$TMP/args"
confere "dispensa criar bucket" grep -qx -- '--s3-no-check-bucket' "$TMP/args"
confere "marca do healthcheck gravada" [ -s "$TMP/marca" ]
confere "segredo não aparece no log (envio)" sh -c "! grep -q 'segredo-de-teste-123' '$TMP/saida'"

# 5. Sem prefixo: destino é a raiz do bucket.
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 $COMPLETA
confere "sem prefixo vai para a raiz do bucket" grep -qx 'r2:smartcore-backup' "$TMP/args"

# 6. Falha do rclone: código 1, ERROR no log, sem marca.
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 RCLONE_CODIGO=5 $COMPLETA
confere "falha do rclone sai 1" [ "$codigo" -eq 1 ]
confere "falha registra backup.remoto_falhou" grep -q '"event":"backup.remoto_falhou"' "$TMP/saida"
confere "falha não grava a marca" [ ! -e "$TMP/marca" ]

if [ "$falhas" -gt 0 ]; then
    echo "$falhas verificação(ões) falharam"
    exit 1
fi
echo "todas as verificações passaram"
