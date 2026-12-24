"""Audio su Windows: WASAPI tramite sounddevice, microfono virtuale di VB-CABLE.

Windows non permette di creare un microfono senza un driver: il mixer suona
dentro "CABLE Input" e le altre app lo ascoltano da "CABLE Output".
"""
import sys
import threading
import time

import numpy as np
import sounddevice as sd

from .i18n import t
from .ring import Ring

RATE, BLOCK = 48000, 480
CABLE_IN, CABLE_OUT = "CABLE Input", "CABLE Output"
MISSING = {
    "text": "Per creare il microfono virtuale su Windows serve VB-CABLE, un driver audio gratuito. "
            "Installalo, riavvia il PC e riapri PalMix.",
    "url": "https://vb-audio.com/Cable/",
}


def _wasapi() -> dict:
    return next((a for a in sd.query_hostapis() if "WASAPI" in a["name"]), sd.query_hostapis(sd.default.hostapi))


def _devices(kind: str) -> list[dict]:
    return [d for i in _wasapi()["devices"] if (d := sd.query_devices(i))[f"max_{kind}_channels"] > 0]


def _find(devices: list[dict], name: str) -> dict | None:
    return next((d for d in devices if d["name"].startswith(name)), None)


def _default(kind: str) -> dict | None:
    """Predefinito di sistema, evitando il cavo virtuale (farebbe un anello)."""
    cable = CABLE_OUT if kind == "input" else CABLE_IN
    index = _wasapi()[f"default_{kind}_device"]
    if index >= 0 and not (d := sd.query_devices(index))["name"].startswith(cable):
        return d
    return next((d for d in _devices(kind) if not d["name"].startswith("CABLE")), None)


def _apps() -> dict[str, set[int]]:
    """App che usano l'audio: nome -> processi principali."""
    import comtypes
    import psutil
    from pycaw.utils import AudioUtilities
    comtypes.CoInitialize()
    try:
        apps: dict[str, set[int]] = {}
        for session in AudioUtilities.GetAllSessions():
            try:
                p = session.Process
                if p is None:
                    continue
                exe = p.name()
                # i browser suonano da un processo figlio: si risale al principale
                while (parent := p.parent()) and parent.name() == exe:
                    p = parent
                name = exe.rsplit(".", 1)[0]
                if p.pid != psutil.Process().pid and "python" not in name.lower():
                    apps.setdefault(name, set()).add(p.pid)
            except psutil.Error:
                continue
        return apps
    finally:
        comtypes.CoUninitialize()


class AppCapture:
    """Audio di un solo processo e dei suoi figli (Windows 10 2004 o successivo)."""

    def __init__(self, pid: int):
        from proctap._native import ProcessLoopback
        self.native = ProcessLoopback(pid)
        f = self.native.get_format()
        self.dtype = np.float32 if f["bits_per_sample"] == 32 else np.int16
        self.channels = f["channels"]
        self.ring = Ring(f["sample_rate"], RATE, 45)
        self.native.start()
        if not self.native.is_process_specific():
            self.native.stop()
            raise RuntimeError(t("Questa versione di Windows non permette di catturare una singola app"))
        self.alive = True
        threading.Thread(target=self._pump, daemon=True).start()

    def _pump(self):
        while self.alive:
            data = self.native.read()
            if not data:
                time.sleep(0.004)
                continue
            x = np.frombuffer(data, self.dtype).reshape(-1, self.channels).T
            if self.dtype is np.int16:
                x = x.astype(np.float32) / 32768
            self.ring.write(np.stack([x[0], x[-1]]))

    def stop(self):
        self.alive = False
        self.native.stop()


class Backend:
    mic_name = CABLE_OUT

    def __init__(self):
        self.lock = threading.RLock()
        self.out = self.mic = self.monitor = None
        self.mic_id = self.monitor_id = None
        self.mic_ring = self.monitor_ring = None
        self.captures: dict[int, AppCapture] = {}
        self.failed: set[int] = set()
        self.app_error = ""
        self.underflows = 0

    @property
    def xruns(self) -> int:
        return self.underflows + (self.mic_ring.gaps if self.mic_ring else 0)

    def _refresh(self):
        """PortAudio legge i dispositivi una volta sola: si rilegge a mixer spento."""
        if not self.out:
            sd._terminate()
            sd._initialize()

    def setup(self) -> dict | None:
        with self.lock:
            return None if self.out or _find(_devices("output"), CABLE_IN) else MISSING

    def devices(self) -> dict:
        with self.lock:
            self._refresh()
            default = _default("input")
            mics = [{"id": d["name"], "label": d["name"]} for d in _devices("input")
                    if not d["name"].startswith(CABLE_OUT)]
        try:
            apps = sorted(_apps(), key=str.lower)
        except Exception as e:
            print("app:", e, file=sys.stderr)
            apps = []
        return {"mics": mics, "default_mic": default and default["name"],
                "apps": [{"id": a, "label": a[:1].upper() + a[1:]} for a in apps]}

    def open(self, render, on_lost) -> int:
        with self.lock:
            self._refresh()
            cable = _find(_devices("output"), CABLE_IN)
            if not cable:
                raise RuntimeError(t(MISSING["text"]))
            self.underflows = 0
            self.closing = False

            def process(out, frames, _time, status):
                if status.output_underflow:
                    self.underflows += 1
                mic = self.mic_ring.read(frames) if self.mic_ring else np.zeros((2, frames), np.float32)
                pc = np.zeros((2, frames), np.float32)
                for c in list(self.captures.values()):
                    pc += c.ring.read(frames)
                left, right, mon_l, mon_r = render(mic[0], mic[1], pc[0], pc[1], frames)
                out[:, 0], out[:, 1] = left, right
                if self.monitor_ring:
                    self.monitor_ring.write(np.stack([mon_l, mon_r]))

            def finished():
                if not self.closing:
                    on_lost(t("Windows ha chiuso il dispositivo audio"))

            self.out = sd.OutputStream(
                samplerate=RATE, blocksize=BLOCK, device=cable["index"], channels=2, dtype="float32",
                latency="low", callback=process, finished_callback=finished, extra_settings=self._extra(cable))
            return RATE

    @staticmethod
    def _extra(device: dict):
        api = sd.query_hostapis(device["hostapi"])["name"]
        return sd.WasapiSettings(auto_convert=True) if "WASAPI" in api else None

    def run(self, settings: dict):
        self.out.start()
        self.sync(settings)
        if not self.mic:
            raise RuntimeError(t("Non riesco ad aprire il microfono: controlla che Windows permetta "
                                 "alle app desktop di usarlo (Impostazioni > Privacy > Microfono)"))

    def close(self):
        with self.lock:
            self.closing = True
            for s in (self.mic, self.monitor, self.out):
                if s:
                    s.close()
            for c in self.captures.values():
                c.stop()
            self.captures = {}
            self.failed.clear()
            self.out = self.mic = self.monitor = self.mic_ring = self.monitor_ring = None
            self.mic_id = self.monitor_id = None

    def sync(self, settings: dict) -> bool:
        with self.lock:
            if not self.out:
                return False
            self._sync_mic(settings["mic"])
            self._sync_monitor(settings["monitor"] or settings["hear"])
            self._sync_apps(settings["app"])
            return True

    def _sync_mic(self, wanted: str):
        device = _find(_devices("input"), wanted) if wanted else _default("input")
        name = device and device["name"]
        if name == self.mic_id and (not self.mic or self.mic.active):
            return
        if self.mic:
            self.mic.close()
        self.mic, self.mic_ring, self.mic_id = None, None, name
        if not device:
            return
        ring = Ring(RATE, RATE, 25)

        def capture(data, _frames, _time, _status):
            ring.write(np.stack([data[:, 0], data[:, -1]]))

        try:
            self.mic = sd.InputStream(
                samplerate=RATE, blocksize=BLOCK, device=device["index"], dtype="float32", latency="low",
                channels=min(2, device["max_input_channels"]), callback=capture, extra_settings=self._extra(device))
            self.mic.start()
            self.mic_ring = ring
        except sd.PortAudioError as e:
            print("mic:", e, file=sys.stderr)
            self.mic = None

    def _sync_monitor(self, on: bool):
        device = _default("output") if on else None
        name = device and device["name"]
        if name == self.monitor_id:
            return
        if self.monitor:
            self.monitor.close()
        self.monitor, self.monitor_ring, self.monitor_id = None, None, name
        if not device:
            return
        ring = Ring(RATE, RATE, 30)

        def play(out, frames, _time, _status):
            out[:] = ring.read(frames).T

        try:
            self.monitor = sd.OutputStream(
                samplerate=RATE, blocksize=BLOCK, device=device["index"], channels=2, dtype="float32",
                latency="low", callback=play, extra_settings=self._extra(device))
            self.monitor.start()
            self.monitor_ring = ring
        except sd.PortAudioError as e:
            print("monitor:", e, file=sys.stderr)
            self.monitor = None

    def _sync_apps(self, wanted: str):
        try:
            pids = _apps().get(wanted, set()) if wanted else set()
        except Exception as e:
            print("app:", e, file=sys.stderr)
            return
        for pid in set(self.captures) - pids:
            self.captures.pop(pid).stop()
        self.failed &= pids
        for pid in pids - set(self.captures) - self.failed:
            try:
                self.captures[pid] = AppCapture(pid)
                self.app_error = ""
            except Exception as e:
                self.failed.add(pid)  # non si riprova ogni secondo
                self.app_error = t("Non riesco a catturare {wanted}: {e}", wanted=wanted, e=e)
        if not pids:
            self.app_error = ""
