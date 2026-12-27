#!/usr/bin/env bash
# =============================================================================
# Vulnerabilidades conhecidas nas dependências travadas (lockfiles). Bloqueia.
#
#   audita-dependencias.sh rust     cargo audit nos três Cargo.lock
#   audita-dependencias.sh python   pip-audit nos três uv.lock
#   audita-dependencias.sh pub      osv-scanner no clients/pubspec.lock
#   audita-dependencias.sh excecoes imagem    só lista os IDs (o trivy do deploy-dev)
#
# Aviso novo chega pela base pública, sem commit nosso: se travar o CI, atualize a
# dependência. Quando não houver correção, ou ela não couber agora, a exceção vai
# em infra/ci/excecoes-auditoria.txt, com prova e validade de no máximo 30 dias.
# Exceção vencida reprova, para ninguém herdar um risco esquecido.
#
# Reprova: vulnerabilidade (todos) e `unsound` (Rust). Dependência sem manutenção
# ou retirada do índice só aparece no log: não é falha, e quem as troca é o lote
# semanal do Dependabot.
# =============================================================================
set -euo pipefail
RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
LISTA="${LISTA:-$RAIZ/infra/ci/excecoes-auditoria.txt}"
HOJE="${HOJE:-$(date -u +%F)}"
erro() { echo "::error::$*" >&2; exit 1; }

# IDs válidos de um ecossistema, um por linha. Linha torta, vencida ou com prazo
# acima de 30 dias reprova.
excecoes() {
  local eco="$1" limite linha e id validade prova
  limite=$(date -u -d "$HOJE + 30 days" +%F)
  while IFS= read -r linha; do
    case "$linha" in ''|'#'*) continue ;; esac
    IFS='|' read -r e id validade prova <<< "${linha// | /|}"
    [[ "$id" =~ ^[A-Z]+-[A-Za-z0-9-]+$ && "$validade" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ && -n "$prova" ]] \
      || erro "exceção malformada: $linha"
    [[ ! "$validade" < "$HOJE" ]] || erro "exceção $id venceu em $validade — corrija a dependência ou renove com prova"
    [[ ! "$validade" > "$limite" ]] || erro "exceção $id com prazo acima de 30 dias ($validade)"
    [ "$e" != "$eco" ] || echo "$id"
  done < "$LISTA"
}

audita_rust() {
  local ids id args=() lock falhou=0
  ids=$(excecoes rust); for id in $ids; do args+=(--ignore "$id"); done
  for lock in server clients/packages/local_engine_ffi/rust clients/plugins/velopack_flutter/rust; do
    echo "::group::cargo audit — $lock"
    cargo audit --deny unsound "${args[@]}" --file "$RAIZ/$lock/Cargo.lock" || falhou=1
    echo "::endgroup::"
  done
  [ "$falhou" = 0 ] || erro "dependência Rust vulnerável — ver os grupos acima"
}

audita_python() {
  local ids id args=() projeto req falhou=0
  ids=$(excecoes python); for id in $ids; do args+=(--ignore-vuln "$id"); done
  req="$(mktemp)"
  for projeto in ia_engine ia_engine_jev mcp_server; do
    echo "::group::pip-audit — $projeto"
    uv export -q --project "$RAIZ/$projeto" --frozen --no-emit-project --all-groups > "$req"
    uvx "pip-audit==${PIP_AUDIT_VERSAO:?}" -r "$req" --disable-pip --require-hashes "${args[@]}" || falhou=1
    echo "::endgroup::"
  done
  rm -f "$req"
  [ "$falhou" = 0 ] || erro "dependência Python vulnerável — ver os grupos acima"
}

audita_pub() {
  local ids id conf
  ids=$(excecoes pub); conf="$(mktemp --suffix=.toml)"
  for id in $ids; do printf '[[IgnoredVulns]]\nid = "%s"\nreason = "excecoes-auditoria.txt"\n' "$id" >> "$conf"; done
  osv-scanner scan source --config "$conf" --lockfile "$RAIZ/clients/pubspec.lock" \
    || erro "dependência Dart vulnerável — ver acima"
}

case "${1:-}" in
  rust|python|pub) "audita_$1" ;;
  excecoes) excecoes "${2:?uso: excecoes <ecossistema>}" ;;
  *) erro "uso: audita-dependencias.sh <rust|python|pub|excecoes ecossistema>" ;;
esac
