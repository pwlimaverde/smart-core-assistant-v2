"""Confere o ambiente que os motores de IA e o worker recebem do compose.

Uso: python3 infra/deploy/teste-ambiente-ia.py <saída de `docker compose config --format json`>

Os motores não usam `env_file`: uma variável esquecida desliga função em silêncio
(sem `TRANSCRIPTION_ENABLED`, nenhum áudio é transcrito), e uma a mais pode levar
segredo que eles não usam. A lista é fechada nos dois sentidos, e o que o código
lê é tirado do próprio código.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]

COMUNS = {
    "REDIS_URL",
    "GRPC_HOST",
    "GRPC_PORT",
    "GRPC_MAX_WORKERS",
    "GRPC_GRACE_SECONDS",
    "TRANSCRIPTION_ENABLED",
    "OTEL_EXPORTER_OTLP_ENDPOINT",
    "OTEL_SERVICE_NAMESPACE",
    "SMARTCORE_ENV",
    "LOG_LEVEL",
    "SMARTCORE_LOG_FORMAT",
}
ESPERADO = {
    "ia_engine": COMUNS,
    "ia_engine_jev": COMUNS | {"JEV_REQ_POR_MINUTO", "TYPESAFE_API_KEY"},
}
DO_MCP = ("MCP_OAUTH_PRIVATE_KEY_PEM", "MCP_OAUTH_PUBLIC_KEY_PEM", "MCP_SERVICE_SECRET")


def lidas_pelo_codigo(motor: str) -> set[str]:
    """Campos de `Settings` e nomes passados a `os.getenv`/`os.environ`."""
    fonte = RAIZ / motor / "src" / motor
    nomes = {
        campo.upper()
        for campo in re.findall(
            r"^    ([a-z][a-z0-9_]*): ", (fonte / "settings.py").read_text(), re.M
        )
    }
    for arquivo in fonte.rglob("*.py"):
        nomes.update(
            re.findall(
                r"os\.(?:getenv\(|environ(?:\.get\(|\[))\s*[\"']([A-Z0-9_]+)",
                arquivo.read_text(),
            )
        )
    return nomes


def main() -> int:
    servicos = json.loads(Path(sys.argv[1]).read_text())["services"]
    erros: list[str] = []
    for motor, esperado in ESPERADO.items():
        # Só nomes: o valor pode ser segredo.
        recebido = set(servicos[motor].get("environment") or {})
        if faltam := esperado - recebido:
            erros.append(f"{motor}: falta no compose {sorted(faltam)}")
        if sobram := recebido - esperado:
            erros.append(f"{motor}: a mais no compose {sorted(sobram)}")
        if novas := lidas_pelo_codigo(motor) - esperado:
            erros.append(f"{motor}: o código lê e ninguém entrega {sorted(novas)}")
    if servicos["ia_engine_jev"]["environment"].get("TYPESAFE_API_KEY"):
        erros.append("ia_engine_jev: TYPESAFE_API_KEY tem de ser vazia")
    worker = servicos["worker"].get("environment") or {}
    erros.extend(f"worker: {nome} não pode ter valor" for nome in DO_MCP if worker.get(nome))
    for erro in erros:
        print(f"::error::{erro}")
    if not erros:
        print("ok  ambiente dos motores de IA e do worker")
    return 1 if erros else 0


if __name__ == "__main__":
    sys.exit(main())
