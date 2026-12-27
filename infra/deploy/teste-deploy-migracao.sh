#!/usr/bin/env bash
# Teste do deploy.sh e do rollback.sh diante de migração: sem Docker e sem banco.
# Um `docker` falso registra o que subiu e devolve as migrações "aplicadas"; o
# smoke é trocado por um que reprova a versão pedida.
# Uso: bash infra/deploy/teste-deploy-migracao.sh   (código 0 = tudo passou)
set -euo pipefail
AQUI="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
falhas=0
mkdir -p "$TMP/bin" "$TMP/scripts"
cp "$AQUI"/{lib,deploy,rollback}.sh "$AQUI"/required-keys.* "$TMP/scripts/"

cat > "$TMP/scripts/smoke.sh" <<'EOF'
#!/usr/bin/env bash
[ "$2" != "$SMOKE_REPROVA" ]
EOF
cat > "$TMP/bin/docker" <<'EOF'
#!/usr/bin/env bash
# Só o que o deploy usa; o resto responde vazio com sucesso.
bundle=""
for ((i = 1; i <= $#; i++)); do
  if [ "${!i}" = --project-directory ]; then j=$((i + 1)); bundle="$(basename "${!j}")"; fi
done
case " $* " in
  *" psql "*) [ "$BANCO" != fora ] || exit 1; cat "$BANCO" ;;
  *" pg_dump "*) printf PGDMP; head -c 2000 /dev/zero | tr '\0' x ;;
  *" up -d "*) echo "$bundle" >> "$SUBIU" ;;
  *" ps -q "*) echo abc123 ;;
esac
EOF
chmod +x "$TMP/scripts/"*.sh "$TMP/bin/docker"

# Ambiente novo: v0.1.0 em uso (migrações 1 e 2); v0.2.0 traz a 3; v0.1.1 não traz.
prepara() {
  rm -rf "$TMP/raiz"; mkdir -p "$TMP/raiz/dev/env" "$TMP/raiz/dev/releases"
  local r="$TMP/raiz/dev/releases" v
  grep -vE '^#' "$AQUI/required-keys.dev" | sed 's/$/=exemplo/' > "$TMP/raiz/dev/env/dev.env"
  for v in v0.1.0 v0.1.1 v0.2.0; do
    mkdir -p "$r/$v"; : > "$r/$v/dev.vars"; : > "$r/$v/images.env"
    printf '0001_a.sql\n0002_b.sql\n' > "$r/$v/MIGRATIONS"
  done
  echo 0003_c.sql >> "$r/v0.2.0/MIGRATIONS"
  ln -s v0.1.0 "$r/current"
  : > "$TMP/subiu"
}

# roda <banco> <versão que o smoke reprova> <script> <args...>
roda() {
  local banco="$1" reprova="$2" script="$3"; shift 3
  codigo=0
  env PATH="$TMP/bin:$PATH" SMARTCORE_RAIZ="$TMP/raiz" SUBIU="$TMP/subiu" BANCO="$banco" \
    SMOKE_REPROVA="$reprova" bash "$TMP/scripts/$script" "$@" > "$TMP/log" 2>&1 || codigo=$?
}

confere() {
  local desc="$1"; shift
  if "$@"; then echo "ok     $desc"; else
    echo "FALHA  $desc (código $codigo; subiu: $(tr '\n' ' ' < "$TMP/subiu"))"
    sed 's/^/       /' "$TMP/log"; falhas=$((falhas + 1))
  fi
}
subiu() { [ "$(tr '\n' ' ' < "$TMP/subiu")" = "$1" ]; }
no_log() { grep -qE -e "$1" "$TMP/log"; }
em_uso() { [ "$(readlink "$TMP/raiz/dev/releases/current")" = "$1" ]; }
status() { tail -n1 "$TMP/raiz/dev/deploys.log" | grep -q "$1"; }

printf '1\n2\n' > "$TMP/antes"; printf '1\n2\n3\n' > "$TMP/migrado"

prepara; roda "$TMP/migrado" nenhuma deploy.sh dev v0.2.0
confere "smoke verde com migração: vira current" em_uso v0.2.0
confere "  e termina com sucesso" test "$codigo" = 0

prepara; roda "$TMP/antes" v0.1.1 deploy.sh dev v0.1.1
confere "smoke reprovado sem migração: volta para a anterior" subiu "v0.1.1 v0.1.0 "
confere "  com marcador de rollback ok" status "event=rollback-automatico .*status=ok"
confere "  e falha o job" test "$codigo" != 0

prepara; roda "$TMP/migrado" v0.2.0 deploy.sh dev v0.2.0
confere "smoke reprovado com migração aplicada: não sobe a anterior" subiu "v0.2.0 "
confere "  lista a migração" no_log '- 0003_c.sql'
confere "  aponta o dump deste deploy" no_log 'Dump: .*/pre-deploy-v0.2.0-.*\.dump'
confere "  com marcador recusado" status "status=recusado-migracao"
confere "  mantém o current" em_uso v0.1.0
confere "  e falha o job" test "$codigo" != 0

roda "$TMP/migrado" nenhuma rollback.sh dev v0.1.0
confere "rollback depois disso para no portão, mesmo com o alvo em current" no_log 'rollback recusado'
confere "  sem subir nada" subiu "v0.2.0 "

prepara; roda "$TMP/antes" v0.2.0 deploy.sh dev v0.2.0
confere "falha antes de migrar (banco intacto): volta para a anterior" subiu "v0.2.0 v0.1.0 "

prepara; roda fora v0.2.0 deploy.sh dev v0.2.0
confere "banco sem resposta e release com migração: não sobe a anterior" subiu "v0.2.0 "

prepara; roda fora v0.1.1 deploy.sh dev v0.1.1
confere "banco sem resposta e release sem migração: volta" subiu "v0.1.1 v0.1.0 "

[ "$falhas" = 0 ] || { echo "$falhas falha(s)"; exit 1; }
echo "deploy e migração: tudo passou"
