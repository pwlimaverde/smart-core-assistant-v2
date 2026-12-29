#!/usr/bin/env bash
# Consulta endereços públicos e falha se algum não responder o código esperado.
# Uso: sonda-externa.sh 'URL=código' ...
# Três tentativas com espera: um soluço de rede não vira e-mail.
set -uo pipefail
[ $# -gt 0 ] || { echo "uso: $0 'URL=código' ..." >&2; exit 2; }
falhas=0
for par in "$@"; do
  url="${par%=*}"; esperado="${par##*=}"; codigo=000
  for ((i = 1; i <= ${TENTATIVAS:-3}; i++)); do
    codigo=$(curl -s -o /dev/null -w '%{http_code}' --max-time 20 "$url") || codigo=000
    [ "$codigo" = "$esperado" ] && break
    [ "$i" -lt "${TENTATIVAS:-3}" ] && sleep 20
  done
  if [ "$codigo" = "$esperado" ]; then echo "ok  $url ($codigo)"
  else echo "::error::$url respondeu $codigo (esperado $esperado)"; falhas=1; fi
done
exit $falhas
