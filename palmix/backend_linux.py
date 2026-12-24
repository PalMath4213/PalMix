"""Audio su Linux: client JACK servito da PipeWire, collegamenti con pw-link."""
import ctypes.util
import glob
import os
import sys
import threading
import time

from . import pipewire as pw
from .i18n import t

# Richiesta (non imposizione) di latenza a PipeWire: 256 campioni = 5,3 ms.
os.environ.setdefault("PIPEWIRE_LATENCY", "256/48000")


def _import_jack():
    """La libjack di PipeWire spesso sta fuori dai percorsi standard: indicandola
    qui non serve avviare il programma con `pw-jack`."""
    paths = (glob.glob("/usr/lib64/pipewire-*/jack/libjack.so.0")
             + glob.glob("/usr/lib/*/pipewire-*/jack/libjack.so.0")
             + glob.glob("/usr/lib/pipewire-*/jack/libjack.so.0"))
    if not paths and os.environ.get("FLATPAK_ID"):
        paths = glob.glob("/usr/lib/*/libjack.so.0")
    original = ctypes.util.find_library
    ctypes.util.find_library = lambda n: paths[0] if n == "jack" and paths else original(n)
    try:
        import jack
        return jack
    except OSError as e:
        raise RuntimeError(t("Manca il supporto JACK di PipeWire (pacchetto pipewire-jack)")) from e
    finally:
        ctypes.util.find_library = original


class Backend:
    mic_name = pw.MIC_NAME

    def __init__(self):
        self.client = None  # client JACK in uso
        self.parked = None  # lo stesso, a microfono spento
        self.render = None  # finché manca, il callback dà silenzio
        self.next_render = None
        self.owns_mic = False
        self.my_links: set[tuple[int, int]] = set()
        self.lock = threading.RLock()
        self.xruns = 0

    def setup(self) -> dict | None:
        return None

    def devices(self) -> dict:
        g = pw.Graph()
        return {"mics": g.mics(), "default_mic": g.default_source,
                "apps": [{"id": a, "label": a} for a in sorted(g.app_streams())]}

    def open(self, render, on_lost) -> int:
        """Crea il microfono e registra il mixer. Restituisce la frequenza."""
        self.mic_name = pw.MIC_NAME
        jack = _import_jack()
        pw.remove_mics()  # residui di un eventuale crash
        self.xruns = 0
        pw.create_mic()
        self.owns_mic = True
        if self.parked:
            self.client, self.parked = self.parked, None
        else:
            self.client = self._new_client(jack)
        self.on_lost = on_lost
        self.next_render = render  # il client è già attivo, ma l'Engine non è ancora pronto: parte in run()
        return self.client.samplerate

    def _new_client(self, jack):
        client = jack.Client(pw.CLIENT_NAME, no_start_server=True)
        self.ins = [client.inports.register(n) for n in ("mic_L", "mic_R", "pc_L", "pc_R")]
        self.outs = [client.outports.register(n) for n in ("out_L", "out_R", "monitor_L", "monitor_R")]

        def process(frames):
            render = self.render
            if not render:
                for port in self.outs:
                    port.get_array()[:] = 0
                return
            for port, data in zip(self.outs, render(*(p.get_array() for p in self.ins), frames)):
                port.get_array()[:] = data

        def xrun(_delay):
            self.xruns += 1

        def shutdown(_status, reason):
            active, self.client, self.parked, self.render = self.client, None, None, None
            if active:
                self.on_lost(t("PipeWire ha chiuso il mixer: {reason}", reason=reason))

        client.set_process_callback(process)
        client.set_xrun_callback(xrun)
        client.set_shutdown_callback(shutdown)
        client.activate()
        return client

    def run(self, settings: dict):
        self.render = self.next_render
        for _ in range(30):
            if self.sync(settings):
                return
            time.sleep(0.1)
        raise RuntimeError(t("PipeWire non ha collegato il mixer a PalMixMic"))

    def close(self):
        with self.lock:
            # Il client resta aperto, muto e scollegato, pronto per la prossima accensione.
            # Chiuderlo può bloccare tutto: PipeWire interrompe di forza il thread audio
            # e, se in quel momento aspettava il GIL, Python non riparte più.
            client, self.client, self.render = self.client, None, None
            if client:
                self.parked = client
                try:
                    present = pw.Graph().links
                except Exception:
                    present = set()
                for pair in self.my_links & present:
                    self._try(pw.unlink, *pair)
            self.my_links.clear()
            # Solo se creato da questa istanza: un secondo avvio per sbaglio non
            # deve togliere il microfono a quella già in funzione.
            if self.owns_mic:
                pw.remove_mics()
                self.owns_mic = False

    def sync(self, settings: dict) -> bool:
        """Porta i collegamenti allo stato voluto. Chiamata anche ogni secondo:
        i browser creano un flusso nuovo a ogni video e le cuffie possono cambiare.
        Tocca solo i link creati da PalMix, mai quelli fatti a mano."""
        with self.lock:
            if not self.client:
                return False
            g = pw.Graph()
            me = g.node(self.client.name)
            port = {p.shortname: g.port(me, p.shortname) for p in self.ins + self.outs}
            wanted: set[tuple[int, int]] = set()

            def connect(src, dst):
                if src and dst and None not in (*src, *dst):
                    wanted.update(zip(src, dst))

            connect(g.stereo(g.node(settings["mic"] or g.default_source), True),
                    (port["mic_L"], port["mic_R"]))
            for node in g.app_streams().get(settings["app"], []):
                connect(g.stereo(node, True), (port["pc_L"], port["pc_R"]))
            mic_in = g.stereo(g.node(pw.MIC_NAME), False)
            connect((port["out_L"], port["out_R"]), mic_in)
            if settings["monitor"] or settings["hear"]:
                connect((port["monitor_L"], port["monitor_R"]),
                        g.stereo(g.node(g.default_sink), False))

            for pair in (self.my_links & g.links) - wanted:
                self._try(pw.unlink, *pair)
            for pair in wanted - g.links:
                self._try(pw.link, *pair)
            self.my_links = wanted
            return mic_in is not None and port["out_L"] is not None

    @staticmethod
    def _try(fn, *args):
        try:
            fn(*args)
        except Exception as e:  # il flusso può sparire nel frattempo: si riprova al giro dopo
            print("link:", e, file=sys.stderr)
