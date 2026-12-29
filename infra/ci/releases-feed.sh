#!/usr/bin/env bash
# =============================================================================
# Publicação do instalador Windows no releases_server.
#
#   releases-feed.sh confere                      servidor no ar e token aceito
#   releases-feed.sh publica <canal> <versão> <pasta>   envia e confere o feed
#
# Ambiente: UPLOAD_TOKEN, RELEASES_URL. ESPERA (segundos entre tentativas) só
# muda no teste.
#
# Nada aqui "avisa e segue": sem publicar no feed o app instalado não se
# atualiza, e um run verde sem publicação esconde isso (win-v0.2.0-beta).
# =============================================================================
set -euo pipefail
erro() { echo "::error::$*" >&2; exit 1; }
: "${RELEASES_URL:?RELEASES_URL ausente}"
ESPERA="${ESPERA:-20}"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT

[ -n "${UPLOAD_TOKEN:-}" ] || erro "token de upload ausente neste canal — grave o secret RELEASES_UPLOAD_TOKEN"
# O cabeçalho vai por arquivo: na linha de comando o token apareceria no `ps`.
( umask 077; printf 'Authorization: Bearer %s\n' "$UPLOAD_TOKEN" > "$TMP/auth" )

# Código HTTP de uma requisição (000 = sem resposta); o corpo fica em $TMP/corpo.
http() { curl -sS -o "$TMP/corpo" -w '%{http_code}' "$@" 2>"$TMP/curl.err" || true; }

no_ar() {
  local i codigo=000
  for i in 1 2 3 4 5 6; do
    codigo=$(http --max-time 15 "$RELEASES_URL/health")
    [ "$codigo" = 200 ] && { echo "ok  $RELEASES_URL/health"; return; }
    echo "tentativa $i: /health respondeu ${codigo:-000}"
    [ "$i" = 6 ] || sleep "$ESPERA"
  done
  erro "$RELEASES_URL/health não respondeu 200 (último: ${codigo:-000})"
}

# O servidor confere o token ANTES do formulário: com um canal que não existe e
# sem arquivo, 400 quer dizer "token aceito, nada gravado" e 401, "recusado".
token_aceito() {
  local i codigo=000
  for i in 1 2 3; do
    codigo=$(http --max-time 30 -X POST -H "@$TMP/auth" -F channel=conferencia "$RELEASES_URL/upload")
    case "$codigo" in
      400) echo "ok  token aceito pelo releases_server"; return ;;
      401) erro "o releases_server recusou o token de upload (401) — secret e servidor divergem" ;;
    esac
    echo "tentativa $i: conferência do token respondeu ${codigo:-000}"
    [ "$i" = 3 ] || sleep "$((ESPERA * 4))"  # passa da janela de 5 envios/min
  done
  erro "não foi possível conferir o token (último: ${codigo:-000})"
}

publica() {
  local canal="$1" versao="$2" pasta="$3" indice setup sha i codigo=000 arq
  indice="$pasta/releases.$canal.json"
  [ -f "$indice" ] || erro "falta $indice"
  jq -r --arg v "$versao" 'first(.Assets[] | select(.Version == $v and .Type == "Full")) | .NotesMarkdown // ""' \
    "$indice" > "$TMP/notas.md"
  setup=$(find "$pasta" -maxdepth 1 -name '*Setup.exe')
  [ -f "$setup" ] || erro "esperava exatamente um *Setup.exe em $pasta"
  sha=$(sha256sum "$setup" | cut -d' ' -f1)

  # Só o que o servidor aceita: Setup.exe, .nupkg e os índices do canal.
  local campos=(-F "channel=$canal" -F "version=$versao" -F "notes=<$TMP/notas.md")
  while IFS= read -r arq; do campos+=(-F "file=@$arq;filename=$(basename "$arq")"); done \
    < <(find "$pasta" -maxdepth 1 -type f ! -name '*.sha256' | sort)

  # Repetir é seguro: o servidor troca a mesma versão, sem duplicar.
  for i in 1 2 3; do
    codigo=$(http --max-time 900 -X POST -H "@$TMP/auth" -H "X-Setup-Sha256: $sha" "${campos[@]}" "$RELEASES_URL/upload")
    case "$codigo" in
      200) break ;;
      400|401|403|413) erro "upload recusado ($codigo): $(head -c 300 "$TMP/corpo")" ;;
    esac
    echo "tentativa $i: upload respondeu ${codigo:-000} $(head -c 200 "$TMP/curl.err")"
    [ "$i" = 3 ] || sleep "$((ESPERA * 4))"
  done
  [ "$codigo" = 200 ] || erro "upload falhou em 3 tentativas (último: ${codigo:-000})"

  # A prova é o que o app lê, não a resposta do upload.
  for i in 1 2 3; do
    if [ "$(http --max-time 30 "$RELEASES_URL/feed/$canal/releases.$canal.json")" = 200 ] \
      && jq -e --arg v "$versao" 'any(.Assets[]; .Version == $v and .Type == "Full")' "$TMP/corpo" >/dev/null \
      && [ "$(http --max-time 30 "$RELEASES_URL/api/installers/$canal")" = 200 ] \
      && jq -e --arg v "$versao" --arg s "$sha" 'any(.installers[]; .version == $v and .sha256 == $s)' "$TMP/corpo" >/dev/null; then
      echo "ok  $versao publicada no canal $canal (feed e instalador conferidos, sha256 $sha)"; return
    fi
    echo "tentativa $i: a versão $versao ainda não aparece no canal $canal"
    [ "$i" = 3 ] || sleep "$ESPERA"
  done
  erro "upload aceito, mas a versão $versao não está no feed do canal $canal"
}

case "${1:-}" in
  confere) no_ar; token_aceito ;;
  publica) [ $# -eq 4 ] || erro "uso: releases-feed.sh publica <canal> <versão> <pasta>"
           publica "$2" "$3" "$4" ;;
  *) erro "uso: releases-feed.sh <confere|publica ...>" ;;
esac
