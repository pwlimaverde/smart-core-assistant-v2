#!/bin/sh
# =============================================================================
# Cópia cifrada dos dumps do pg_backup para fora da VM (Cloudflare R2)
# =============================================================================
# Os dumps do `pg_backup` ficam no mesmo disco da VM que hospeda o banco: perder
# o disco ou a VM leva os dois juntos. Este script copia os dumps recentes para
# `backups-db/<ambiente>/` no bucket R2 do projeto.
#
# O bucket e a credencial são os mesmos da mídia, e divididos entre dev e prod
# (M12). Três travas decorrem disso:
#   - o conteúdo sobe cifrado (`rclone crypt`, senha BACKUP_REMOTO_SENHA). Sem a
#     senha o dump é irrecuperável: ela tem de existir também fora do VPS;
#   - o prefixo só pode ser um dos `backups-db/<ambiente>` conhecidos. Toda
#     escrita e toda exclusão passam pelo remoto `cofre`, que tem esse prefixo
#     como raiz: a retenção não alcança mídia nem backup de outro ambiente;
#   - o tamanho do BUCKET INTEIRO é medido a cada ciclo. Acima do aviso (5 GB),
#     registra e, com BACKUP_REMOTO_ACIMA_DO_AVISO=parar, deixa de enviar (dev).
#     Acima do teto (9 GB) ninguém envia: a cota gratuita do R2 é de 10 GB.
#
# Desligar: BACKUP_REMOTO=0 no `<env>.vars`. O serviço só existe com o profile
# `backup-remoto` (COMPOSE_PROFILES, no secret do ambiente, junto da credencial).
#
# `rclone copy --immutable` nunca sobrescreve (o nome do dump tem carimbo de
# data) e `--s3-no-check-bucket` dispensa a permissão de criar bucket.
# A retenção só roda se houver dump recente no destino: backup parado não pode
# terminar com a pasta vazia.
#
# BACKUP_REMOTO_ARVORE=1 (servidor de releases): a origem é uma árvore viva, não
# dumps com carimbo. Desce nas subpastas, atualiza o que mudou (o índice do feed é
# reescrito a cada versão) e, sem nada recente, não reprova: só não aplica a
# retenção. Assim a última versão publicada nunca vence no destino.
#
# Baixar e restaurar: infra/RUNBOOK_ROBUSTEZ.md, "Cópia fora da VM".
#
# Saída em JSON por linha, como o backup.sh (promtail -> Loki). Nunca registra o
# valor de credencial: só o NOME do que falta.
# =============================================================================
set -eu

ORIGEM="${BACKUP_DIR:-/backups}"
LIGADO="${BACKUP_REMOTO:-0}"
BUCKET="${BACKUP_REMOTO_BUCKET:-}"
PREFIXO="${BACKUP_REMOTO_PREFIXO:-}"
SENHA="${BACKUP_REMOTO_SENHA:-}"
RETENCAO_DIAS="${BACKUP_REMOTO_RETENCAO_DIAS:-90}"
PADRAO="${BACKUP_REMOTO_PADRAO:-smartcore-*.dump}"
AVISO_BYTES="${BACKUP_REMOTO_AVISO_BYTES:-5000000000}"
TETO_BYTES="${BACKUP_REMOTO_TETO_BYTES:-9000000000}"
ACIMA_DO_AVISO="${BACKUP_REMOTO_ACIMA_DO_AVISO:-avisar}"
INTERVALO="${BACKUP_REMOTO_INTERVALO_SEGUNDOS:-3600}"
REPETICAO="${BACKUP_REMOTO_REPETICAO_SEGUNDOS:-300}"
# Janela dos dumps enviados a cada ciclo: cobre uma VM parada por dias sem
# reenviar o histórico inteiro (o --immutable pula o que já está lá).
JANELA_H="${BACKUP_REMOTO_JANELA_HORAS:-72}"
# Marca do último envio bem-sucedido, lida pelo healthcheck do serviço.
MARCA="${BACKUP_REMOTO_MARCA:-/tmp/backup_remoto_ok}"
# Um ciclo só e sai com o código do resultado (teste e uso manual).
UMA_VEZ="${BACKUP_REMOTO_UMA_VEZ:-0}"
ARVORE="${BACKUP_REMOTO_ARVORE:-0}"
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
    [ -n "$SENHA" ] || f="$f BACKUP_REMOTO_SENHA"
    printf '%s' "${f# }"
}

# Sem quebra de linha, aspas e barra invertida (\134): o JSON da linha não quebra.
erro_do_rclone() {
    tr -d '\n"\134' </tmp/erro_remoto | head -c 300
}

# Bytes do bucket inteiro (mídia incluída): é o que conta na cota.
tamanho_do_bucket() {
    "$RCLONE" size "r2:$BUCKET" --json --s3-no-check-bucket -q 2>/tmp/erro_remoto |
        sed -n 's/.*"bytes":\([0-9][0-9]*\).*/\1/p'
}

copiar() {
    imutavel="--immutable"
    [ "$ARVORE" = "1" ] && imutavel=""
    # Só dumps prontos: o backup.sh grava em `.parcial` e renomeia no fim.
    # shellcheck disable=SC2086 # vazio some da linha de propósito
    "$RCLONE" copy "$ORIGEM" "cofre:" \
        --include "$PADRAO" \
        --max-age "${JANELA_H}h" \
        $imutavel \
        --s3-no-check-bucket \
        -q 2>/tmp/erro_remoto
}

# Quantos dumps recentes estão no destino, já decifráveis com a senha atual.
recentes() {
    recursivo=""
    [ "$ARVORE" = "1" ] && recursivo="-R"
    # shellcheck disable=SC2086 # vazio some da linha de propósito
    "$RCLONE" lsf "cofre:" $recursivo --files-only --include "$PADRAO" \
        --max-age "${JANELA_H}h" --s3-no-check-bucket -q 2>/tmp/erro_remoto | wc -l
}

aplicar_retencao() {
    if "$RCLONE" delete "cofre:" \
        --include "$PADRAO" \
        --min-age "${RETENCAO_DIAS}d" \
        --s3-no-check-bucket \
        -q 2>/tmp/erro_remoto; then
        return 0
    fi
    log WARN backup.remoto_retencao_falhou "Falha ao apagar dumps vencidos no destino" "\"erro\":\"$(erro_do_rclone)\""
}

enviar() {
    total="$(tamanho_do_bucket)"
    if [ -z "$total" ]; then
        log ERROR backup.remoto_falhou "Falha ao medir o bucket" "\"erro\":\"$(erro_do_rclone)\""
        return 1
    fi
    enviar_agora=1
    if [ "$total" -ge "$TETO_BYTES" ]; then
        log ERROR backup.remoto_teto "Bucket no teto da cota: nada enviado" "\"bytes\":$total,\"teto\":$TETO_BYTES"
        return 1
    elif [ "$total" -ge "$AVISO_BYTES" ]; then
        [ "$ACIMA_DO_AVISO" = "parar" ] && enviar_agora=0
        log WARN backup.remoto_tamanho "Bucket acima do limite de aviso" "\"bytes\":$total,\"aviso\":$AVISO_BYTES,\"enviando\":$enviar_agora"
    fi

    if [ "$enviar_agora" = "1" ]; then
        if ! copiar; then
            log ERROR backup.remoto_falhou "Falha ao copiar os dumps para fora da VM" "\"erro\":\"$(erro_do_rclone)\""
            return 1
        fi
        quantos="$(recentes)"
        if [ "$quantos" -eq 0 ] && [ "$ARVORE" = "1" ]; then
            log INFO backup.remoto_sem_novidade "Nada publicado na janela: retencao nao aplicada" "\"janela_h\":$JANELA_H"
            date -u +%s >"$MARCA"
            return 0
        fi
        if [ "$quantos" -eq 0 ]; then
            log ERROR backup.remoto_sem_recente "Nenhum dump recente no destino: retencao nao aplicada" "\"janela_h\":$JANELA_H"
            return 1
        fi
        aplicar_retencao
        log INFO backup.remoto_enviado "Dumps recentes copiados para fora da VM" \
            "\"recentes\":$quantos,\"janela_h\":$JANELA_H,\"retencao_dias\":$RETENCAO_DIAS,\"bytes_bucket\":$total"
    fi
    date -u +%s >"$MARCA"
    return 0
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

# Lista fechada: um prefixo errado (ou vazio) apontaria a retenção para a mídia.
case "$PREFIXO" in
backups-db/dev | backups-db/prod | backups-db/evolution | backups-db/releases) ;;
*)
    log ERROR backup.remoto_config_invalida "BACKUP_REMOTO_PREFIXO fora da lista permitida"
    parado 2
    ;;
esac
case "$RETENCAO_DIAS" in
'' | *[!0-9]* | 0 | 0* | [1-6])
    log ERROR backup.remoto_config_invalida "BACKUP_REMOTO_RETENCAO_DIAS precisa ser um inteiro a partir de 7"
    parado 2
    ;;
esac

# Remoto cifrado com raiz no prefixo. A senha entra pela entrada padrão e só
# existe no ambiente deste processo. O nome do arquivo fica legível (só tem o
# carimbo de data): dá para achar o dump certo antes de ter a senha em mãos.
RCLONE_CONFIG_COFRE_TYPE=crypt
RCLONE_CONFIG_COFRE_REMOTE="r2:$BUCKET/$PREFIXO"
RCLONE_CONFIG_COFRE_FILENAME_ENCRYPTION=off
RCLONE_CONFIG_COFRE_DIRECTORY_NAME_ENCRYPTION=false
if ! RCLONE_CONFIG_COFRE_PASSWORD="$(printf '%s\n' "$SENHA" | "$RCLONE" obscure - 2>/dev/null)" ||
    [ -z "$RCLONE_CONFIG_COFRE_PASSWORD" ]; then
    log ERROR backup.remoto_config_invalida "Falha ao preparar a senha de cifra"
    parado 2
fi
export RCLONE_CONFIG_COFRE_TYPE RCLONE_CONFIG_COFRE_REMOTE RCLONE_CONFIG_COFRE_PASSWORD \
    RCLONE_CONFIG_COFRE_FILENAME_ENCRYPTION RCLONE_CONFIG_COFRE_DIRECTORY_NAME_ENCRYPTION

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
