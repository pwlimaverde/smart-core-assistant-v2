#!/bin/sh
# Teste do docker/backup/enviar_remoto.sh (cópia dos dumps para fora da VM).
#
# Sem rede e sem bucket: um `rclone` falso registra os argumentos de cada chamada e
# devolve o que o teste pedir. Cobre: desligado por padrão, configuração
# incompleta ou perigosa (só nomes no log, nunca valores), envio, retenção presa
# ao remoto cifrado, limites de tamanho e falhas.
#
# O comportamento contra um S3 de verdade (o que é apagado e o que não é) está em
# teste-backup-remoto-s3.sh.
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
printf '%s\n' "$*" >>"$RCLONE_ARGS"
case "$1" in
obscure) read -r _; echo "senha-obscura"; exit 0 ;;
size) printf '{"count":3,"bytes":%s,"sizeless":0}\n' "${RCLONE_BYTES:-1000}"; exit "${RCLONE_CODIGO_SIZE:-0}" ;;
lsf) [ "${RCLONE_RECENTES:-1}" = 0 ] || echo "smartcore-20270101-000000.dump"; exit 0 ;;
esac
printf '%s %s\n' "$1" "$RCLONE_CONFIG_COFRE_REMOTE" >>"$RCLONE_ARGS.raiz"
exit "${RCLONE_CODIGO:-0}"
EOF
chmod +x "$TMP/rclone"
mkdir -p "$TMP/backups"

# Roda o script num ambiente limpo; variáveis extras vêm como argumentos K=V.
rodar() {
    rm -f "$TMP/args" "$TMP/args.raiz" "$TMP/marca"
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

COMPLETA="BACKUP_REMOTO_BUCKET=balde BACKUP_REMOTO_PREFIXO=backups-db/prod BACKUP_REMOTO_SENHA=senha-de-teste-456 RCLONE_CONFIG_R2_ENDPOINT=https://exemplo.r2.cloudflarestorage.com RCLONE_CONFIG_R2_ACCESS_KEY_ID=chave-de-teste RCLONE_CONFIG_R2_SECRET_ACCESS_KEY=segredo-de-teste-123"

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
confere "lista o que falta pelo nome" grep -q 'BACKUP_REMOTO_BUCKET BACKUP_REMOTO_ENDPOINT BACKUP_REMOTO_ACCESS_KEY_ID BACKUP_REMOTO_SENHA' "$TMP/saida"
confere "segredo não aparece no log" sh -c "! grep -q 'segredo-de-teste-123' '$TMP/saida'"

sem_segredo() { ! grep -qE 'segredo-de-teste-123|senha-de-teste-456|senha-obscura' "$TMP/saida"; }
nao_tocou() { ! grep -qE '^(copy|delete) ' "$TMP/args" 2>/dev/null; }

# 4. Ligado e completo: copia cifrado, aplica a retenção e grava a marca.
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 $COMPLETA
confere "envio bem-sucedido sai 0" [ "$codigo" -eq 0 ]
confere "copia para o remoto cifrado, só dumps, sem sobrescrever" \
    grep -q "^copy $TMP/backups cofre: --include smartcore-\*.dump .*--immutable --s3-no-check-bucket" "$TMP/args"
confere "retenção padrão de 90 dias no remoto cifrado" \
    grep -q '^delete cofre: --include smartcore-\*.dump --min-age 90d' "$TMP/args"
confere "raiz do remoto cifrado é o prefixo do ambiente" \
    [ "$(sort -u "$TMP/args.raiz" | tr '\n' ';')" = "copy r2:balde/backups-db/prod;delete r2:balde/backups-db/prod;" ]
confere "a senha não vai em argumento" sh -c "! grep -q 'senha-de-teste-456' '$TMP/args'"
confere "marca do healthcheck gravada" [ -s "$TMP/marca" ]
confere "segredo não aparece no log (envio)" sem_segredo

# 5. Prefixo fora da lista: recusa antes de tocar no bucket.
for prefixo in "" backups-db backups-db/ backups-db/prod/ backups-db/dev/.. outro /; do
    # shellcheck disable=SC2086
    rodar BACKUP_REMOTO=1 $COMPLETA BACKUP_REMOTO_PREFIXO="$prefixo"
    confere "prefixo '$prefixo' sai 2" [ "$codigo" -eq 2 ]
    confere "prefixo '$prefixo' não toca o bucket" nao_tocou
done

# 6. Retenção inválida ou curta demais: recusa.
for dias in "" 0 3 07 abc 14d; do
    # shellcheck disable=SC2086
    rodar BACKUP_REMOTO=1 $COMPLETA BACKUP_REMOTO_RETENCAO_DIAS="$dias"
    if [ -z "$dias" ]; then
        confere "retenção vazia usa o padrão" grep -q -- '--min-age 90d' "$TMP/args"
    else
        confere "retenção '$dias' sai 2" [ "$codigo" -eq 2 ]
        confere "retenção '$dias' não toca o bucket" nao_tocou
    fi
done

# 7. Tamanho do bucket: aviso (segue na prod, para na dev) e teto.
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 RCLONE_BYTES=6000000000 $COMPLETA
confere "acima do aviso a prod envia" grep -q '^copy ' "$TMP/args"
confere "acima do aviso registra backup.remoto_tamanho" grep -q '"event":"backup.remoto_tamanho"' "$TMP/saida"
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 BACKUP_REMOTO_ACIMA_DO_AVISO=parar RCLONE_BYTES=6000000000 $COMPLETA
confere "acima do aviso a dev não envia" nao_tocou
confere "acima do aviso a dev sai 0" [ "$codigo" -eq 0 ]
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 RCLONE_BYTES=9000000000 $COMPLETA
confere "no teto ninguém envia" nao_tocou
confere "no teto sai 1" [ "$codigo" -eq 1 ]
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 RCLONE_BYTES=desconhecido $COMPLETA
confere "sem saber o tamanho não envia" nao_tocou
confere "sem saber o tamanho sai 1" [ "$codigo" -eq 1 ]

# 8. Sem dump recente no destino: não apaga nada e acusa.
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 RCLONE_RECENTES=0 $COMPLETA
confere "sem recente sai 1" [ "$codigo" -eq 1 ]
confere "sem recente não aplica retenção" sh -c "! grep -q '^delete ' '$TMP/args'"
confere "sem recente não grava a marca" [ ! -e "$TMP/marca" ]

# 8b. Árvore viva (releases): desce nas pastas, atualiza e tolera período sem novidade.
ARVORE="BACKUP_REMOTO_ARVORE=1 BACKUP_REMOTO_PREFIXO=backups-db/releases BACKUP_REMOTO_PADRAO=/{beta,stable}/**"
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 $COMPLETA $ARVORE
confere "árvore sai 0" [ "$codigo" -eq 0 ]
confere "árvore copia só os canais, sem --immutable" \
    sh -c "grep '^copy ' '$TMP/args' | grep -F -- '--include /{beta,stable}/** ' | grep -qv -- --immutable"
confere "árvore procura recentes nas subpastas" grep -q '^lsf cofre: -R ' "$TMP/args"
confere "árvore aplica a retenção" grep -q '^delete cofre: ' "$TMP/args"
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 RCLONE_RECENTES=0 $COMPLETA $ARVORE
confere "árvore sem novidade sai 0" [ "$codigo" -eq 0 ]
confere "árvore sem novidade não aplica retenção" sh -c "! grep -q '^delete ' '$TMP/args'"
confere "árvore sem novidade grava a marca" [ -s "$TMP/marca" ]

# 9. Falha do rclone: código 1, ERROR no log, sem marca e sem retenção.
# shellcheck disable=SC2086
rodar BACKUP_REMOTO=1 RCLONE_CODIGO=5 $COMPLETA
confere "falha do rclone sai 1" [ "$codigo" -eq 1 ]
confere "falha registra backup.remoto_falhou" grep -q '"event":"backup.remoto_falhou"' "$TMP/saida"
confere "falha não aplica retenção" sh -c "! grep -q '^delete ' '$TMP/args'"
confere "falha não grava a marca" [ ! -e "$TMP/marca" ]

if [ "$falhas" -gt 0 ]; then
    echo "$falhas verificação(ões) falharam"
    exit 1
fi
echo "todas as verificações passaram"
