"""Finestra GTK 4 con WebKit. Si avvia col Python di sistema: python3 -I window_linux.py URL/?k=CHIAVE"""
import json
import os
import sys
import urllib.request

if os.path.exists("/proc/driver/nvidia"):  # altrimenti con i driver NVIDIA la pagina può restare vuota
    os.environ.setdefault("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
try:
    import gi
    gi.require_version("Gdk", "4.0")
    gi.require_version("Gtk", "4.0")
    gi.require_version("WebKit", "6.0")
    from gi.repository import Gdk, Gio, GLib, Gtk, WebKit
except (ImportError, ValueError) as e:
    print(f"Mancano GTK 4 o WebKitGTK 6: {e}", file=sys.stderr)
    sys.exit(3)

URL, _, KEY = sys.argv[1].partition("/?k=")  # senza chiave: porta solo in primo piano la finestra già aperta
APP_ID = os.environ.get("PALMIX_APP_ID", "org.palmix.PalMix")
CSS = """
window, headerbar { background: #16171a; color: #f4f4f5; }
headerbar { min-height: 34px; padding: 0 6px; border: 0; box-shadow: none; }
"""


def ask(what: str, key: str):
    try:
        request = urllib.request.Request(f"{URL}/api/{what}", headers={"Cookie": "palmix_app=" + KEY})
        with urllib.request.urlopen(request, timeout=1) as r:
            return json.load(r)[key]
    except (OSError, ValueError, KeyError):
        return None


# questo file gira col Python di sistema: non può usare palmix.i18n
TEXTS = {
    "it": ("Chiudere PalMix?",
           "Puoi lasciarlo in sottofondo e continuare a usarlo dal telefono. Per riaprirlo, avvialo di nuovo dal menu.",
           "Se lo chiudi, il microfono virtuale si spegne e gli altri non ti sentono più.",
           "Annulla", "Chiudi PalMix", "Lascia in sottofondo"),
    "en": ("Close PalMix?",
           "You can keep it in the background and go on using it from your phone. To bring it back, open it again from the menu.",
           "If you close it, the virtual microphone turns off and others can't hear you anymore.",
           "Cancel", "Close PalMix", "Keep in background"),
}


class App(Gtk.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID)
        self.failed = False
        self.window = None

    def do_activate(self):
        try:
            self.show()
        except Exception as e:
            print(f"Finestra non disponibile: {e!r}", file=sys.stderr)
            self.failed = True

    def show(self):
        if self.window:  # PalMix aperto una seconda volta, magari dal sottofondo
            self.window.present()
            return
        if not KEY:
            return
        Gtk.Settings.get_default().props.gtk_application_prefer_dark_theme = True
        css = Gtk.CssProvider()
        if hasattr(css, "load_from_string"):  # GTK 4.12
            css.load_from_string(CSS)
        else:
            css.load_from_data(CSS.encode())
        Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), css, 800)

        data = os.environ.get("PALMIX_WINDOW") or os.path.join(GLib.get_user_data_dir(), "palmix", "finestra")
        cache = os.environ.get("PALMIX_WINDOW") or os.path.join(GLib.get_user_cache_dir(), "palmix")
        view = WebKit.WebView(network_session=WebKit.NetworkSession.new(data, cache))
        view.get_settings().set_user_agent_with_application_details("PalMixWindow", "1")
        color = Gdk.RGBA()
        color.parse("#0e0f11")
        view.set_background_color(color)
        view.connect("context-menu", lambda _v, _menu, hit: not hit.context_is_editable())
        view.connect("decide-policy", self.on_policy)
        view.load_uri(sys.argv[1])

        bar = Gtk.HeaderBar(title_widget=Gtk.Box())  # il nome è già nella pagina
        window = Gtk.ApplicationWindow(application=self, title=os.environ.get("PALMIX_NAME", "PalMix"), icon_name=APP_ID,
                                       default_width=1240, default_height=820, titlebar=bar, child=view)
        window.connect("close-request", self.on_close)
        self.window = window
        window.present()

    def on_policy(self, _view, decision, kind):
        """I link esterni si aprono nel browser, non dentro PalMix."""
        if kind == WebKit.PolicyDecisionType.RESPONSE:
            return False
        uri = decision.get_navigation_action().get_request().get_uri()
        if uri.startswith((URL + "/", "about:")) or uri == URL:
            return False
        Gio.AppInfo.launch_default_for_uri(uri, None)
        decision.ignore()
        return True

    def on_close(self, window):
        """La X chiede sempre: chiudere tutto o nascondere solo la finestra."""
        title, text, warning, cancel, close, hide = TEXTS["it" if ask("info", "lang") == "it" else "en"]
        if ask("state", "on"):
            text += "\n\n" + warning
        dialog = Gtk.MessageDialog(transient_for=window, modal=True, text=title, secondary_text=text)
        dialog.add_button(cancel, Gtk.ResponseType.CANCEL)
        dialog.add_button(close, Gtk.ResponseType.CLOSE).add_css_class("destructive-action")
        dialog.add_button(hide, Gtk.ResponseType.ACCEPT).add_css_class("suggested-action")
        dialog.set_default_response(Gtk.ResponseType.ACCEPT)

        def answer(d, response):
            d.destroy()
            if response == Gtk.ResponseType.CLOSE:
                self.quit()
            elif response == Gtk.ResponseType.ACCEPT:
                window.set_visible(False)  # il processo resta vivo: la finestra appartiene ancora all'app
        dialog.connect("response", answer)
        dialog.present()
        return True


GLib.set_prgname(APP_ID)
app = App()
if not sys.stdin.isatty():
    GLib.io_add_watch(sys.stdin.fileno(), GLib.PRIORITY_DEFAULT, GLib.IOCondition.HUP, lambda *_: app.quit())
code = app.run([])
sys.exit(3 if app.failed else code)
