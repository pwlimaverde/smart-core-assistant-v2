#!/bin/sh
# Teste do proxy do Docker que o watchdog usa (CI): lista, inspeciona e reinicia;
# criar, executar, ler log e ver imagem são recusados.
#   uso: sh infra/deploy/teste-docker-proxy.sh   (na raiz do repositório)
set -eu
imagem="$(sed -n 's/^ *image: *\(tecnativa\/docker-socket-proxy:.*\)$/\1/p' docker/stack/docker-compose.base.yml)"
p="teste-proxy-$$"; alvo="teste-alvo-$$"
trap 'docker rm -f "$p" "$alvo" >/dev/null 2>&1 || true' EXIT
docker run -d --name "$alvo" busybox:1.37 sleep 600 >/dev/null
docker run -d --name "$p" -p 127.0.0.1:12375:2375 -v /var/run/docker.sock:/var/run/docker.sock:ro \
  -v "$PWD/docker/stack/docker-proxy/haproxy.cfg":/usr/local/etc/haproxy/haproxy.cfg.template:ro "$imagem" >/dev/null
url=http://127.0.0.1:12375
i=0
until curl -fsS "$url/_ping" >/dev/null 2>&1; do
  i=$((i + 1)); [ "$i" -lt 30 ] || { docker logs "$p" >&2; echo "FALHOU: o proxy não subiu" >&2; exit 1; }
  sleep 1
done
confere() { # código esperado, método, caminho
  codigo="$(curl -s -o /dev/null -w '%{http_code}' --path-as-is -X "$2" "$url$3")"
  [ "$codigo" = "$1" ] || { echo "FALHOU: $2 $3 devolveu $codigo (esperado $1)" >&2; exit 1; }
  echo "ok  $2 $3 -> $codigo"
}
antes="$(docker inspect -f '{{.State.StartedAt}}' "$alvo")"
confere 200 GET /containers/json
confere 200 GET "/v1.44/containers/$alvo/json"
confere 204 POST "/v1.44/containers/$alvo/restart?t=1"
[ "$antes" != "$(docker inspect -f '{{.State.StartedAt}}' "$alvo")" ] || { echo "FALHOU: não reiniciou" >&2; exit 1; }
for par in "POST /containers/create" "POST /containers/$alvo/exec" "POST /containers/$alvo/stop" \
  "DELETE /containers/$alvo" "GET /containers/$alvo/logs?stdout=1" "GET /images/json" "GET /info" \
  "POST /containers/$alvo/../create/restart"; do
  confere 403 "${par%% *}" "${par#* }"
done
