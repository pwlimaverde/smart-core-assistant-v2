"""Logs e estado dos ganchos com modo 600 e aviso de limite sem duplicata (08/12).

A auditoria de 08/12 achou `decisoes.jsonl`, `guardrails.jsonl`, `execucao/log.jsonl`
e o estado da continuidade com 644 (citam pedidos e comandos do dono), e o mesmo
aviso de limite (sessão, reset) gravado duas vezes no mesmo segundo. Tudo em
diretório temporário; sem rede.
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import continuidade as c  # noqa: E402
import execucao as e  # noqa: E402
import roteador as r  # noqa: E402

POSIX = os.name != "nt"


def modo(caminho: Path) -> int:
    return caminho.stat().st_mode & 0o777


class _Temporario(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.base = Path(self._dir.name)
        self._patches = [
            mock.patch.object(c, "DIR_ESTADO", self.base),
            mock.patch.object(c, "ARQ_ESTADO", self.base / "estado.json"),
            mock.patch.object(c, "ARQ_LOG", self.base / "log.jsonl"),
            mock.patch.object(c, "ARQ_STATUS", self.base / "status.txt"),
            mock.patch.object(c, "ARQ_CONFIG_LOCAL", self.base / "config.json"),
            mock.patch.object(c, "TRAVA_ESTADO", self.base / "estado.lock"),
            mock.patch.object(r, "DIR_ESTADO", self.base),
            mock.patch.object(r, "ARQ_LOG", self.base / "decisoes.jsonl"),
            mock.patch.object(e, "DIR_EXECUCAO", self.base / "execucao"),
        ]
        for p in self._patches:
            p.start()

    def tearDown(self):
        for p in reversed(self._patches):
            p.stop()
        self._dir.cleanup()


@unittest.skipUnless(POSIX, "modo POSIX")
class ModoSeiscentos(_Temporario):
    def test_decisoes_do_roteador(self):
        r.registrar({}, {"skill": "x"})
        self.assertEqual(modo(r.ARQ_LOG), 0o600)

    def test_arquivo_antigo_com_644_e_corrigido(self):
        r.ARQ_LOG.write_text("", encoding="utf-8")
        r.ARQ_LOG.chmod(0o644)
        r.registrar({}, {"skill": "x"})
        self.assertEqual(modo(r.ARQ_LOG), 0o600)

    def test_log_da_execucao(self):
        e.registrar_log("teste", "slug")
        self.assertEqual(modo(e.DIR_EXECUCAO / "log.jsonl"), 0o600)

    def test_estado_e_log_da_continuidade(self):
        with c.estado_travado() as estado:
            c.avisar(estado, c.carregar_config(), None, "teste", externo=False)
        self.assertEqual(modo(c.ARQ_ESTADO), 0o600)
        self.assertEqual(modo(c.ARQ_LOG), 0o600)


class AvisoDeLimiteSemDuplicata(_Temporario):
    def _limite(self, quando: datetime, texto: str = "rate limit; resets 3:20am") -> list[dict]:
        with mock.patch.object(c, "agora", return_value=quando), \
                mock.patch.object(c, "reset_do_transcript", return_value=(None, None)), \
                mock.patch.object(c, "notificar"):
            with c.estado_travado() as estado:
                s = estado["sessoes"].setdefault("df41", c.nova_sessao("df41"))
                c.registrar_limite(estado, s, c.carregar_config(), "rate_limit", texto)
        return json.loads(c.ARQ_ESTADO.read_text(encoding="utf-8"))["avisos"]

    def test_mesmo_reset_no_mesmo_segundo_avisa_uma_vez(self):
        t0 = datetime(2026, 12, 7, 0, 14, 46, tzinfo=timezone.utc)
        self._limite(t0)
        avisos = self._limite(t0 + timedelta(seconds=1))
        self.assertEqual(len(avisos), 1)

    def test_depois_da_janela_avisa_de_novo(self):
        t0 = datetime(2026, 12, 7, 0, 14, 46, tzinfo=timezone.utc)
        self._limite(t0)
        avisos = self._limite(t0 + timedelta(seconds=c.JANELA_DEDUP_AVISO_S + 1))
        self.assertEqual(len(avisos), 2)

    def test_reset_diferente_avisa_de_novo(self):
        t0 = datetime(2026, 12, 7, 0, 14, 46, tzinfo=timezone.utc)
        self._limite(t0, "rate limit; resets 3:20am")
        avisos = self._limite(t0 + timedelta(seconds=5), "rate limit; resets 5:40am")
        self.assertEqual(len(avisos), 2)


if __name__ == "__main__":
    unittest.main()
