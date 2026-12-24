"""Dove stanno impostazioni e suoni."""
import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STATIC = ROOT / "static"
WINDOWS = sys.platform == "win32"


def _dirs() -> tuple[Path, Path]:
    if (ROOT / "run.sh").exists():  # avviato dai sorgenti: tutto nella cartella del progetto
        return ROOT, ROOT
    if WINDOWS:
        base = Path(os.environ.get("APPDATA", Path.home())) / "PalMix"
        return base, base
    config = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    data = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
    return config / "palmix", data / "palmix"


_config, _data = _dirs()
CONFIG = Path(os.environ.get("PALMIX_CONFIG", _config / "config.json"))
SOUNDS = Path(os.environ.get("PALMIX_SOUNDS", _data / "sounds")).expanduser()
DENOISE_LIB = ROOT / "lib" / ("deep_filter.dll" if WINDOWS else "libdeep_filter.so")
