"""Finestra dell'app: gira in un processo a parte, così l'audio non ne risente."""
import shutil
import subprocess
import sys
import time
from pathlib import Path

from .i18n import t
from .paths import WINDOWS

_process: subprocess.Popen | None = None
_closing = False


def _command(url: str) -> list[str]:
    if WINDOWS:
        return [sys.executable, "-s", "-m", "palmix.window_windows", url]
    # GTK e WebKit sono librerie di sistema: le usa il Python di sistema
    return ["/usr/bin/python3", "-I", str(Path(__file__).with_name("window_linux.py")), url]


def open_window(url: str) -> bool:
    """Mostra la finestra e aspetta che si chiuda. False se non si è potuta aprire."""
    global _process
    while True:
        opened = time.monotonic()
        try:
            # quando PalMix termina, la finestra vede chiudersi stdin e si chiude anche lei
            _process = subprocess.Popen(_command(url), stdin=subprocess.PIPE, start_new_session=not WINDOWS)
            code = _process.wait()
        except OSError:
            code = -1
        if code == 0 or _closing:
            return True
        if time.monotonic() - opened < 10:
            _show_error()
            return False
        # funzionava e si è bloccata: si riapre, intanto il microfono resta acceso
        print(t("La finestra si è chiusa per un errore: la riapro."), flush=True)


def _show_error():
    text = t("La finestra di PalMix non si può aprire. ") + (
        t("Installa WebView2 Runtime dal sito di Microsoft e riprova.") if WINDOWS
        else t("Installa WebKitGTK 6 (webkitgtk6.0, oppure gir1.2-webkit-6.0) e riprova."))
    print(text, file=sys.stderr, flush=True)
    if WINDOWS:
        import ctypes
        ctypes.windll.user32.MessageBoxW(None, text, "PalMix", 0x10)
        return
    for command in (["kdialog", "--title", "PalMix", "--error", text],
                    ["zenity", "--error", "--title=PalMix", "--text=" + text],
                    ["notify-send", "PalMix", text]):
        if shutil.which(command[0]):
            subprocess.run(command, check=False)
            return


def close_window():
    global _closing
    _closing = True
    if _process and _process.poll() is None:
        _process.terminate()
        try:
            _process.wait(5)  # riavviando, la finestra nuova non deve trovare quella vecchia
        except subprocess.TimeoutExpired:
            _process.kill()
