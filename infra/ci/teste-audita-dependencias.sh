#!/usr/bin/env bash
# Teste das regras de exceção do audita-dependencias.sh, com um `cargo` falso.
# Uso: bash infra/ci/teste-audita-dependencias.sh   (código 0 = tudo passou)
set -euo pipefail
SCRIPT="$(cd "$(dirname "$0")" && pwd)/audita-dependencias.sh"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/bin"; falhas=0
# Acha sempre RUSTSEC-2026-0001: só passa se ela vier em --ignore.
printf '#!/bin/sh\necho "args: $*"\ncase " $* " in *" --ignore RUSTSEC-2026-0001 "*) exit 0 ;; esac\nexit 1\n' > "$TMP/bin/cargo"
chmod +x "$TMP/bin/cargo"

caso() { # <descrição> <0|1> <regex> <linha da lista>
  local codigo=0; printf '# comentário\n%s\n' "$4" > "$TMP/lista"
  PATH="$TMP/bin:$PATH" LISTA="$TMP/lista" HOJE=2026-12-27 bash "$SCRIPT" rust > "$TMP/log" 2>&1 || codigo=1
  if [ "$codigo" = "$2" ] && grep -qE -e "$3" "$TMP/log"; then echo "ok     $1"; else
    echo "FALHA  $1 (código $codigo)"; sed 's/^/       /' "$TMP/log"; falhas=$((falhas + 1)); fi
}
caso "aviso novo sem exceção: bloqueia"     1 'Rust vulnerável'   ''
caso "exceção válida: passa"                0 '--ignore RUSTSEC'  'rust | RUSTSEC-2026-0001 | 2027-01-26 | não é compilada'
caso "vale até o fim do último dia"         0 '--ignore RUSTSEC'  'rust | RUSTSEC-2026-0001 | 2026-12-27 | não é compilada'
caso "exceção vencida: bloqueia"            1 'venceu em'         'rust | RUSTSEC-2026-0001 | 2026-12-26 | não é compilada'
caso "prazo acima de 30 dias: bloqueia"     1 'acima de 30 dias'  'rust | RUSTSEC-2026-0001 | 2027-01-27 | não é compilada'
caso "sem prova: bloqueia"                  1 'malformada'        'rust | RUSTSEC-2026-0001 | 2027-01-20 |'
caso "exceção de outro ecossistema: bloqueia" 1 'Rust vulnerável' 'python | RUSTSEC-2026-0001 | 2027-01-20 | outra coisa'
[ "$falhas" = 0 ] || { echo "$falhas falha(s)"; exit 1; }
echo "audita-dependencias: tudo passou"
