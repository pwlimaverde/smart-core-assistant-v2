#!/usr/bin/env bash
# Teste do gate-origem.sh num repositório descartável: sem rede, sem GitHub.
# Uso: bash infra/deploy/teste-gate-origem.sh   (código 0 = tudo passou)
set -euo pipefail
GATE="$(cd "$(dirname "$0")" && pwd)/gate-origem.sh"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null \
  GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
falhas=0

git init -q --bare "$TMP/origem.git"
git init -q -b main "$TMP/repo"; cd "$TMP/repo"
git remote add origin "$TMP/origem.git"
novo() { git commit -q --allow-empty -m "$1"; git rev-parse HEAD; }
base=$(novo base); git tag v0.1.0
hotfix=$(novo hotfix)
git checkout -q -b dev "$base"
com_beta=$(novo com-beta); git tag v0.2.0-beta.9; git tag v0.2.0-beta.10
sem_beta=$(novo sem-beta)
git checkout -q -b solta
solta=$(novo solta); git tag v0.9.0-beta.1
git push -q origin main dev solta --tags

# caso <descrição> <código> <saída esperada (regex)> <tipo> <tag> <sha>
caso() {
  local desc="$1" quer="$2" padrao="$3" codigo=0
  : > "$TMP/out"
  TAG="$5" SHA="$6" GITHUB_OUTPUT="$TMP/out" bash "$GATE" "$4" > "$TMP/log" 2>&1 || codigo=$?
  [ "$codigo" = 0 ] || codigo=1
  if [ "$codigo" = "$quer" ] && grep -qE -e "$padrao" "$TMP/log" "$TMP/out"; then
    echo "ok     $desc"
  else
    echo "FALHA  $desc (código $codigo)"; sed 's/^/       /' "$TMP/log" "$TMP/out"; falhas=$((falhas + 1))
  fi
}

caso "estável em commit com beta: promove a mais nova" 0 '^beta=0\.2\.0-beta\.10$' estavel v0.2.0 "$com_beta"
caso "estável na main sem beta (hotfix): constrói"      0 '^beta=$'                  estavel v0.1.1 "$hotfix"
caso "base da beta diferente só avisa"                  0 '::warning::beta'          estavel v0.3.0 "$com_beta"
caso "commit da dev sem beta: recusa"                   1 'não tem tag beta'         estavel v0.2.0 "$sem_beta"
caso "beta fora da dev e da main: recusa"               1 'não tem tag beta'         estavel v0.9.0 "$solta"
for tag in v0.2 v0.2.0-beta.1 v0.2.0-rc.1 0.2.0 v0.2.0.1 'v0.2.0;id'; do
  caso "formato inválido: $tag" 1 'não é X.Y.Z' estavel "$tag" "$com_beta"
done
caso "RC em commit com beta"        0 '^final=0\.2\.0$'  rc v0.2.0-rc.1 "$com_beta"
caso "RC de versão já lançada"      1 'já foi lançada'   rc v0.1.0-rc.1 "$com_beta"
caso "RC com tag estável: recusa"   1 'não é vX.Y.Z-rc'  rc v0.2.0 "$com_beta"
caso "RC sem beta: recusa"          1 'não tem tag beta' rc v0.2.0-rc.1 "$sem_beta"
caso "tipo desconhecido: recusa"    1 'uso:'             outro v0.2.0 "$com_beta"

[ "$falhas" = 0 ] || { echo "$falhas falha(s)"; exit 1; }
echo "gate-origem: tudo passou"
