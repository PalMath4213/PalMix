"""Effetti voce (mono), applicati solo al microfono."""
import numpy as np
from pedalboard import (Chorus, Delay, Distortion, Gain, HighpassFilter, LowpassFilter,
                        LowShelfFilter, Pedalboard, Phaser, Reverb)

# id -> etichetta. Le voci si escludono a vicenda, gli effetti si sommano (nell'ordine di VoiceFX).
VOICES = {
    "pitch_up": "Voce acuta",
    "pitch_down": "Voce grave",
    "woman": "Donna",
    "man": "Uomo",
    "child": "Bambino",
    "chipmunk": "Scoiattolo",
    "giant": "Gigante",
    "demon": "Demone",
    "alien": "Alieno",
    "android": "Androide",
    "ghost": "Fantasma",
    "whisper": "Sussurro",
    "drunk": "Ubriaco",
    "clones": "Cloni",
}
EFFECTS = {
    "robot": "Robot",
    "distortion": "Distorsione",
    "bitcrush": "8 bit",
    "bass": "Bass boost",
    "handset": "Telefono",
    "megaphone": "Megafono",
    "underwater": "Sott'acqua",
    "chorus": "Coro",
    "fan": "Ventilatore",
    "echo": "Eco",
    "reverb": "Riverbero",
    "stadium": "Stadio",
}


class PitchShifter:
    """Pitch shift nel dominio del tempo (tipo SOLA), latenza ~5-25 ms.

    Legge il segnale a velocità diversa da quella di scrittura; quando il punto
    di lettura si avvicina troppo ai bordi salta di un periodo della voce,
    scelto per autocorrelazione, con una breve dissolvenza.

    (PitchShift di pedalboard non è usabile a blocchi piccoli: accumula circa
    un secondo di audio prima di restituire qualcosa.)
    """

    CHUNK, TEMPLATE = 128, 512
    LAG_MIN, LAG_MAX = 120, 960  # 2,5-20 ms: periodi da 400 a 50 Hz a 48 kHz

    def __init__(self, rate: int):
        self.rate = rate
        self.reset()

    def reset(self):
        self.buf = np.zeros(4096, np.float32)
        self.phase = 0.0  # dell'oscillazione
        self.delay = 600.0  # distanza della lettura dalla scrittura, in campioni

    def _read(self, start: float, n: int, ratio: float) -> np.ndarray:
        pos = start + ratio * np.arange(n)
        i = pos.astype(np.int64)
        frac = (pos - i).astype(np.float32)
        return self.buf[i] * (1 - frac) + self.buf[i + 1] * frac

    def _best_lag(self, pos: int, direction: int, limit: int, least: int = 0) -> int:
        """Salto (in campioni) che allinea meglio la forma d'onda."""
        t = self.TEMPLATE
        ref = self.buf[pos - t:pos]
        lo = max(self.LAG_MIN, least)
        hi = max(lo + 1, min(self.LAG_MAX, limit))
        if direction < 0:
            area = self.buf[pos - hi - t:pos - lo]
        else:
            area = self.buf[pos + lo - t:pos + hi]
        corr = np.correlate(area, ref, "valid")
        energy = np.concatenate(([0.0], np.cumsum(area.astype(np.float64) ** 2)))
        best = int(np.argmax(corr / np.sqrt(energy[t:] - energy[:-t] + 1e-6)))
        return hi - best if direction < 0 else lo + best

    def process(self, x: np.ndarray, semitones: float, wobble: float = 0, hz: float = 0) -> np.ndarray:
        """`wobble` e `hz`: ampiezza (semitoni) e velocità dell'oscillazione di altezza."""
        out = []
        for i in range(0, len(x), self.CHUNK):
            part = x[i:i + self.CHUNK]
            shift = semitones + wobble * np.sin(self.phase)
            self.phase = (self.phase + 2 * np.pi * hz * len(part) / self.rate) % (2 * np.pi)
            out.append(self._chunk(part, 2 ** (shift / 12)))
        return np.concatenate(out)

    def _chunk(self, x: np.ndarray, ratio: float) -> np.ndarray:
        n, size = len(x), len(self.buf)
        self.buf[:-n] = self.buf[n:].copy()
        self.buf[-n:] = x
        self.delay += n
        need = ratio * n + 3
        pos = size - self.delay
        jump = 0
        margin = max(need, 2 * need - n + ratio * n)  # sotto questa distanza il blocco dopo non basterebbe
        if self.delay < margin:  # troppo vicini: salta indietro
            # mai meno di quanto si consuma in un blocco, o la lettura supera la scrittura
            jump = -self._best_lag(int(pos), -1, self.LAG_MAX, int((ratio - 1) * n) + 2)
        elif self.delay > self.LAG_MAX + margin + n:  # troppo lontani: salta avanti
            jump = self._best_lag(int(pos), 1, int(self.delay - margin))
        y = self._read(pos, n, ratio)
        if jump:
            fade = np.linspace(0, 1, n, dtype=np.float32)
            y = y * (1 - fade) + self._read(pos + jump, n, ratio) * fade
        self.delay -= ratio * n + jump
        return y


class Spectral:
    """Elabora la voce per spettri sovrapposti, separando timbro (inviluppo) e altezza.

    Latenza fissa di SIZE campioni, circa 21 ms.
    """

    SIZE, HOP = 1024, 256
    LIFTER = 44  # coefficienti cepstrali tenuti: descrivono la bocca, non le corde vocali

    def __init__(self, rate: int):
        self.rate = rate
        self.window = np.sqrt(0.5 - 0.5 * np.cos(2 * np.pi * np.arange(self.SIZE) / self.SIZE))
        self.bins = np.arange(self.SIZE // 2 + 1)
        self.highs = self.bins * rate / self.SIZE > 3500
        self.rng = np.random.default_rng()
        self.reset()

    def reset(self):
        self.input = np.zeros(self.SIZE)
        self.tail = np.zeros(self.SIZE)
        self.pending = np.zeros(0)
        self.ready = np.zeros(self.HOP)
        self.phase = 0.0

    def process(self, x: np.ndarray, frame) -> np.ndarray:
        """`frame` riceve lo spettro di ogni finestra e restituisce quello nuovo."""
        self.pending = np.concatenate([self.pending, x])
        done = [self.ready]
        while len(self.pending) >= self.HOP:
            self.input = np.concatenate([self.input[self.HOP:], self.pending[:self.HOP]])
            self.pending = self.pending[self.HOP:]
            spectrum = frame(np.fft.rfft(self.input * self.window))
            self.tail += np.fft.irfft(spectrum, self.SIZE) * self.window * 0.5
            done.append(self.tail[:self.HOP].copy())
            self.tail = np.concatenate([self.tail[self.HOP:], np.zeros(self.HOP)])
        ready = np.concatenate(done)
        self.ready = ready[len(x):]
        return ready[:len(x)].astype(np.float32)

    def _envelope(self, spectrum: np.ndarray) -> np.ndarray:
        """Logaritmo dell'inviluppo spettrale."""
        cepstrum = np.fft.irfft(np.log(np.abs(spectrum) + 1e-5), self.SIZE)
        cepstrum[self.LIFTER:-self.LIFTER + 1] = 0
        return np.fft.rfft(cepstrum).real

    def formants(self, x: np.ndarray, semitones: float) -> np.ndarray:
        """Sposta il timbro senza toccare l'altezza."""
        ratio = 2 ** (semitones / 12)

        def frame(spectrum):
            env = self._envelope(spectrum)
            target = np.interp(self.bins / ratio, self.bins, env)
            return spectrum * np.exp(np.clip(target - env, -3, 2))
        return self.process(x, frame)

    def vocoder(self, x: np.ndarray, hz: float) -> np.ndarray:
        """Le parole restano, le corde vocali diventano un ronzio a `hz` fissi (0 = solo fiato)."""
        def frame(spectrum):
            power = np.abs(spectrum) ** 2
            total = power.sum()
            carrier = self.rng.normal(size=self.SIZE)
            if hz:
                # "s" ed "f" restano fruscii, altrimenti non si capiscono
                hiss = power[self.highs].sum() / (total + 1e-9)
                cycles = self.phase + hz / self.rate * np.arange(self.SIZE)
                self.phase = (self.phase + hz / self.rate * self.HOP) % 1
                pulses = (np.diff(np.floor(cycles), prepend=np.floor(cycles[0])) > 0) * np.sqrt(self.rate / hz)
                carrier = pulses * (1 - hiss) + carrier * (0.04 + hiss)
            out = np.fft.rfft(carrier * self.window) * np.exp(self._envelope(spectrum))
            return out * np.sqrt(total / ((np.abs(out) ** 2).sum() + 1e-9))
        return self.process(x, frame)


class VoiceFX:
    def __init__(self, rate: int):
        self.rate = rate
        self.pitches = [PitchShifter(rate) for _ in range(2)]
        self.spectral = Spectral(rate)
        self.phases: dict[str, float] = {}
        self.held = 0.0  # ultimo campione tenuto da "8 bit"
        self.drive, self.drive_gain = Distortion(), Gain()
        self.comb = Delay(delay_seconds=0.009, feedback=0.5, mix=0.4)
        self.shelf = LowShelfFilter(cutoff_frequency_hz=160)
        self.delay = Delay(delay_seconds=0.28)
        self.reverb = Reverb()
        self.demon_drive, self.demon_gain = Distortion(), Gain()
        self.phaser = Phaser(rate_hz=0.7, depth=0.8, feedback=0.5, mix=0.5)
        self.phone_drive, self.phone_gain = Distortion(), Gain()
        self.horn_drive, self.horn_gain = Distortion(), Gain()
        self.water = [LowpassFilter(), LowpassFilter()]
        self.water_gain = Gain()
        self.chorus = Chorus(rate_hz=1.2, centre_delay_ms=12)
        self.slap = Delay(delay_seconds=0.19)
        self.arena = Reverb(room_size=0.95, damping=0.3)
        self.boards = {
            # finiture delle voci
            "giant": Pedalboard([LowShelfFilter(180, 5), Reverb(room_size=0.35, wet_level=0.12, dry_level=0.9), Gain(-7)]),
            "demon": Pedalboard([self.demon_drive, self.demon_gain, LowShelfFilter(180, 4),
                                 Reverb(room_size=0.7, wet_level=0.18, dry_level=0.85)]),
            "alien": Pedalboard([self.phaser, Gain(4)]),
            "ghost": Pedalboard([HighpassFilter(180), Reverb(room_size=0.95, damping=0.2, wet_level=0.4, dry_level=0.6)]),
            # effetti
            "robot": Pedalboard([self.comb]),
            "distortion": Pedalboard([self.drive, self.drive_gain]),
            "bitcrush": Pedalboard([]),
            "bass": Pedalboard([self.shelf]),
            "handset": Pedalboard([HighpassFilter(400), HighpassFilter(400), self.phone_drive,
                                 LowpassFilter(3000), LowpassFilter(3000), self.phone_gain]),
            "megaphone": Pedalboard([HighpassFilter(550), HighpassFilter(550), self.horn_drive,
                                     LowpassFilter(4200), self.horn_gain,
                                     Delay(delay_seconds=0.045, feedback=0.2, mix=0.25)]),
            "underwater": Pedalboard([*self.water, Chorus(rate_hz=0.8, depth=0.6, mix=0.5), self.water_gain]),
            "chorus": Pedalboard([self.chorus]),
            "fan": Pedalboard([]),
            "echo": Pedalboard([self.delay]),
            "reverb": Pedalboard([self.reverb]),
            "stadium": Pedalboard([self.slap, self.arena]),
        }
        self.active: frozenset[str] = frozenset()
        self.last: tuple | None = None

    def _configure(self, active: frozenset[str], a: float):
        for name in active - self.active:  # niente code vecchie quando si riaccende
            if name in self.boards:
                self.boards[name].reset()
            if name in VOICES:
                for unit in (*self.pitches, self.spectral):
                    unit.reset()
        self.active = active
        self.drive.drive_db = 6 + 30 * a
        self.drive_gain.gain_db = -(3 + 12 * a)
        self.shelf.gain_db = 3 + 15 * a
        self.delay.feedback = 0.1 + 0.5 * a
        self.delay.mix = 0.1 + 0.4 * a
        self.reverb.room_size = 0.3 + 0.65 * a
        self.reverb.wet_level = 0.08 + 0.42 * a
        self.reverb.dry_level = 1 - 0.5 * a
        self.demon_drive.drive_db = 4 + 20 * a
        self.demon_gain.gain_db = -(9 + 14 * a)
        self.phone_drive.drive_db = 6 + 18 * a
        self.phone_gain.gain_db = -(2 + 7 * a)
        self.horn_drive.drive_db = 16 + 20 * a
        self.horn_gain.gain_db = -(7 + 8 * a)
        for f in self.water:
            f.cutoff_frequency_hz = 1200 - 850 * a
        self.water_gain.gain_db = 3 + 5 * a
        self.chorus.depth = 0.1 + 0.4 * a
        self.chorus.mix = 0.3 + 0.25 * a
        self.slap.feedback = 0.15 + 0.3 * a
        self.slap.mix = 0.12 + 0.25 * a
        self.arena.wet_level = 0.1 + 0.35 * a
        self.arena.dry_level = 0.95 - 0.45 * a

    def _wave(self, name: str, hz: float, n: int) -> np.ndarray:
        """Seno che continua da un blocco al successivo."""
        step = 2 * np.pi * hz / self.rate
        phase = self.phases.get(name, 0.0)
        self.phases[name] = (phase + step * n) % (2 * np.pi)
        return np.sin(phase + step * np.arange(n)).astype(np.float32)

    def _voice(self, name: str, x: np.ndarray, a: float) -> np.ndarray:
        """La voce scelta. Spostare l'altezza sposta anche il timbro: `formants` ne recupera una parte."""
        one, two = self.pitches
        match name:
            case "pitch_up":
                return one.process(x, 1 + 11 * a)
            case "pitch_down":
                return one.process(x, -(1 + 9 * a))
            case "woman":
                return self.spectral.formants(one.process(x, 3 + 6 * a), -(1 + 3.5 * a))
            case "man":
                return self.spectral.formants(one.process(x, -(2 + 6 * a)), 1 + 3.5 * a)
            case "child":
                return self.spectral.formants(one.process(x, 6 + 6 * a), -(2 + 2 * a))
            case "chipmunk":
                return one.process(x, 9 + 7 * a)
            case "giant":
                return one.process(x, -(6 + 7 * a))
            case "demon":
                return 0.6 * one.process(x, -(3 + 4 * a)) + 0.7 * two.process(x, -(8 + 6 * a))
            case "alien":
                y = one.process(x, 2 + 5 * a, 0.5 + a, 6)
                wet = 0.3 + 0.4 * a
                return y * (1 - wet) + y * self._wave(name, 180 + 160 * a, len(x)) * 1.5 * wet
            case "android":
                return self.spectral.vocoder(x, 80 + 80 * a)
            case "whisper":
                return self.spectral.vocoder(x, 0) * (1.1 + 0.5 * a)
            case "ghost":
                y = one.process(x, 1 + 2 * a, 0.5 + 1.5 * a, 3)
                return y * (1 - 0.6 * a) + self.spectral.vocoder(x, 0) * (0.3 + 0.5 * a)
            case "drunk":
                return one.process(x, -1.5 * a, 0.8 + 2.4 * a, 0.55)
            case "clones":
                spread = 0.5 + 4.5 * a
                return 0.6 * (x + one.process(x, spread) + two.process(x, -spread))
        return x

    def _crush(self, x: np.ndarray, a: float) -> np.ndarray:
        """Tiene un campione ogni `step` e arrotonda: il suono dei vecchi videogiochi."""
        step = round(4 + 14 * a)
        start = int(self.phases.get("bitcrush", 0)) % step  # campioni che mancano al prossimo prelievo
        source = np.concatenate([[self.held], x[start::step]])
        index = (np.arange(len(x)) - start) // step + 1
        self.phases["bitcrush"] = (start - len(x)) % step
        self.held = float(source[index[-1]])
        levels = 2 ** (8 - 2 * a)
        return (np.round(source[index] * levels) / levels).astype(np.float32)

    def process(self, x: np.ndarray, active: frozenset[str], amount: float) -> np.ndarray:
        if (active, amount) != self.last:
            self._configure(active, amount)
            self.last = (active, amount)
        if not active or not len(x):
            return x
        for name in VOICES:
            if name in active:
                x = self._voice(name, x, amount).astype(np.float32)
        for name, board in self.boards.items():
            if name not in active:
                continue
            if name == "robot":
                # modulazione ad anello: è lei a dare il timbro metallico
                wet = 0.5 + 0.5 * amount
                x = x * (1 - wet) + x * self._wave(name, 45 + 45 * amount, len(x)) * 1.4 * wet
            elif name == "bitcrush":
                x = self._crush(x, amount)
            elif name == "fan":
                blades = 0.5 + 0.5 * np.tanh(3 * self._wave(name, 7 + 9 * amount, len(x)))
                x = x * (1.15 - (0.45 + 0.5 * amount) * blades)
            if len(board):
                x = board.process(x[None, :], self.rate, buffer_size=len(x), reset=False)[0]
        return x
