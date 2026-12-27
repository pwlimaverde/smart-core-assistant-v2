"""Duração de um áudio, para medir a transcrição, que é cobrada por segundo."""

from __future__ import annotations

_PAGINA_OGG = b"OggS"
_AMOSTRAS_POR_SEGUNDO_OPUS = 48_000
# Voz do WhatsApp em opus: cerca de 16 kbit/s.
_BYTES_POR_SEGUNDO = 2_000


def segundos_do_audio(audio: bytes) -> float:
    """Lê o relógio da última página do ogg/opus; em outro formato, estima."""
    pagina = audio.rfind(_PAGINA_OGG)
    amostras = int.from_bytes(audio[pagina + 6 : pagina + 14], "little")
    # -1 (tudo em 1) marca página sem relógio; além de um dia é arquivo quebrado.
    segundos = amostras / _AMOSTRAS_POR_SEGUNDO_OPUS
    if pagina >= 0 and b"OpusHead" in audio[:64] and 0 < segundos < 86_400:
        return segundos
    return len(audio) / _BYTES_POR_SEGUNDO
