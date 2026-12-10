#!/usr/bin/env bash
# Instala o vigia dos serviços críticos no VPS (root). Idempotente; faz backup
# do que substitui em /root/.claude/backups/vigia-<data>/.
#
#   bash <checkout>/smart-agent-config/scripts/continuidade/instalar-vigia-vps.sh             # instala e ativa
#   bash <checkout>/smart-agent-config/scripts/continuidade/instalar-vigia-vps.sh --so-validar
#
# Roda a partir de qualquer checkout atualizado da `dev` (o espelho ou um worktree):
# copia o vigia.py para /usr/local/lib/smartcore-vigia/, porque o espelho pode estar
# na branch de outra tarefa, sem o arquivo. Do espelho a unit só usa o
# continuidade.py e os estados de execução (SMARTCORE_AGENT_CONFIG na unit).
set -euo pipefail

DIR_UNIDADES="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ESPELHO=/opt/smartcore/ops/smart-core-assistant-v2/smart-agent-config
DESTINO=/usr/local/lib/smartcore-vigia
BACKUP="/root/.claude/backups/vigia-$(date +%Y%m%d%H%M%S)"
UNIDADES=(smartcore-vigia.service smartcore-vigia.timer)

test -f "$DIR_UNIDADES/vigia.py" || { echo "faltando $DIR_UNIDADES/vigia.py"; exit 1; }
test -f "$ESPELHO/.claude/hooks/continuidade.py" || { echo "faltando continuidade.py no espelho"; exit 1; }

echo "== validação (py_compile + testes + ciclo seco + systemd-analyze)"
python3 -m py_compile "$DIR_UNIDADES/vigia.py"
python3 -m unittest discover -s "$DIR_UNIDADES" -p 'test_vigia.py'
SMARTCORE_AGENT_CONFIG="$ESPELHO" ROTEADOR_MACHINE=VPS python3 "$DIR_UNIDADES/vigia.py" --verificar --seco
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
for u in "${UNIDADES[@]}"; do cp "$DIR_UNIDADES/$u" "$TMP/"; done
# O ExecStart aponta para a cópia instalada; antes da 1ª instalação, valida contra o fonte.
test -f "$DESTINO/vigia.py" || sed -i "s#$DESTINO/vigia.py#$DIR_UNIDADES/vigia.py#" "$TMP/smartcore-vigia.service"
systemd-analyze verify "$TMP/smartcore-vigia.service" "$TMP/smartcore-vigia.timer"
if [ "${1:-}" = "--so-validar" ]; then exit 0; fi

echo "== backup em $BACKUP"
mkdir -p "$BACKUP"
cp -a "$DESTINO/vigia.py" "$BACKUP/" 2>/dev/null || true
for u in "${UNIDADES[@]}"; do
  cp -a "/etc/systemd/system/$u" "$BACKUP/" 2>/dev/null || true
done

echo "== script e unidades systemd"
install -d -m 755 "$DESTINO"
install -m 644 "$DIR_UNIDADES/vigia.py" "$DESTINO/vigia.py"
for u in "${UNIDADES[@]}"; do install -m 644 "$DIR_UNIDADES/$u" /etc/systemd/system/; done
systemd-analyze verify /etc/systemd/system/smartcore-vigia.service /etc/systemd/system/smartcore-vigia.timer
systemctl daemon-reload
systemctl enable --now smartcore-vigia.timer
systemctl list-timers smartcore-vigia.timer --no-pager
echo "ok. Estado: python3 $DESTINO/vigia.py --status · log: /var/lib/smartcore-vigia/log.jsonl · journalctl -u smartcore-vigia -n 50"
