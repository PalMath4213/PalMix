"""Mixer e soundboard. Non sa nulla di dispositivi: quelli sono nei backend.

    mic --> antirumore --> effetti --+
    app -----------------------------+--> limiter --> microfono virtuale
    suoni ---------------------------+
      +--> monitor --> cuffie (se attivo; anche la propria voce, se richiesto)
"""
import io
import re
import threading
from collections import OrderedDict
from pathlib import Path

import numpy as np
from pedalboard.io import AudioFile

from . import online
from .denoise import RATE as DENOISE_RATE, Denoiser
from .effects import VoiceFX
from .i18n import t

SOUND_EXT = {".mp3", ".wav"}
MAX_SOUND_SECONDS = 600
CACHE_BYTES = 250_000_000  # circa 10 minuti di audio decodificato


def soft_limit(x: np.ndarray) -> np.ndarray:
    """Trasparente fino a 0,8, poi comprime dolcemente senza superare 1."""
    a = np.abs(x)
    if a.max(initial=0) <= 0.8:
        return x
    return np.where(a > 0.8, np.sign(x) * (0.8 + 0.2 * np.tanh((a - 0.8) / 0.2)), x)


class Engine:
    def __init__(self, sounds_dir: Path, settings: dict, backend):
        self.settings = settings  # condiviso con il server; il callback lo legge e basta
        self.sounds_dir = sounds_dir
        self.backend = backend
        self.running = False
        self.rate = 48000
        self.lock = threading.RLock()
        self.files: dict[str, Path] = {}
        self.cache: OrderedDict[tuple, np.ndarray] = OrderedDict()
        self.cache_lock = threading.Lock()
        self.loading: dict[str, object] = {}
        self.notice = ""  # ultimo problema con un suono
        self.voices: dict[str, list] = {}  # nome -> [campioni, posizione]
        self.levels = dict.fromkeys(("mic", "pc", "sb", "out"), 0.0)
        self.error = ""
        self.denoiser: Denoiser | None = None  # si carica la prima volta che serve
        self.denoise_error = ""

    # --- accensione / spegnimento ----------------------------------------

    def start(self):
        with self.lock:
            if self.running:
                return
            self.error = ""
            self.gains = {"mic": 0.0, "pc": 0.0, "sb": 0.0, "hear": 0.0}
            try:
                self.rate = self.backend.open(self._render, self._lost)
                self.fx = VoiceFX(self.rate)
                self._load_denoiser()
                self.backend.run(self.settings)
                self.running = True
            except Exception:
                self.backend.close()
                raise

    def stop(self):
        with self.lock:
            self.running = False
            self.backend.close()
            self.stop_sounds()
            self.levels = dict.fromkeys(self.levels, 0.0)

    def _lost(self, reason: str):
        self.running = False
        self.error = reason

    def _load_denoiser(self):
        """Fuori dal callback: caricare la rete richiede qualche decimo di secondo."""
        if not self.settings["denoise"]:
            self.denoise_error = ""
            return
        if self.rate != DENOISE_RATE:
            self.denoise_error = t(
                "Antirumore non disponibile: serve l'audio a 48 kHz, il tuo è a {rate} Hz", rate=self.rate)
        elif not self.denoiser and not self.denoise_error:
            try:
                self.denoiser = Denoiser()
            except (OSError, RuntimeError, AttributeError, KeyError) as e:
                self.denoise_error = t("Antirumore non disponibile: {e}", e=e)

    def sync(self):
        if self.running:
            with self.lock:
                self._load_denoiser()
            self.backend.sync(self.settings)

    # --- soundboard ---------------------------------------------------------

    def scan_sounds(self) -> list[str]:
        self.files = {
            str(p.relative_to(self.sounds_dir)): p
            for p in sorted(self.sounds_dir.rglob("*"), key=lambda p: str(p).lower())
            if p.is_file() and p.suffix.lower() in SOUND_EXT
        }
        return list(self.files)

    def _load(self, name: str, rate: int) -> np.ndarray:
        """Suono decodificato. In memoria restano solo gli ultimi usati."""
        path = None if online.is_online(name) else self.files[name]
        key = (name, path and path.stat().st_mtime_ns, rate)
        with self.cache_lock:
            if key in self.cache:
                self.cache.move_to_end(key)
                return self.cache[key]
        source = str(path) if path else io.BytesIO(online.download(name))
        with AudioFile(source) as f:
            if f.duration > MAX_SOUND_SECONDS:
                raise ValueError(t("suono più lungo di 10 minuti"))
            with f.resampled_to(rate) as r:
                data = r.read(int(r.frames))
        data = np.vstack([data[0], data[-1]]).astype(np.float32)
        with self.cache_lock:
            self.cache[key] = data
            while len(self.cache) > 1 and sum(d.nbytes for d in self.cache.values()) > CACHE_BYTES:
                self.cache.popitem(last=False)
        return data

    def play(self, name: str):
        """Risponde subito: caricamento (ed eventuale download) in un thread,
        così "Ferma" funziona anche mentre un suono si sta scaricando."""
        if not self.running:
            raise RuntimeError(t("Prima crea il microfono virtuale"))
        self.notice = ""
        token = self.loading[name] = object()
        threading.Thread(target=self._load_and_play, args=(name, token, self.rate), daemon=True).start()

    def _load_and_play(self, name: str, token: object, rate: int):
        try:
            data = self._load(name, rate)
            if self.loading.get(name) is token:  # altrimenti fermato nel frattempo
                self.voices[name] = [data, 0]
        except online.OnlineError as e:
            self.notice = str(e)
        except Exception as e:
            self.notice = t("Non riesco a leggere {name}: {e}", name=Path(name).name, e=e)
        finally:
            if self.loading.get(name) is token:
                self.loading.pop(name, None)

    def stop_sounds(self, name: str | None = None):
        """Ferma un suono, o tutti se non si indica il nome."""
        if name is None:
            self.loading.clear()
            self.voices.clear()
        else:
            self.loading.pop(name, None)
            self.voices.pop(name, None)

    def playing(self) -> dict[str, float]:
        """Suoni in corso e quanto è già passato, da 0 a 1."""
        return {n: round(min(1.0, v[1] / max(1, v[0].shape[1])), 3) for n, v in list(self.voices.items())}

    def add_sound(self, filename: str, data: bytes) -> str:
        """Aggiunge un file alla cartella dei suoni, dopo aver verificato che si legga."""
        name = re.sub(r'[\x00-\x1f/\\:*?"<>|]', " ", filename).strip(" .")
        stem, ext = Path(name).stem.strip()[:100], Path(name).suffix.lower()
        if ext not in SOUND_EXT or not stem:
            raise ValueError(t("Si possono aggiungere solo file .mp3 e .wav"))
        try:
            with AudioFile(io.BytesIO(data)) as f:
                duration = f.duration
        except Exception as e:
            raise ValueError(t("{name} non è un file audio leggibile", name=name)) from e
        if duration > MAX_SOUND_SECONDS:
            raise ValueError(t("{name} dura più di 10 minuti", name=name))
        path, n = self.sounds_dir / f"{stem}{ext}", 2
        while path.exists():
            path, n = self.sounds_dir / f"{stem} {n}{ext}", n + 1
        path.write_bytes(data)
        return path.name

    # --- callback in tempo reale -----------------------------------------------

    def _render(self, mic_l, mic_r, pc_l, pc_r, frames: int):
        """Un blocco di audio: restituisce uscita e monitor, sinistra e destra."""
        try:
            return self._mix(mic_l, mic_r, pc_l, pc_r, frames)
        except Exception as e:  # un'eccezione qui fermerebbe l'audio per sempre
            self.error = t("Errore audio: {e}", e=repr(e))
            return (np.zeros(frames, np.float32),) * 4

    def _gain(self, name: str, target: float, frames: int):
        """Rampa sul blocco: niente click quando si muove uno slider."""
        prev, self.gains[name] = self.gains[name], target
        return target if prev == target else np.linspace(prev, target, frames, dtype=np.float32)

    def _meter(self, name: str, x: np.ndarray, frames: int):
        fall = 0.5 ** (frames / 7200)  # si dimezza ogni 150 ms
        self.levels[name] = max(float(np.abs(x).max()), self.levels[name] * fall)

    def _mix(self, mic_l, mic_r, pc_l, pc_r, frames: int):
        s = self.settings
        bypass = s["bypass"]

        mic = (mic_l + mic_r) * 0.5
        if self.denoiser:  # prima degli effetti: la rete riconosce solo voci normali
            mic = self.denoiser.process(mic, s["denoise"] and not self.denoise_error)
        mic = self.fx.process(mic, frozenset() if bypass else frozenset(s["effects"]), s["intensity"])
        # anche a microfono muto: così si prova una voce senza farla sentire agli altri
        own = mic * self._gain("hear", s["mic_vol"] if s["hear"] else 0.0, frames)
        mic = mic * self._gain("mic", 0.0 if s["mic_muted"] else s["mic_vol"], frames)

        pc = np.stack([pc_l, pc_r]) * self._gain(
            "pc", 0.0 if bypass or s["pc_muted"] else s["pc_vol"], frames)

        sb = np.zeros((2, frames), np.float32)
        for name, voice in list(self.voices.items()):
            data, pos = voice
            part = data[:, pos:pos + frames]
            sb[:, :part.shape[1]] += part
            voice[1] = pos + frames
            if voice[1] >= data.shape[1] and self.voices.get(name) is voice:
                self.voices.pop(name, None)
        sb *= self._gain("sb", s["sb_vol"], frames)

        out = soft_limit(mic + pc + (0 if bypass else sb))
        mon = soft_limit((sb if s["monitor"] else np.zeros_like(sb)) + own)
        for name, x in (("mic", mic), ("pc", pc), ("sb", sb), ("out", out)):
            self._meter(name, x, frames)
        return out[0], out[1], mon[0], mon[1]
