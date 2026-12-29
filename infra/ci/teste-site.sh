#!/usr/bin/env bash
# Teste do site público (CI): sobe pela configuração da produção e confere que
#   - a página e tudo o que ela carrega saem daqui, sem pedido a terceiros;
#   - a CSP da borda cobre o que a página usa (nada de script ou estilo embutido);
#   - os botões de entrar e criar conta continuam desligados.
#   uso: bash infra/ci/teste-site.sh   (na raiz do repositório)
set -euo pipefail
nome="teste-site-$$"
trap 'docker rm -f "$nome" >/dev/null 2>&1 || true' EXIT
imagem="$(sed -n 's/^ *image: *\(caddy:.*\)$/\1/p' docker/stack/prod.override.yml)"
docker run -d --name "$nome" -p 127.0.0.1:18085:80 --read-only --tmpfs /config --tmpfs /data \
  -v "$PWD/docker/site/publico:/srv:ro" -v "$PWD/docker/site/Caddyfile:/etc/caddy/Caddyfile:ro" "$imagem" >/dev/null
for _ in $(seq 30); do curl -fsS http://127.0.0.1:18085/ >/dev/null 2>&1 && break; sleep 1; done
python3 - <<'PY'
import re, sys, urllib.error, urllib.request
from html.parser import HTMLParser

BASE = "http://127.0.0.1:18085"
FORA = {"iframe": "https://www.youtube.com/", "a": "https://wa.me/"}
erros: list[str] = []


def baixa(caminho: str) -> str:
    try:
        with urllib.request.urlopen(BASE + caminho, timeout=10) as r:
            return r.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        erros.append(f"{caminho} respondeu {e.code}")
        return ""


class Pagina(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.recursos: list[str] = []
        self.links: list[tuple[dict, str]] = []
        self.aberto: dict | None = None
        self.texto = ""

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == "style" or "style" in a or any(k.startswith("on") for k in a):
            erros.append(f"estilo ou script embutido em <{tag}> (a CSP recusa)")
        if tag == "script" and "src" not in a:
            erros.append("<script> sem src (a CSP recusa)")
        for url in filter(None, (a.get("src"), a.get("href"))):
            if url.startswith(("http:", "https:", "//")):
                if not url.startswith(FORA.get(tag, "\0")):
                    erros.append(f"endereço externo em <{tag}>: {url}")
            elif tag != "a":
                self.recursos.append(url.split("?")[0])
        if tag == "a":
            self.aberto, self.texto = a, ""

    def handle_data(self, data):
        self.texto += data

    def handle_endtag(self, tag):
        if tag == "a" and self.aberto is not None:
            self.links.append((self.aberto, " ".join(self.texto.split())))
            self.aberto = None


p = Pagina()
p.feed(baixa("/"))
css = ""
for r in p.recursos:
    corpo = baixa(r)
    if r.endswith(".css"):
        css += corpo
for url in set(re.findall(r"url\(\s*['\"]?([^'\")]+)", css)):
    if url.startswith(("http:", "https:", "//")):
        erros.append(f"endereço externo no CSS: {url}")
    elif url.startswith("/"):
        baixa(url)

desligados = [t for a, t in p.links if "data-acesso-desativado" in a]
for a, texto in p.links:
    acesso = re.search(r"\b(entrar|login|acessar|criar conta|cadastr\w*|começar)\b", texto, re.I)
    if acesso and ("data-acesso-desativado" not in a or a.get("href") != "#"):
        erros.append(f"botão de acesso ligado: {texto!r} -> {a.get('href')}")
if len(desligados) < 6:
    erros.append(f"só {len(desligados)} botões desligados; eram 6")
if not re.search(r"\[data-acesso-desativado\]\s*\{[^}]*pointer-events:\s*none", css):
    erros.append("o estilo que desliga os botões sumiu")
if erros:
    sys.exit("FALHOU:\n  " + "\n  ".join(erros))
print(f"ok  {len(p.recursos)} recursos locais, {len(desligados)} botões desligados, nada externo")
PY
codigo="$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18085/nao-existe)"
[ "$codigo" = 404 ] || { echo "FALHOU: caminho inexistente devolveu $codigo" >&2; exit 1; }
echo "ok  404 de verdade"
