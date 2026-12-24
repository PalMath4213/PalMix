"""Aggiornatore: cerca le nuove versioni su GitHub e scarica solo il codice di PalMix."""
import hashlib
import io
import json
import os
import re
import shutil
import tempfile
import threading
import time
import zipfile
from pathlib import Path
from urllib.request import Request, urlopen

from . import ACTIVE, FROM_SOURCE, RUNTIME, UPDATES, __version__, tries, version_of
from .i18n import t
from .online import TLS

SITE = "https://github.com/PalMath4213/PalMix/"
API = os.environ.get("PALMIX_UPDATE_API", "https://api.github.com/repos/PalMath4213/PalMix/releases/latest")
EVERY = 6 * 3600
MAX_BYTES = 30_000_000
FILE = re.compile(r"(palmix|static)/[\w.-]+|LICENSE")


def _get(url: str) -> bytes:
    with urlopen(Request(url, headers={"User-Agent": "PalMix"}), timeout=15, context=TLS) as r:
        data = r.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise ValueError(t("File troppo grande"))
    return data


class Updater:
    def __init__(self):
        self.lock = threading.Lock()
        self.asset: dict | None = None
        self.checked = 0.0
        self.state = {"enabled": not FROM_SOURCE, "version": "", "full": False, "url": SITE + "releases/latest",
                      "busy": False, "error": "", "latest": False}

    def tick(self):
        """Chiamata ogni secondo: controlla all'avvio e poi ogni sei ore, senza disturbare se manca internet."""
        if not FROM_SOURCE and (not self.checked or time.monotonic() - self.checked > EVERY):
            self.checked = time.monotonic()
            threading.Thread(target=self.check, args=(True,), daemon=True).start()

    def check(self, quiet: bool = False):
        with self.lock:
            self.state.update(error="", latest=False)
            try:
                release = json.loads(_get(API))
                version = version_of(release["tag_name"])
                if not version or version <= version_of(__version__):
                    self.state.update(version="", latest=True)
                    return
                name = ".".join(map(str, version))
                wanted = f"PalMix-{name}-update-r{RUNTIME}.zip"
                self.asset = next((a for a in release["assets"] if a["name"] == wanted), None)
                self.state.update(version=name, full=self.asset is None)
            except (OSError, ValueError, KeyError, TypeError) as e:
                print("aggiornamenti:", e, flush=True)
                if not quiet:
                    self.state["error"] = t("Non riesco a cercare aggiornamenti: controlla internet e riprova.")

    def install(self) -> bool:
        """Scarica, verifica e mette al suo posto la nuova versione: parte al prossimo avvio."""
        with self.lock:
            if not self.asset or not self.state["version"]:
                return False
            self.state.update(busy=True, error="")
            tmp = None
            try:
                data = _get(self.asset["browser_download_url"])
                if self.asset.get("digest") != "sha256:" + hashlib.sha256(data).hexdigest():
                    raise ValueError(t("il file scaricato è rovinato"))
                UPDATES.mkdir(parents=True, exist_ok=True)
                tmp = Path(tempfile.mkdtemp(prefix="tmp-", dir=UPDATES))
                with zipfile.ZipFile(io.BytesIO(data)) as z:
                    names = z.namelist()
                    if not {"palmix/server.py", "palmix/__main__.py", "static/index.html"} <= set(names) \
                            or not all(FILE.fullmatch(n) for n in names):
                        raise ValueError(t("il file scaricato è rovinato"))
                    z.extractall(tmp)
                target = UPDATES / f"{self.state['version']}-r{RUNTIME}"
                for old in UPDATES.iterdir():  # restano solo la versione in uso e quella nuova
                    if old not in (tmp, ACTIVE) and re.fullmatch(r"\d+\.\d+\.\d+-r\d+|tmp-\w+", old.name):
                        shutil.rmtree(old, ignore_errors=True)
                tmp.rename(target)
                return True
            except (OSError, ValueError, KeyError, zipfile.BadZipFile) as e:
                if tmp:
                    shutil.rmtree(tmp, ignore_errors=True)
                self.state["error"] = t("Aggiornamento non riuscito: {e}", e=e)
                return False
            finally:
                self.state["busy"] = False


def _set_tries(n: int):
    if ACTIVE:
        try:
            (ACTIVE / "tries").write_text(str(n))
        except OSError:
            pass


def works():
    """La finestra si è aperta e funziona: questo aggiornamento è buono."""
    _set_tries(0)


def not_counted():
    """Era solo un secondo avvio con PalMix già aperto."""
    if ACTIVE:
        _set_tries(max(0, tries(ACTIVE) - 1))
