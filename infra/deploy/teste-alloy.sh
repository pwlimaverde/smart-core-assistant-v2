#!/bin/sh
# Teste da coleta do host (CI), com as imagens do compose e um Docker de verdade:
#   1. a configuração do alloy, do otel-collector e do Prometheus é válida;
#   2. nenhum telefone nem segredo de URL pré-assinada chega ao Loki;
#   3. os rótulos dos painéis e os marcadores de deploy chegam;
#   4. as métricas do host e dos containers que os alertas usam existem.
#   uso: sh infra/deploy/teste-alloy.sh   (na raiz do repositório)
set -eu

dir="$(mktemp -d)"; chmod 755 "$dir"
proj="teste-alloy-$$"
raiz="$PWD"
limpa() { docker compose -p "$proj" -f "$dir/compose.yml" down -v >/dev/null 2>&1 || true; rm -rf "$dir"; }
trap limpa EXIT
falha() {
  echo "FALHOU: $1" >&2
  docker compose -p "$proj" -f "$dir/compose.yml" logs --tail 25 alloy otel-collector docker-proxy >&2 || true
  exit 1
}

# O mesmo compose, só com os serviços da coleta e os caminhos do runner.
printf 'ts=%s event=deploy env=dev version=v9 status=ok\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" > "$dir/deploys.log"
python3 - "$dir" "$raiz" <<'PY'
import json, sys, yaml

destino, raiz = sys.argv[1:]
c = yaml.safe_load(open("docker/observability/compose.yml", encoding="utf-8"))
nomes = ("docker-proxy", "otel-collector", "loki", "prometheus", "alloy")
servicos = {n: c["services"][n] for n in nomes}
for s in servicos.values():
    s.pop("oom_score_adj", None)
    s.pop("mem_limit", None)
    s["networks"] = ["default"]
    s["volumes"] = [
        f"{destino}/deploys.log:" + v.split(":", 1)[1] if v.startswith("/opt/smartcore/")
        else v.replace("./", f"{raiz}/docker/observability/", 1) if v.startswith("./") else v
        for v in s.get("volumes", [])
    ]
servicos["loki"]["ports"] = ["127.0.0.1:13100:3100"]
servicos["prometheus"]["ports"] = ["127.0.0.1:19090:9090"]
# Valores fictícios, nas formas que o log pode ter.
linhas = [
    "evento de 5599900001234 para 100000000000001@lid",
    "GET https://r2.example/a?X-Amz-Credential=FICTICIA1%2F2027&X-Amz-Date=2027&X-Amz-Signature=FICTICIA2",
    '{"m":"https://r2.example/a?x-amz-security-token=FICTICIA3\\u0026x-amz-signature=FICTICIA4\\u0026x-id=GetObject"}',
    "https://proxy.example/?u=https%3A%2F%2Fr2%2Fa%3FX-Amz-Signature%3DFICTICIA5",
    "linha comum sem assinatura",
]
repete = "while :; do printf '%s\\n' \"$$@\"; sleep 2; done"
servicos["evolution"] = {"image": "busybox:1.37", "command": ["sh", "-c", repete, "sh", *linhas], "mem_limit": "32m"}
json.dump({"services": servicos, "volumes": {k: {} for k in ("alloy_data", "promtail_positions", "loki_data", "prometheus_data")}},
          open(f"{destino}/compose.yml", "w", encoding="utf-8"))
PY
docker compose -p "$proj" -f "$dir/compose.yml" up -d --quiet-pull || falha "a stack da coleta não subiu"

loki() { curl -fsS -G http://127.0.0.1:13100/loki/api/v1/query_range --data-urlencode "query=$1" --data-urlencode limit=200 2>/dev/null; }
prom() { curl -fsS -G http://127.0.0.1:19090/api/v1/query --data-urlencode "query=$1" 2>/dev/null; }
tenta() { # descrição, função, consulta, texto esperado
  i=0
  until "$2" "$3" | grep -q -- "$4"; do
    i=$((i + 1)); [ "$i" -lt 60 ] || falha "$1"
    sleep 3
  done
  echo "ok  $1"
}
tenta "log do container no Loki" loki "{job=\"containerlogs\",compose_project=\"$proj\",compose_service=\"evolution\",stream=\"stdout\"}" 'linha comum sem assinatura'
saida="$(loki "{compose_service=\"evolution\"}")"
if printf '%s' "$saida" | grep -qE 'FICTICIA|55999000|1000000000'; then falha "segredo ou telefone passou sem máscara"; fi
for esperado in 'evento de \*\*\*1234 para \*\*\*0001@lid' 'X-Amz-Credential=\*\*\*&X-Amz-Date=2027&X-Amz-Signature=\*\*\*' \
  'x-id=GetObject' 'Signature%3D\*\*\*'; do
  printf '%s' "$saida" | grep -q -- "$esperado" || falha "não achei '$esperado'"
done
echo "ok  máscaras"
tenta "marcador de deploy" loki '{job="deploy_markers",env="dev",event="deploy",status="ok"}' 'version=v9'
tenta "memória do host" prom 'node_memory_MemAvailable_bytes / node_memory_MemTotal_bytes' '"value":\['
tenta "disco raiz do host" prom 'node_filesystem_avail_bytes{mountpoint="/var/lib/alloy/data"}' '"value":\['
tenta "alvo do host de pé" prom 'up{job="host"} == 1' '"value":\['
tenta "memória por container, pelo nome" prom "container_memory_percent{container_name=\"$proj-evolution-1\"}" '"value":\['
if prom 'container_memory_percent' | grep -qE 'container_id|container_hostname'; then falha "rótulo que muda a cada deploy"; fi
# O proxy só lê: nenhuma escrita na API do Docker.
codigo="$(docker compose -p "$proj" -f "$dir/compose.yml" exec -T evolution \
  wget -q -O /dev/null --post-data= "http://docker-proxy:2375/containers/$proj-evolution-1/restart" 2>&1 || true)"
case "$codigo" in *403*) echo "ok  proxy recusa escrita" ;; *) falha "o proxy aceitou escrita: $codigo" ;; esac
