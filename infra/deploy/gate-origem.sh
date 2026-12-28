#!/usr/bin/env bash
# =============================================================================
# Portão de origem de uma release: a tag tem o formato certo e o commit já foi
# implantado na dev (tem beta) ou está na main (hotfix).
#
#   TAG=vX.Y.Z      SHA=<commit> gate-origem.sh estavel   (deploy-prod.yml)
#   TAG=vX.Y.Z-rc.N SHA=<commit> gate-origem.sh rc        (release-candidate.yml)
#
# Saídas em $GITHUB_OUTPUT: versao, final (X.Y.Z) e beta (vazia = hotfix).
# Exige clone com histórico completo. Testes: teste-gate-origem.sh.
# =============================================================================
set -euo pipefail
erro() { echo "::error::$*" >&2; exit 1; }

TIPO="${1:-}"
: "${TAG:?TAG ausente}" "${SHA:?SHA ausente}"
case "$TIPO" in
  estavel)
    [[ "$TAG" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)$ ]] || erro "tag '$TAG' não é X.Y.Z estável" ;;
  rc)
    [[ "$TAG" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)-rc\.[0-9]+$ ]] || erro "tag '$TAG' não é vX.Y.Z-rc.N" ;;
  *) erro "uso: gate-origem.sh <estavel|rc>" ;;
esac
final="${BASH_REMATCH[1]}"

git fetch --quiet --force --tags origin \
  '+refs/heads/main:refs/remotes/origin/main' '+refs/heads/dev:refs/remotes/origin/dev'
if [ "$TIPO" = rc ] && git rev-parse -q --verify "refs/tags/v$final" >/dev/null; then
  erro "v$final já foi lançada — RC de versão publicada não faz sentido"
fi

# Beta mais recente apontando para este commit (a que passou na dev).
beta=$(git tag --points-at "$SHA" -l 'v*-beta.*' | sort -V | tail -n1)
if [ -n "$beta" ] && git merge-base --is-ancestor "$SHA" origin/dev; then
  [ "${beta%%-beta.*}" = "v$final" ] || echo "::warning::beta $beta tem outra base que v$final (VERSION desatualizado?)"
  echo "ok  commit implantado na dev como $beta — backend será promovido, sem rebuild"
elif git merge-base --is-ancestor "$SHA" origin/main; then
  beta=""
  echo "ok  commit pertence à main (hotfix) — backend será construído"
else
  erro "$SHA não tem tag beta na dev nem está na main — release recusada"
fi

{
  echo "versao=${TAG#v}"
  echo "final=$final"
  echo "beta=${beta#v}"
} >> "${GITHUB_OUTPUT:-/dev/stdout}"
