"""Rimozione del rumore di fondo con DeepFilterNet (rete neurale, tutta sul PC).

La libreria è il plugin LADSPA ufficiale. La sua `run` può aspettare il calcolo
della rete, quindi non si chiama mai dal callback audio: un thread a parte lavora
su blocchi da 10 ms e il callback scambia campioni con lui senza attendere.
"""
import ctypes as C
import threading

import numpy as np

from .i18n import t
from .paths import DENOISE_LIB

RATE, HOP = 48000, 480
CONTROLS = {  # nome della porta -> valore
    b"Attenuation Limit (dB)": 100, b"Min processing threshold (dB)": -10,
    b"Max ERB processing threshold (dB)": 30, b"Max DF processing threshold (dB)": 20,
    b"Min Processing Buffer (frames)": 1, b"Post Filter Beta": 0.02,
}


class _Descriptor(C.Structure):
    pass


_Handle, _Floats = C.c_void_p, C.POINTER(C.c_float)
_Descriptor._fields_ = [
    ("UniqueID", C.c_ulong), ("Label", C.c_char_p), ("Properties", C.c_int),
    ("Name", C.c_char_p), ("Maker", C.c_char_p), ("Copyright", C.c_char_p),
    ("PortCount", C.c_ulong), ("PortDescriptors", C.POINTER(C.c_int)), ("PortNames", C.POINTER(C.c_char_p)),
    ("PortRangeHints", C.c_void_p), ("ImplementationData", C.c_void_p),
    ("instantiate", C.CFUNCTYPE(_Handle, C.POINTER(_Descriptor), C.c_ulong)),
    ("connect_port", C.CFUNCTYPE(None, _Handle, C.c_ulong, _Floats)),
    ("activate", C.c_void_p),
    ("run", C.CFUNCTYPE(None, _Handle, C.c_ulong)),
]


class Denoiser:
    """Una sola istanza per processo: il plugin non libera mai il suo thread."""

    def __init__(self):
        lib = C.CDLL(str(DENOISE_LIB))
        lib.ladspa_descriptor.restype = C.POINTER(_Descriptor)
        lib.ladspa_descriptor.argtypes = [C.c_ulong]
        pointer = lib.ladspa_descriptor(0)  # mono
        plugin = pointer.contents
        self.handle = plugin.instantiate(pointer, RATE)
        if not self.handle:
            raise RuntimeError(t("DeepFilterNet non si avvia"))
        self.input, self.output = np.zeros(HOP, np.float32), np.zeros(HOP, np.float32)
        self.controls = np.zeros(plugin.PortCount, np.float32)
        for i in range(plugin.PortCount):
            if i < 2:
                data = (self.input, self.output)[i].ctypes.data
            else:
                self.controls[i] = CONTROLS[plugin.PortNames[i]]
                data = self.controls[i:].ctypes.data
            plugin.connect_port(self.handle, i, C.cast(data, _Floats))
        self.run, self.lib = plugin.run, lib
        self.lock = threading.Lock()
        self.wake = threading.Event()
        self.late = 0  # volte in cui il risultato non era pronto
        self.active = False
        self._clear(HOP)
        threading.Thread(target=self._work, name="antirumore", daemon=True).start()

    def _clear(self, block: int):
        self.waiting = np.zeros(0, np.float32)
        self.cushion = HOP + block  # margine per i tempi di calcolo
        self.ready = np.zeros(self.cushion, np.float32)
        self.flush = 6  # blocchi di silenzio per svuotare la rete dalla voce precedente

    def _work(self):
        while True:
            self.wake.wait()
            self.wake.clear()
            while True:
                with self.lock:
                    if self.flush:
                        self.flush -= 1
                        flushing = True
                        self.input[:] = 0
                    elif len(self.waiting) >= HOP:
                        flushing = False
                        self.input[:] = self.waiting[:HOP]
                        self.waiting = self.waiting[HOP:]
                    else:
                        break
                self.run(self.handle, HOP)
                with self.lock:
                    if not flushing:
                        self.ready = np.concatenate([self.ready, self.output])

    def process(self, x: np.ndarray, on: bool) -> np.ndarray:
        """Dal callback audio: non aspetta mai."""
        if not on:
            self.active = False
            return x
        n = len(x)
        with self.lock:
            if not self.active:
                self.active = True
                self._clear(n)
            self.waiting = np.concatenate([self.waiting, x.astype(np.float32)])
            if len(self.ready) > self.cushion + 4 * HOP:  # smaltito un ingorgo: non accumulare ritardo
                self.ready = self.ready[-self.cushion:]
            if len(self.ready) >= n:
                y, self.ready = self.ready[:n], self.ready[n:]
            else:
                self.late += 1
                y = np.concatenate([self.ready, np.zeros(n - len(self.ready), np.float32)])
                self.ready = self.ready[:0]
        self.wake.set()
        return y
