#!/bin/sh
# =============================================================================
# Cópia dos dumps do pg_backup para fora da VM (Cloudflare R2) — DESLIGADA
# =============================================================================
# Os dumps do `pg_backup` ficam no mesmo disco da VM que hospeda o banco: perder
# o disco ou a VM leva os dois juntos. Este script copia os dumps recentes para
# um bucket R2 dedicado ao backup (NÃO o bucket de mídia), com credencial própria.
#
# Desligado por padrão, em duas travas:
#   - o serviço `pg_backup_remoto` só existe com COMPOSE_PROFILES=backup-remoto;
#   - mesmo no ar, só envia com BACKUP_REMOTO=1.
# Para ligar (decisão do dono: bucket e credencial são recurso dele), no secret
# ENV_FILE_B64 do ambiente: COMPOSE_PROFILES=backup-remoto, BACKUP_REMOTO=1,
# BACKUP_REMOTO_BUCKET, BACKUP_REMOTO_ENDPOINT, BACKUP_REMOTO_ACCESS_KEY_ID e
# BACKUP_REMOTO_SECRET_ACCESS_KEY (o compose as entrega ao rclone como
# RCLONE_CONFIG_R2_*). Opcional: BACKUP_REMOTO_PREFIXO (padrão: nenhum).
#
# `rclone copy --immutable` nunca sobrescreve nem apaga nada no bucket (o nome do
# dump tem carimbo de data), e `--s3-no-check-bucket` dispensa a permissão de
# criar bucket: a credencial pode ser só de escrita de objeto. Retenção remota é
# regra de ciclo de vida do próprio bucket.
#
# Saída em JSON por linha, como o backup.sh (promtail -> Loki). Nunca registra o
# valor de credencial: só o NOME do que falta.
# =============================================================================
set -eu

ORIGEM="${BACKUP_DIR:-/backups}"
LIGADO="${BACKUP_REMOTO:-0}"
BUCKET="${BACKUP_REMOTO_BUCKET:-}"
PREFIXO="${BACKUP_REMOTO_PREFIXO:-}"
INTERVALO="${BACKUP_REMOTO_INTERVALO_SEGUNDOS:-3600}"
REPETICAO="${BACKUP_REMOTO_REPETICAO_SEGUNDOS:-300}"
# Janela dos dumps enviados a cada ciclo: cobre uma VM parada por dias sem
# reenviar o histórico inteiro (o --immutable pula o que já está lá).
JANELA_H="${BACKUP_REMOTO_JANELA_HORAS:-72}"
# Marca do último envio bem-sucedido, lida pelo healthcheck do serviço.
MARCA="${BACKUP_REMOTO_MARCA:-/tmp/backup_remoto_ok}"
# Um ciclo só e sai com o código do resultado (teste e uso manual).
UMA_VEZ="${BACKUP_REMOTO_UMA_VEZ:-0}"
RCLONE="${RCLONE_BIN:-rclone}"

log() {
    nivel="$1"
    evento="$2"
    mensagem="$3"
    extra="${4:-}"
    ts="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    if [ -n "$extra" ]; then
        printf '{"ts":"%s","level":"%s","service":"pg_backup_remoto","event":"%s","message":"%s",%s}\n' \
            "$ts" "$nivel" "$evento" "$mensagem" "$extra"
    else
        printf '{"ts":"%s","level":"%s","service":"pg_backup_remoto","event":"%s","message":"%s"}\n' \
            "$ts" "$nivel" "$evento" "$mensagem"
    fi
}

# Parado de propósito (desligado ou mal configurado): fica no ar sem enviar,
# para o restart do Docker não transformar a recusa num laço de reinícios.
parado() {
    if [ "$UMA_VEZ" = "1" ]; then
        exit "$1"
    fi
    while :; do sleep 86400; done
}

# Nomes (nunca valores) do que falta para enviar.
faltando() {
    f=""
    [ -n "$BUCKET" ] || f="$f BACKUP_REMOTO_BUCKET"
    [ -n "${RCLONE_CONFIG_R2_ENDPOINT:-}" ] || f="$f BACKUP_REMOTO_ENDPOINT"
    [ -n "${RCLONE_CONFIG_R2_ACCESS_KEY_ID:-}" ] || f="$f BACKUP_REMOTO_ACCESS_KEY_ID"
    [ -n "${RCLONE_CONFIG_R2_SECRET_ACCESS_KEY:-}" ] || f="$f BACKUP_REMOTO_SECRET_ACCESS_KEY"
    printf '%s' "${f# }"
}

enviar() {
    destino="r2:$BUCKET${PREFIXO:+/$PREFIXO}"
    # Só dumps prontos: o backup.sh grava em `.parcial` e renomeia no fim.
    if "$RCLONE" copy "$ORIGEM" "$destino" \
        --include 'smartcore-*.dump' \
        --max-age "${JANELA_H}h" \
        --immutable \
        --s3-no-check-bucket \
        -q 2>/tmp/erro_remoto; then
        date -u +%s >"$MARCA"
        log INFO backup.remoto_enviado "Dumps recentes copiados para fora da VM" "\"janela_h\":$JANELA_H"
        return 0
    fi
    # Sem quebra de linha, aspas e barra invertida (\134): o JSON da linha não quebra.
    erro="$(tr -d '\n"\134' </tmp/erro_remoto | head -c 300)"
    log ERROR backup.remoto_falhou "Falha ao copiar os dumps para fora da VM" "\"erro\":\"$erro\""
    return 1
}

if [ "$LIGADO" != "1" ]; then
    log INFO backup.remoto_desligado "Envio para fora da VM desligado (BACKUP_REMOTO diferente de 1)"
    parado 0
fi

falta="$(faltando)"
if [ -n "$falta" ]; then
    log ERROR backup.remoto_config_incompleta "BACKUP_REMOTO=1 sem a configuracao completa" "\"faltando\":\"$falta\""
    parado 2
fi

log INFO backup.remoto_iniciado "Envio para fora da VM ligado" "\"intervalo_s\":$INTERVALO,\"janela_h\":$JANELA_H"
while :; do
    if enviar; then
        [ "$UMA_VEZ" = "1" ] && exit 0
        sleep "$INTERVALO"
    else
        [ "$UMA_VEZ" = "1" ] && exit 1
        log WARN backup.remoto_repeticao "Nova tentativa em breve" "\"em_s\":$REPETICAO"
        sleep "$REPETICAO"
    fi
done
