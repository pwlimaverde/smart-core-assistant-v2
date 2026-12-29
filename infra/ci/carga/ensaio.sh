#!/usr/bin/env bash
# Ensaio de rajada e queda, só no CI (workflow carga.yml): sobe um data_postgres
# contra Postgres e Redis descartáveis, dispara 200 chamadas de uma vez e derruba
# as dependências no meio. Nada roda contra ambiente em uso.
set -euo pipefail
: "${BIN:?pasta dos binários}" "${PG:?container do postgres}" "${RD:?container do redis}"
sql() { docker exec -i "$PG" psql -v ON_ERROR_STOP=1 -U postgres -d smartcore_v2 -Atc "$1"; }
falha() { echo "::error::$1"; exit 1; }
SRV=""
sobe() { # conexões do pool
  [ -z "$SRV" ] || { kill "$SRV"; wait "$SRV" 2>/dev/null || true; }
  SMARTCORE_PG_POOL_MAX="$1" SMARTCORE_PG_POOL_MIN=1 "$BIN/data_postgres" >"$RUNNER_TEMP/servico.log" 2>&1 &
  SRV=$!
  for _ in $(seq 60); do
    if "$BIN/examples/carga" leitura 1 x ok >/dev/null 2>&1; then return; fi
    kill -0 "$SRV" 2>/dev/null || { tail -20 "$RUNNER_TEMP/servico.log"; falha "o serviço não subiu"; }
    sleep 1
  done
  falha "o serviço não respondeu em 60 s"
}
espera() { # descrição, consulta, valor
  for _ in $(seq 60); do [ "$(sql "$2" 2>/dev/null)" = "$3" ] && { echo "ok  $1"; return; }; sleep 1; done
  falha "$1: $(sql "$2")"
}
confirmadas() { sed -n 's/^confirmadas=//p' <<<"$1"; }

echo "== 1. rajada de 200 com o pool normal"
sobe 10
sql "with u as (insert into auth_user(username,email) values('ficticio','a@exemplo.test') returning id)
     insert into tenants_tenant(name,slug,api_key,owner_id) select 'Empresa','ficticio','chave',id from u" >/dev/null
"$BIN/examples/carga" leitura 200 x ok
"$BIN/examples/carga" escrita 200 CARGA_A ok
espera "200 gravações no banco" "select count(*) from settings_manager_coresettings where key like 'CARGA_A%'" 200

echo "== 2. saturação: 2 conexões, presas por 2 s no banco"
sobe 2
sql "begin; lock table settings_manager_coresettings in access exclusive mode; select pg_sleep(2); commit" >/dev/null &
TRAVA=$!
sleep 0.3
s=$("$BIN/examples/carga" escrita 200 CARGA_B) || { echo "$s"; falha "saturação sem resposta aceitável"; }
echo "$s"; wait "$TRAVA"
espera "toda gravação confirmada está no banco" \
  "select count(*) >= $(confirmadas "$s") from settings_manager_coresettings where key like 'CARGA_B%'" t

echo "== 3. queda do Redis: a fila de saída espera e nada se perde"
sobe 10
antes=$(docker exec "$RD" redis-cli xlen events:stream)
docker stop -t 1 "$RD" >/dev/null
sql "insert into outbox(tenant_id,event_type,payload) select (select id from tenants_tenant limit 1),'ensaio.carga','{}'::bytea from generate_series(1,200)" >/dev/null
"$BIN/examples/carga" leitura 200 x ok
sleep 3
[ "$(sql "select count(*) from outbox where event_type='ensaio.carga' and published_at is null")" -gt 0 ] ||
  falha "a fila foi marcada como entregue com o Redis parado"
docker start "$RD" >/dev/null
espera "200 eventos entregues depois da volta" \
  "select count(*) from outbox where event_type='ensaio.carga' and published_at is not null" 200
depois=$(docker exec "$RD" redis-cli xlen events:stream)
echo "stream: $antes -> $depois"
[ "$depois" -ge 200 ] || falha "o stream tem menos eventos que a fila"

echo "== 4. queda do banco no meio da rajada"
(sleep 0.05; docker stop -t 1 "$PG" >/dev/null) &
s=$("$BIN/examples/carga" escrita 200 CARGA_C) || { echo "$s"; falha "queda do banco sem resposta aceitável"; }
echo "$s"; wait $!
s2=$("$BIN/examples/carga" leitura 200 x) || { echo "$s2"; falha "com o banco fora, chamada sem erro repetível em 4 s"; }
echo "$s2"
docker start "$PG" >/dev/null
espera "toda gravação confirmada sobreviveu à queda" \
  "select count(*) >= $(confirmadas "$s") from settings_manager_coresettings where key like 'CARGA_C%'" t
for _ in $(seq 30); do "$BIN/examples/carga" leitura 1 x ok >/dev/null 2>&1 && break; sleep 1; done
"$BIN/examples/carga" leitura 200 x ok
kill -0 "$SRV" || falha "o serviço morreu durante o ensaio"
echo "ensaio completo"
