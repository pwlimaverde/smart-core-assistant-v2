#!/usr/bin/env bash
# =============================================================================
# Apaga do cache do GitHub Actions o que ninguém mais lê.
#
#   [SIMULA=sim] GH_TOKEN=... GITHUB_REPOSITORY=dono/repo limpa-cache.sh
#
# O teto é de 10 GB por repositório e cada branch grava ~1,2 GB de cache do Rust
# que só ela lê (o GitHub não compartilha cache entre branches, exceto o da
# padrão). Passado o teto, o GitHub descarta por uso e derruba o cache bom junto.
# Sai:
#   1. todo cache de branch já mesclada na `dev`, ou que não existe mais, e de PR
#      fechado;
#   2. na `dev` e na `main`, as gerações antigas do mesmo cache do Rust (a chave
#      muda a cada Cargo.lock): fica só a mais recente de cada job.
# Cache de tag e de imagem (buildkit) não é tocado. Falha ao apagar só avisa:
# cache é conveniência e não pode reprovar o CI.
# =============================================================================
set -euo pipefail
REPO="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY ausente}"

apagados=0
apaga() {
  if [ "${SIMULA:-nao}" = sim ]; then echo "apagaria: $2"; return; fi
  if gh api -X DELETE "repos/$REPO/actions/caches/$1" --silent; then
    apagados=$((apagados + 1)); echo "apagado: $2"
  else
    echo "::warning::não apagou o cache $2"
  fi
}

# Situação de cada ref, consultada uma vez só: "manter" ou "apagar".
declare -A situacao
decide() {
  local ref="$1" ramo estado
  case "$ref" in
    refs/heads/main|refs/heads/dev) echo manter ;;
    refs/heads/*)
      ramo="${ref#refs/heads/}"
      if ! git rev-parse -q --verify "refs/remotes/origin/$ramo" >/dev/null; then echo apagar
      elif git merge-base --is-ancestor "origin/$ramo" origin/dev; then echo apagar
      else echo manter; fi ;;
    refs/pull/*/merge)
      ramo="${ref#refs/pull/}"
      estado=$(gh api "repos/$REPO/pulls/${ramo%/merge}" --jq .state 2>/dev/null || echo desconhecido)
      if [ "$estado" = closed ]; then echo apagar; else echo manter; fi ;;
    *) echo manter ;;
  esac
}

lista=$(gh api --paginate "repos/$REPO/actions/caches?per_page=100&sort=created_at&direction=desc" \
  --jq '.actions_caches[] | [.id, .ref, .key] | @tsv')

declare -A visto
while IFS=$'\t' read -r id ref chave; do
  [ -n "$id" ] || continue
  if [ -z "${situacao[$ref]:-}" ]; then situacao[$ref]=$(decide "$ref"); fi
  if [ "${situacao[$ref]}" = apagar ]; then apaga "$id" "$ref $chave"; continue; fi
  # v0-rust-<job>-Linux-x64-<ambiente>-<lock>: a família é o que vem antes dos
  # dois hashes. A lista vem da mais nova para a mais velha.
  if [[ "$ref" =~ ^refs/heads/(dev|main)$ && "$chave" =~ ^(v0-rust-.*)-[0-9a-f]{8}-[0-9a-f]{8}$ ]]; then
    familia="$ref ${BASH_REMATCH[1]}"
    if [ -n "${visto[$familia]:-}" ]; then apaga "$id" "$ref $chave"; else visto[$familia]=1; fi
  fi
done <<< "$lista"
echo "caches apagados: $apagados"
gh api "repos/$REPO/actions/cache/usage" \
  --jq '"em uso: \(.active_caches_size_in_bytes / 1048576 | floor) MB em \(.active_caches_count) caches (a conta do GitHub atrasa alguns minutos)"'
