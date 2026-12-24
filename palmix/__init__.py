"""Versione e scelta del codice da eseguire: quello installato o un aggiornamento scaricato.

Gli aggiornamenti contengono solo il codice di PalMix e stanno nella cartella dell'utente, così
funzionano con ogni pacchetto (anche flatpak e deb, che non si possono modificare). Questo file
invece è sempre quello installato: i nomi senza trattino basso servono anche al codice delle
versioni successive, quindi non vanno tolti né cambiati di significato.
"""
import os
import re
import sys
from pathlib import Path

__version__ = "1.8.0"
# Da aumentare quando cambiano Python, requirements.txt, lib/ o ciò che si chiede al sistema:
# chi ha un pacchetto con un numero diverso deve scaricare quello completo.
RUNTIME = 1

BASE = Path(__file__).resolve().parent.parent  # dove è installato: librerie e icona sono qui
WINDOWS = sys.platform == "win32"
FROM_SOURCE = (BASE / "run.sh").exists()


def _dirs() -> tuple[Path, Path]:
    if FROM_SOURCE:  # tutto nella cartella del progetto
        return BASE, BASE
    if WINDOWS:
        base = Path(os.environ.get("APPDATA", Path.home())) / "PalMix"
        return base, base
    config = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    data = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
    return config / "palmix", data / "palmix"


CONFIG_DIR, DATA_DIR = _dirs()
if "PALMIX_CONFIG" in os.environ:  # copia di prova: anche i suoi aggiornamenti stanno a parte
    UPDATES = Path(os.environ["PALMIX_CONFIG"]).parent / "updates"
else:
    UPDATES = DATA_DIR / "updates"


def version_of(text: str) -> tuple[int, ...] | None:
    m = re.fullmatch(r"v?(\d+)\.(\d+)\.(\d+)", text)
    return m and tuple(map(int, m.groups()))


def _find_update() -> Path | None:
    """L'aggiornamento più recente adatto a questo pacchetto. Uno che per due volte non è
    arrivato a mostrare la finestra si salta: PalMix deve aprirsi comunque."""
    best = version_of(__version__), None
    for folder in UPDATES.iterdir():
        name, _, runtime = folder.name.partition("-r")
        version = version_of(name)
        if version and runtime == str(RUNTIME) and version > best[0] and (folder / "palmix/server.py").is_file():
            if tries(folder) < 2:
                best = version, folder
    return best[1]


def tries(folder: Path) -> int:
    try:
        return int((folder / "tries").read_text())
    except (OSError, ValueError):
        return 0


ACTIVE: Path | None = None  # cartella dell'aggiornamento in uso
if not FROM_SOURCE:
    try:
        if "PALMIX_ACTIVE" in os.environ:  # processo figlio (la finestra): stesso codice del padre
            ACTIVE = Path(os.environ["PALMIX_ACTIVE"]) if os.environ["PALMIX_ACTIVE"] else None
        elif ACTIVE := _find_update():
            (ACTIVE / "tries").write_text(str(tries(ACTIVE) + 1))  # updates.py lo azzera quando tutto è partito
    except OSError:
        ACTIVE = None
    os.environ["PALMIX_ACTIVE"] = str(ACTIVE or "")
if ACTIVE:
    __version__ = ACTIVE.name.partition("-r")[0]
    __path__.insert(0, str(ACTIVE / "palmix"))  # da qui in poi i moduli si caricano dall'aggiornamento
