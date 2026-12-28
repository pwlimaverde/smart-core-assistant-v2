#!/usr/bin/env bash
# Teste do releases-feed.sh contra um releases_server falso (python, 127.0.0.1).
# Uso: bash infra/ci/teste-releases-feed.sh   (código 0 = tudo passou)
set -euo pipefail
SCRIPT="$(cd "$(dirname "$0")" && pwd)/releases-feed.sh"
TMP="$(mktemp -d)"
trap 'kill "${srv:-0}" 2>/dev/null || true; rm -rf "$TMP"' EXIT
falhas=0

# Mesma ordem do servidor real: token primeiro (401), formulário depois (400).
cat > "$TMP/servidor.py" <<'EOF'
import http.server, json, os, sys
from hashlib import sha256
base = sys.argv[1]
estado = {"feed": [], "inst": []}
def modo(): return open(os.path.join(base, "modo")).read().strip()
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def responde(self, codigo, corpo=b"ok"):
        self.send_response(codigo); self.send_header("Content-Length", str(len(corpo)))
        self.end_headers(); self.wfile.write(corpo)
    def do_GET(self):
        if self.path == "/health": return self.responde(503 if modo() == "fora" else 200)
        if self.path.startswith("/feed/"):
            return self.responde(200, json.dumps({"Assets": estado["feed"]}).encode())
        self.responde(200, json.dumps({"installers": estado["inst"]}).encode())
    def do_POST(self):
        corpo = self.rfile.read(int(self.headers["Content-Length"]))
        if self.headers.get("Authorization") != "Bearer certo": return self.responde(401)
        if b"beta-Setup.exe" not in corpo: return self.responde(400)
        if modo() == "cai-uma" and not estado.get("caiu"):
            estado["caiu"] = True; return self.responde(502)
        if modo() != "engole":
            estado["feed"] = [{"Version": "0.2.0-beta.2", "Type": "Full"}]
            estado["inst"] = [{"version": "0.2.0-beta.2", "sha256": sha256(b"MZ").hexdigest()}]
        self.responde(200)
s = http.server.HTTPServer(("127.0.0.1", 0), H)
open(os.path.join(base, "porta"), "w").write(str(s.server_port))
s.serve_forever()
EOF
mkdir "$TMP/rel"
printf MZ > "$TMP/rel/App-beta-Setup.exe"; echo x > "$TMP/rel/App-beta-Setup.exe.sha256"
echo pacote > "$TMP/rel/App-0.2.0-beta.2-beta-full.nupkg"
echo '{"Assets":[{"Version":"0.2.0-beta.2","Type":"Full","NotesMarkdown":"notas"}]}' > "$TMP/rel/releases.beta.json"

# caso <descrição> <0|1> <regex> <modo> <token> <args...>  (servidor novo por caso)
caso() {
  local desc="$1" quer="$2" padrao="$3" codigo=0; echo "$4" > "$TMP/modo"; local token="$5"; shift 5
  rm -f "$TMP/porta"; python3 "$TMP/servidor.py" "$TMP" & srv=$!
  for _ in $(seq 50); do [ -s "$TMP/porta" ] && break; sleep 0.1; done
  ESPERA=0 UPLOAD_TOKEN="$token" RELEASES_URL="http://127.0.0.1:$(cat "$TMP/porta")" \
    bash "$SCRIPT" "$@" > "$TMP/log" 2>&1 || codigo=1
  kill "$srv"; wait "$srv" 2>/dev/null || true
  if [ "$codigo" = "$quer" ] && grep -qE -e "$padrao" "$TMP/log" && ! grep -q -e certo "$TMP/log"; then
    echo "ok     $desc"
  else
    echo "FALHA  $desc (código $codigo)"; sed 's/^/       /' "$TMP/log"; falhas=$((falhas + 1))
  fi
}

caso "sem token: falha"                       1 'token de upload ausente' ok ''      confere
caso "token errado: falha"                    1 'recusou o token'         ok errado  confere
caso "servidor fora: falha"                   1 'não respondeu 200'       fora certo confere
caso "token aceito: passa"                    0 'token aceito'            ok certo   confere
caso "publica e confere o feed: passa"        0 'publicada no canal beta' ok certo   publica beta 0.2.0-beta.2 "$TMP/rel"
caso "servidor cai uma vez: repete e passa"   0 'publicada no canal beta' cai-uma certo publica beta 0.2.0-beta.2 "$TMP/rel"
caso "upload aceito sem entrar no feed: falha" 1 'não está no feed'       engole certo publica beta 0.2.0-beta.2 "$TMP/rel"
caso "publicar sem token: falha"              1 'token de upload ausente' ok ''      publica beta 0.2.0-beta.2 "$TMP/rel"
caso "publicar com token errado: falha"       1 'upload recusado \(401\)' ok errado  publica beta 0.2.0-beta.2 "$TMP/rel"

[ "$falhas" = 0 ] || { echo "$falhas falha(s)"; exit 1; }
echo "releases-feed: tudo passou"
