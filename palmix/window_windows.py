"""Finestra di Windows con WebView2 (già presente in Windows 11 e nei Windows 10 aggiornati)."""
import ctypes
import json
import os
import sys
import threading
import urllib.request

from . import BASE
from .paths import CONFIG

TITLE = "PalMix"
URL, _, KEY = sys.argv[1].partition("/?k=")  # senza chiave: porta solo in primo piano la finestra già aperta
user32 = ctypes.windll.user32
user32.FindWindowW.restype = user32.LoadImageW.restype = ctypes.c_void_p


def ask(what: str, key: str):
    try:
        request = urllib.request.Request(f"{URL}/api/{what}", headers={"Cookie": "palmix_app=" + KEY})
        with urllib.request.urlopen(request, timeout=1) as r:
            return json.load(r)[key]
    except (OSError, ValueError, KeyError):
        return None


def confirm_close():
    """La X chiede sempre: chiudere tutto o nascondere solo la finestra."""
    on = ask("state", "on")
    if ask("info", "lang") == "it":
        text = ("Vuoi lasciare PalMix in sottofondo?\n\n"
                "Sì: la finestra si nasconde e continui a usarlo dal telefono. Per riaprirlo, avvialo di nuovo dal menu Start.\n"
                "No: PalMix si chiude" + (", il microfono si spegne e gli altri non ti sentono più." if on else "."))
    else:
        text = ("Keep PalMix in the background?\n\n"
                "Yes: the window hides and you can go on using it from your phone. To bring it back, open it again from the Start menu.\n"
                "No: PalMix closes" + (", the microphone turns off and others can't hear you anymore." if on else "."))
    window = ctypes.c_void_p(user32.FindWindowW(None, TITLE))
    answer = user32.MessageBoxW(window, text, TITLE, 0x23)  # Sì, No, Annulla
    if answer == 6:
        user32.ShowWindow(window, 0)
    return answer == 7


def set_icon():
    """Senza, la finestra avrebbe l'icona di Python."""
    icon = user32.LoadImageW(None, str(BASE.parent / "palmix.ico"), 1, 0, 0, 0x50)
    if icon:
        for size in (0, 1):
            user32.SendMessageW(ctypes.c_void_p(user32.FindWindowW(None, TITLE)), 0x80, size, ctypes.c_void_p(icon))


def main():
    if existing := user32.FindWindowW(None, TITLE):  # PalMix aperto una seconda volta
        user32.ShowWindow(ctypes.c_void_p(existing), 9)
        user32.SetForegroundWindow(ctypes.c_void_p(existing))
        return
    if not KEY:
        return
    ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("org.palmix.PalMix")
    import webview
    from webview.platforms import winforms
    if winforms.renderer != "edgechromium":  # l'alternativa sarebbe il motore di Internet Explorer
        raise RuntimeError("WebView2 non è installato")
    window = webview.create_window(TITLE, sys.argv[1], width=1240, height=820, min_size=(380, 500), background_color="#0E0F11")
    window.events.closing += confirm_close
    window.events.shown += set_icon

    def follow_parent():
        try:
            os.read(sys.stdin.fileno(), 1)  # ritorna quando PalMix termina
        except OSError:
            return
        window.events.closing -= confirm_close
        window.destroy()
    if sys.stdin:
        threading.Thread(target=follow_parent, daemon=True).start()
    webview.start(gui="edgechromium", user_agent="PalMixWindow", private_mode=False,
                  storage_path=str(CONFIG.parent / "finestra"))


if __name__ == "__main__":
    try:
        main()
    except Exception as e:  # manca WebView2 o .NET: PalMix mostra un avviso
        print(f"Finestra non disponibile: {e!r}", flush=True)
        os._exit(3)
