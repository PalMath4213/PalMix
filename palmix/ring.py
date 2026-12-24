"""Ponte tra due flussi audio con clock diversi (serve su Windows)."""
import threading

import numpy as np


class Ring:
    """Buffer stereo che segue la deriva dei clock variando di poco la velocità
    di lettura, così non si svuota né accumula ritardo."""

    def __init__(self, rate_in: int, rate_out: int, target_ms: float):
        self.base = rate_in / rate_out
        self.target = target_ms * rate_in / 1000
        self.size = max(int(self.target * 8), rate_in // 2)
        self.buf = np.zeros((2, self.size), np.float32)
        self.lock = threading.Lock()
        self.w = 0
        self.r = 0.0
        self.average = self.target
        self.ready = False
        self.gaps = 0

    def write(self, x: np.ndarray):
        """x: (2, n)"""
        x = x[:, -self.size:]
        with self.lock:
            i = np.arange(self.w, self.w + x.shape[1]) % self.size
            self.buf[:, i] = x
            self.w += x.shape[1]
            if self.w - self.r > self.target * 4:  # troppo indietro: recupera
                self.r = self.w - self.target
                self.average = self.target

    def read(self, n: int) -> np.ndarray:
        with self.lock:
            fill = self.w - self.r
            if not self.ready:
                if fill < self.target:
                    return np.zeros((2, n), np.float32)
                self.ready, self.average = True, fill
            self.average += 0.02 * (fill - self.average)
            error = (self.average - self.target) / self.target
            ratio = self.base * (1 + min(0.005, max(-0.005, error * 0.01)))
            if fill < ratio * n + 2:
                self.ready = False
                self.gaps += 1
                return np.zeros((2, n), np.float32)
            pos = self.r + ratio * np.arange(n)
            i = pos.astype(np.int64)
            frac = (pos - i).astype(np.float32)
            self.r += ratio * n
            return self.buf[:, i % self.size] * (1 - frac) + self.buf[:, (i + 1) % self.size] * frac
