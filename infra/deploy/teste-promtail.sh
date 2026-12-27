#!/bin/sh
# Teste do promtail (CI): a configuração carrega e nenhum segredo de URL
# pré-assinada passa para o Loki. Usa a imagem do compose, sem rede: `--dry-run`
# imprime a linha que seria enviada.
#   uso: sh infra/deploy/teste-promtail.sh   (na raiz do repositório)
set -eu

imagem="$(sed -n 's/^ *image: *\(grafana\/promtail:.*\)$/\1/p' docker/observability/compose.yml)"
[ -n "$imagem" ] || { echo "imagem do promtail não encontrada no compose" >&2; exit 1; }
config="$PWD/docker/observability/promtail-config.yml"

promtail() {
  docker run --rm -i --network none -v "$config":/etc/promtail/config.yml:ro "$imagem" \
    -config.file=/etc/promtail/config.yml "$@"
}

promtail -check-syntax
echo "ok  sintaxe"

# Valores fictícios. Formas que o log pode ter: URL simples, `&` escapado no
# JSON, minúsculas e URL embutida em outra (`%3D`).
# O `sleep` segura a entrada aberta: no fim dela o promtail sai, às vezes antes de
# imprimir o que leu.
saida="$({ cat; sleep 3; } <<'LINHAS' | promtail --stdin --dry-run
{"message":"GET https://r2.example/a.ogg?X-Amz-Credential=FICTICIA1%2F20270101&X-Amz-Date=20270101&X-Amz-Signature=FICTICIA2"}
{"message":"GET https://r2.example/a.ogg?x-amz-security-token=FICTICIA3\u0026x-amz-signature=FICTICIA4\u0026x-id=GetObject"}
https://proxy.example/?u=https%3A%2F%2Fr2.example%2Fa%3FX-Amz-Signature%3DFICTICIA5
linha comum sem assinatura
LINHAS
)"

if printf '%s\n' "$saida" | grep -q FICTICIA; then
  echo "FALHOU: assinatura passou sem máscara" >&2
  printf '%s\n' "$saida" >&2
  exit 1
fi
for esperado in 'X-Amz-Credential=\*\*\*&X-Amz-Date=20270101&X-Amz-Signature=\*\*\*' \
  'x-id=GetObject' 'Signature%3D\*\*\*' 'linha comum sem assinatura'; do
  printf '%s\n' "$saida" | grep -q -- "$esperado" || {
    echo "FALHOU: não achei '$esperado' na saída" >&2
    printf '%s\n' "$saida" >&2
    exit 1
  }
done
echo "ok  máscaras"
