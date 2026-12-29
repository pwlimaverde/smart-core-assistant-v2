#!/usr/bin/env bash
# Teste do smoke.sh: a porta de cada web só é cobrada se o serviço existir no
# compose. Sem Docker: `docker` e `curl` falsos.
# Uso: bash infra/deploy/teste-smoke-web.sh   (código 0 = tudo passou)
set -euo pipefail
AQUI="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/bin" "$TMP/raiz/prod/releases/v1"
cat > "$TMP/bin/docker" <<'EOF'
#!/usr/bin/env bash
case " $* " in
  *" config --services "*) tr ' ' '\n' <<<"$SERVICOS" ;;
  *" ps -q "*) echo abc123 ;;
  *".RestartCount"*) echo 0 ;;
  *".State.Status}}"*) echo running ;;
  *".State.Health"*) echo healthy ;;
  *" psql "*) echo 0 ;;
esac
EOF
cat > "$TMP/bin/curl" <<'EOF'
#!/usr/bin/env bash
echo "$*" >> "$CHAMADAS"
case "$*" in *:9001/*) printf "$CODIGO_WEB" ;; *:9002/*) printf "$CODIGO_TENANT" ;; *:9003/*) printf "${CODIGO_SITE:-200}" ;; *) printf 000 ;; esac
EOF
chmod +x "$TMP/bin/"*
b="$TMP/raiz/prod/releases/v1"
printf 'HOST_BRIDGE_IP=127.0.0.1\nPOSTGRES_USER=u\nPOSTGRES_DB=d\n' > "$b/.env"
printf 'WEB_HOST_PORT=9001\nWEB_TENANT_HOST_PORT=9002\nSITE_HOST_PORT=9003\n' > "$b/prod.vars"
falhas=0
caso() { # nome, saída esperada, consulta a 9002? (0/1), serviços, código web, código tenant
  export CHAMADAS="$TMP/chamadas"; : > "$CHAMADAS"
  local rc=0 consultou=0
  PATH="$TMP/bin:$PATH" SMARTCORE_RAIZ="$TMP/raiz" SMOKE_ESPERA_INICIAL=0 \
    SERVICOS="$4" CODIGO_WEB="$5" CODIGO_TENANT="$6" \
    bash "$AQUI/smoke.sh" prod v1 > "$TMP/saida" 2>&1 || rc=$?
  grep -q ':9002/' "$CHAMADAS" && consultou=1
  if [ "$rc" = "$2" ] && [ "$consultou" = "$3" ]; then echo "ok  $1"
  else echo "FALHOU $1 (rc=$rc, consultou=$consultou)"; cat "$TMP/saida"; falhas=1; fi
}
caso "com web-tenant no ar"          0 1 "postgres web web-tenant" 200 200
caso "com web-tenant fora do ar"     1 1 "postgres web web-tenant" 200 404
caso "sem o serviço, não cobra"      0 0 "postgres web" 200 000
caso "web admin continua obrigatória" 1 0 "postgres web" 404 000
caso "com o site no ar"             0 0 "postgres web site" 200 000
CODIGO_SITE=404 caso "com o site fora do ar" 1 0 "postgres web site" 200 000
exit $falhas
