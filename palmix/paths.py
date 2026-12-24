"""Dove stanno impostazioni e suoni."""
import os
from pathlib import Path

from . import BASE, CONFIG_DIR, DATA_DIR, WINDOWS

STATIC = Path(__file__).resolve().parent.parent / "static"  # segue l'aggiornamento in uso
CONFIG = Path(os.environ.get("PALMIX_CONFIG", CONFIG_DIR / "config.json"))
SOUNDS = Path(os.environ.get("PALMIX_SOUNDS", DATA_DIR / "sounds")).expanduser()
DENOISE_LIB = BASE / "lib" / ("deep_filter.dll" if WINDOWS else "libdeep_filter.so")
