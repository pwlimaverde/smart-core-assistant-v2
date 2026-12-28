#!/usr/bin/env bash
# Falha se o workflow CI não concluiu com sucesso no commit.
#   GH_TOKEN=... GITHUB_REPOSITORY=dono/repo exige-ci-verde.sh <sha>
set -euo pipefail
SHA="${1:?uso: exige-ci-verde.sh <sha>}"
conclusao=$(gh api "repos/${GITHUB_REPOSITORY:?}/actions/workflows/ci.yml/runs?head_sha=$SHA&per_page=100" \
  --jq '[.workflow_runs[]] | sort_by(.run_started_at) | last | .conclusion // "ausente"')
if [ "$conclusao" != success ]; then
  echo "::error::CI em $SHA: $conclusao. Só publica com CI verde no commit da tag." >&2
  exit 1
fi
echo "ok  CI verde em $SHA"
