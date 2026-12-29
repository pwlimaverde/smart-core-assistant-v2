#!/bin/sh
# Teste dos alertas (CI), com as imagens do compose:
#   1. toda expressão das regras é PromQL válida;
#   2. os alertas da IA disparam na primeira falha e não disparam sem falha;
#   3. o Grafana sobe com o provisionamento e guarda todas as regras.
#   uso: sh infra/deploy/teste-alertas.sh   (na raiz do repositório; pede python3-yaml)
set -eu

imagem() { sed -n "s/^ *image: *\($1:.*\)\$/\1/p" docker/observability/compose.yml; }
prometheus="$(imagem 'prom\/prometheus')"
grafana="$(imagem 'grafana\/grafana')"
[ -n "$prometheus" ] && [ -n "$grafana" ] || { echo "imagens não encontradas no compose" >&2; exit 1; }

dir="$(mktemp -d)"
nome="teste-alertas-$$"
trap 'docker rm -f "$nome" >/dev/null 2>&1 || true; rm -rf "$dir"' EXIT
chmod 755 "$dir"

python3 - "$dir" <<'PY'
import json, sys, yaml

destino = sys.argv[1]
with open("docker/observability/provisioning/alerting/rules.yml", encoding="utf-8") as f:
    grupos = yaml.safe_load(f)["groups"]
regras = []
for grupo in grupos:
    for regra in grupo["rules"]:
        for consulta in regra["data"]:
            if consulta["datasourceUid"] == "prometheus":
                nome = "teste:" + regra["uid"].replace("-", "_")
                regras.append({"record": nome, "expr": consulta["model"]["expr"]})
with open(f"{destino}/regras.yml", "w", encoding="utf-8") as f:
    json.dump({"groups": [{"name": "alertas", "rules": regras}]}, f)

credito = 'smartcore_ia_provedor_falha_total{rpc="InterpretMedia",provedor="google_genai",motivo="%s"}'
midia = 'smartcore_midia_analise_total{tipo="image",resultado="%s"}'


def caso(series, espera):
    return {
        "interval": "1m",
        "input_series": [{"series": s, "values": v} for s, v in series],
        "promql_expr_test": [
            {"expr": e, "eval_time": t, "exp_samples": a} for e, t, a in espera
        ],
    }


amostra = {
    "labels": 'teste:ia_provedor_sem_credito_ou_credencial{provedor="google_genai",motivo="sem_credito"}',
    "value": 1,
}
sem_credito = "teste:ia_provedor_sem_credito_ou_credencial"
analise = "teste:midia_analise_falhando"
testes = [
    # Primeira recusa da história: a série nasce valendo 1.
    caso([(credito % "sem_credito", "_x20 1x40")], [
        (sem_credito, "22m", [amostra]),
        # 15 minutos depois, sem recusa nova, o valor volta a zero.
        (sem_credito + " > 0", "35m", []),
    ]),
    # Cota por minuto não é falta de crédito.
    caso([(credito % "cota", "0+1x30")], [(sem_credito, "20m", [])]),
    caso([(midia % "falhou", "_x20 1 2 3 3x40")], [
        (analise + " > 2", "24m", [{"labels": analise, "value": 3}]),
        (analise + " > 2", "60m", []),
    ]),
    caso([(midia % "sem_fala", "0+1x40")], [(analise, "30m", [])]),
]
with open(f"{destino}/testes.yml", "w", encoding="utf-8") as f:
    json.dump({"rule_files": ["regras.yml"], "evaluation_interval": "1m", "tests": testes}, f)
with open(f"{destino}/total", "w", encoding="utf-8") as f:
    f.write(str(sum(len(g["rules"]) for g in grupos)))
PY
chmod 644 "$dir"/*

promtool() { docker run --rm --network none -v "$dir":/t:ro -w /t --entrypoint promtool "$prometheus" "$@"; }
promtool check rules regras.yml
promtool test rules testes.yml
echo "ok  expressões"

# O Grafana recusa subir quando uma regra provisionada é inválida. Credenciais de
# exemplo: nada sai do container.
docker run -d --name "$nome" -p 127.0.0.1:13000:3000 \
  -e SMARTCORE_ALERTA_EMAIL=alerta@example.com -e GF_SECURITY_ADMIN_PASSWORD=exemplo \
  -e GF_ANALYTICS_REPORTING_ENABLED=false -e GF_ANALYTICS_CHECK_FOR_UPDATES=false \
  -v "$PWD/docker/observability/provisioning":/etc/grafana/provisioning:ro "$grafana" >/dev/null
url=http://admin:exemplo@127.0.0.1:13000
i=0
until curl -fsS "$url/api/v1/provisioning/alert-rules" -o "$dir/grafana.json" 2>/dev/null; do
  i=$((i + 1))
  if [ "$i" -ge 60 ]; then
    echo "FALHOU: o Grafana não subiu com o provisionamento" >&2
    docker logs "$nome" 2>&1 | grep -iE 'error|provision' | tail -20 >&2
    exit 1
  fi
  sleep 2
done
python3 - "$dir" <<'PY'
import json, sys

destino = sys.argv[1]
with open(f"{destino}/grafana.json", encoding="utf-8") as f:
    regras = {r["uid"]: r for r in json.load(f)}
with open(f"{destino}/total", encoding="utf-8") as f:
    total = int(f.read())
if len(regras) != total:
    sys.exit(f"FALHOU: {len(regras)} regras no Grafana, {total} no arquivo")
resumo = regras["ia-provedor-sem-credito-ou-credencial"]["annotations"]["resumo"]
if "{{ $labels.provedor }}" not in resumo:
    sys.exit(f"FALHOU: rótulo perdido no resumo do alerta: {resumo}")
PY
echo "ok  provisionamento do Grafana"
