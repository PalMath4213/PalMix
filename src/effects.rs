//! Effetti voce (mono), applicati solo al microfono.
//!
//! I riverberi, i filtri e il coro seguono gli stessi schemi di JUCE usati dalle versioni
//! precedenti di PalMix (tramite pedalboard), così le voci restano quelle di prima.
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// id, etichetta. Le voci si escludono a vicenda; gli effetti si sommano, in quest'ordine.
pub const VOICES: [(&str, &str); 14] = [
    ("pitch_up", "Voce acuta"),
    ("pitch_down", "Voce grave"),
    ("woman", "Donna"),
    ("man", "Uomo"),
    ("child", "Bambino"),
    ("chipmunk", "Scoiattolo"),
    ("giant", "Gigante"),
    ("demon", "Demone"),
    ("alien", "Alieno"),
    ("android", "Androide"),
    ("ghost", "Fantasma"),
    ("whisper", "Sussurro"),
    ("drunk", "Ubriaco"),
    ("clones", "Cloni"),
];
pub const EFFECTS: [(&str, &str); 12] = [
    ("robot", "Robot"),
    ("distortion", "Distorsione"),
    ("bitcrush", "8 bit"),
    ("bass", "Bass boost"),
    ("handset", "Telefono"),
    ("megaphone", "Megafono"),
    ("underwater", "Sott'acqua"),
    ("chorus", "Coro"),
    ("fan", "Ventilatore"),
    ("echo", "Eco"),
    ("reverb", "Riverbero"),
    ("stadium", "Stadio"),
];

/// Gli effetti accesi come bit: prima le voci, poi gli effetti. Si copia senza allocare.
pub type Mask = u32;

pub fn index_of(id: &str) -> Option<usize> {
    VOICES.iter().chain(&EFFECTS).position(|(k, _)| *k == id)
}

pub fn is_voice(id: &str) -> bool {
    VOICES.iter().any(|(k, _)| *k == id)
}

pub fn mask_of<S: AsRef<str>>(ids: &[S]) -> Mask {
    ids.iter().filter_map(|id| index_of(id.as_ref())).fold(0, |m, i| m | 1 << i)
}

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

// --- mattoni ------------------------------------------------------------------

/// Filtro del primo o secondo ordine in forma diretta trasposta.
#[derive(Clone, Default)]
struct Filter {
    c: [f32; 5],
    s: [f32; 2],
}

impl Filter {
    fn with(b: [f32; 3], a: [f32; 3]) -> Self {
        Filter { c: [b[0] / a[0], b[1] / a[0], b[2] / a[0], a[1] / a[0], a[2] / a[0]], s: [0.0; 2] }
    }
    fn low_pass(rate: f32, hz: f32) -> Self {
        let n = (PI * hz / rate).tan();
        Self::with([n, n, 0.0], [n + 1.0, n - 1.0, 0.0])
    }
    fn high_pass(rate: f32, hz: f32) -> Self {
        let n = (PI * hz / rate).tan();
        Self::with([1.0, -1.0, 0.0], [n + 1.0, n - 1.0, 0.0])
    }
    fn low_shelf(rate: f32, hz: f32, gain_db: f32) -> Self {
        let a = db(gain_db).sqrt();
        let (m, p) = (a - 1.0, a + 1.0);
        let w = TAU * hz / rate;
        let (cos, beta) = (w.cos(), w.sin() * a.sqrt() * std::f32::consts::SQRT_2);
        Self::with(
            [a * (p - m * cos + beta), a * 2.0 * (m - p * cos), a * (p - m * cos - beta)],
            [p + m * cos + beta, -2.0 * (m + p * cos), p + m * cos - beta],
        )
    }
    fn tune(&mut self, other: Filter) {
        self.c = other.c;
    }
    fn run(&mut self, x: &mut [f32]) {
        let [b0, b1, b2, a1, a2] = self.c;
        let [mut s1, mut s2] = self.s;
        for v in x {
            let i = *v;
            let o = b0 * i + s1;
            s1 = b1 * i - a1 * o + s2;
            s2 = b2 * i - a2 * o;
            *v = o;
        }
        self.s = [s1, s2];
    }
}

struct Delay {
    buf: Vec<f32>,
    pos: usize,
    feedback: f32,
    mix: f32,
}

impl Delay {
    fn new(rate: f32, seconds: f32, feedback: f32, mix: f32) -> Self {
        Delay { buf: vec![0.0; (rate as f64 * seconds as f64) as usize], pos: 0, feedback, mix }
    }
    fn reset(&mut self) {
        self.buf.fill(0.0);
    }
    fn run(&mut self, x: &mut [f32]) {
        for v in x {
            let late = self.buf[self.pos];
            self.buf[self.pos] = *v + self.feedback * late;
            self.pos = (self.pos + 1) % self.buf.len();
            *v = *v * (1.0 - self.mix) + late * self.mix;
        }
    }
}

/// Freeverb mono, con le proporzioni di JUCE.
struct Reverb {
    combs: Vec<(Vec<f32>, usize, f32)>,
    all: Vec<(Vec<f32>, usize)>,
    room: f32,
    damping: f32,
    wet: f32,
    dry: f32,
}

impl Reverb {
    fn new(rate: f32, room: f32, damping: f32, wet: f32, dry: f32) -> Self {
        let size = |n: usize| vec![0.0; rate as usize * n / 44100];
        Reverb {
            combs: [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617].map(|n| (size(n), 0, 0.0)).into(),
            all: [556, 441, 341, 225].map(|n| (size(n), 0)).into(),
            room, damping, wet, dry,
        }
    }
    fn reset(&mut self) {
        for (b, _, last) in &mut self.combs {
            b.fill(0.0);
            *last = 0.0;
        }
        for (b, _) in &mut self.all {
            b.fill(0.0);
        }
    }
    fn run(&mut self, x: &mut [f32]) {
        let (damp, feedback) = (self.damping * 0.4, self.room * 0.28 + 0.7);
        let (wet, dry) = (self.wet * 3.0, self.dry * 2.0);
        for v in x {
            // il minuscolo scarto evita i numeri denormali, lentissimi sui processori vecchi
            let input = *v * 0.015 + 1e-18;
            let mut out = 0.0;
            for (b, p, last) in &mut self.combs {
                let o = b[*p];
                *last = o * (1.0 - damp) + *last * damp;
                b[*p] = input + *last * feedback;
                *p += 1;
                if *p == b.len() {
                    *p = 0;
                }
                out += o;
            }
            for (b, p) in &mut self.all {
                let held = b[*p];
                b[*p] = out + held * 0.5;
                *p += 1;
                if *p == b.len() {
                    *p = 0;
                }
                out = held - out;
            }
            *v = out * wet + *v * dry;
        }
    }
}

struct Chorus {
    buf: Vec<f32>,
    pos: usize,
    phase: f32,
    step: f32,
    rate: f32,
    centre_ms: f32,
    depth: f32,
    mix: f32,
}

impl Chorus {
    fn new(rate: f32, hz: f32, centre_ms: f32, depth: f32, mix: f32) -> Self {
        Chorus { buf: vec![0.0; (rate * 0.12) as usize], pos: 0, phase: 0.0, step: TAU * hz / rate, rate, centre_ms, depth, mix }
    }
    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.phase = 0.0;
    }
    fn run(&mut self, x: &mut [f32]) {
        let n = self.buf.len();
        for v in x {
            let lfo = (self.phase - PI).sin() * self.depth * 0.5;
            self.phase = (self.phase + self.step) % TAU;
            let delay = (20.0 * lfo + self.centre_ms).max(1.0) * self.rate / 1000.0;
            self.buf[self.pos] = *v;
            let whole = delay as usize;
            let frac = delay - whole as f32;
            let a = self.buf[(self.pos + n - whole) % n];
            let b = self.buf[(self.pos + n - whole - 1) % n];
            self.pos = (self.pos + 1) % n;
            *v = *v * (1.0 - self.mix) + (a + frac * (b - a)) * self.mix;
        }
    }
}

struct Phaser {
    s: [f32; 6],
    g: f32,
    count: u32,
    phase: f32,
    rate: f32,
    last: f32,
}

impl Phaser {
    const HZ: f32 = 0.7;
    const DEPTH: f32 = 0.8;
    fn new(rate: f32) -> Self {
        Phaser { s: [0.0; 6], g: 0.0, count: 0, phase: 0.0, rate, last: 0.0 }
    }
    fn reset(&mut self) {
        *self = Self::new(self.rate);
    }
    fn run(&mut self, x: &mut [f32]) {
        let top = (0.49 * self.rate).min(20000.0);
        let span = (top / 20.0).log10();
        let centre = (1300f32 / 20.0).log10() / span;
        for v in x {
            if self.count == 0 {
                let lfo = (self.phase - PI).sin() * Self::DEPTH * 0.5;
                self.phase = (self.phase + TAU * Self::HZ * 4.0 / self.rate) % TAU;
                let hz = 20.0 * 10f32.powf((lfo + centre).clamp(0.0, 1.0) * span);
                let g = (PI * hz / self.rate).tan();
                self.g = g / (1.0 + g);
            }
            self.count = (self.count + 1) % 4;
            let mut y = *v - self.last;
            for s in &mut self.s {
                let d = self.g * (y - *s);
                let low = d + *s;
                *s = low + d;
                y = 2.0 * low - y;
            }
            self.last = y * 0.5;
            *v = 0.5 * *v + 0.5 * y;
        }
    }
}

fn drive(x: &mut [f32], drive_db: f32, gain_db: f32) {
    let (a, b) = (db(drive_db), db(gain_db));
    for v in x {
        *v = (*v * a).tanh() * b;
    }
}

fn gain(x: &mut [f32], gain_db: f32) {
    let g = db(gain_db);
    x.iter_mut().for_each(|v| *v *= g);
}

// --- altezza della voce ---------------------------------------------------------

/// Pitch shift nel dominio del tempo (tipo SOLA), latenza ~5-25 ms.
///
/// Legge il segnale a velocità diversa da quella di scrittura; quando il punto di lettura si
/// avvicina troppo ai bordi salta di un periodo della voce, scelto per autocorrelazione, con
/// una breve dissolvenza.
struct PitchShifter {
    rate: f32,
    buf: Vec<f32>,
    phase: f32,
    delay: f64, // distanza della lettura dalla scrittura, in campioni
}

impl PitchShifter {
    const CHUNK: usize = 128;
    const TEMPLATE: usize = 512;
    const LAG_MIN: i32 = 120; // 2,5-20 ms: periodi da 400 a 50 Hz a 48 kHz
    const LAG_MAX: i32 = 960;
    const SIZE: usize = 4096;

    fn new(rate: f32) -> Self {
        PitchShifter { rate, buf: vec![0.0; Self::SIZE], phase: 0.0, delay: 600.0 }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.phase = 0.0;
        self.delay = 600.0;
    }

    fn read(&self, pos: f64) -> f32 {
        let i = pos as usize;
        let frac = (pos - i as f64) as f32;
        self.buf[i] * (1.0 - frac) + self.buf[i + 1] * frac
    }

    /// Salto (in campioni) che allinea meglio la forma d'onda.
    fn best_lag(&self, pos: usize, back: bool, limit: i32, least: i32) -> i32 {
        let t = Self::TEMPLATE;
        let reference = &self.buf[pos - t..pos];
        let lo = Self::LAG_MIN.max(least);
        let hi = (lo + 1).max(Self::LAG_MAX.min(limit));
        let area = if back {
            &self.buf[pos - hi as usize - t..pos - lo as usize]
        } else {
            &self.buf[pos + lo as usize - t..pos + hi as usize]
        };
        let mut energy: f64 = area[..t].iter().map(|v| (*v as f64).powi(2)).sum();
        let (mut best, mut top) = (0, f64::MIN);
        for i in 0..=area.len() - t {
            let score = dot(&area[i..i + t], reference) as f64 / (energy + 1e-6).sqrt();
            if score > top {
                (best, top) = (i, score);
            }
            if i + t < area.len() {
                energy = (energy + (area[i + t] as f64).powi(2) - (area[i] as f64).powi(2)).max(0.0);
            }
        }
        if back { hi - best as i32 } else { lo + best as i32 }
    }

    /// `wobble` e `hz`: ampiezza (semitoni) e velocità dell'oscillazione di altezza.
    fn run(&mut self, x: &mut [f32], semitones: f32, wobble: f32, hz: f32) {
        for part in x.chunks_mut(Self::CHUNK) {
            let shift = semitones + wobble * self.phase.sin();
            self.phase = (self.phase + TAU * hz * part.len() as f32 / self.rate) % TAU;
            self.chunk(part, 2f64.powf(shift as f64 / 12.0));
        }
    }

    fn chunk(&mut self, x: &mut [f32], ratio: f64) {
        let (len, size) = (x.len(), Self::SIZE);
        let n = len as f64;
        self.buf.copy_within(len.., 0);
        self.buf[size - len..].copy_from_slice(x);
        self.delay += n;
        let need = ratio * n + 3.0;
        let pos = size as f64 - self.delay;
        let mut jump = 0;
        let margin = need.max(2.0 * need - n + ratio * n); // sotto questa distanza il blocco dopo non basterebbe
        if self.delay < margin {
            // troppo vicini: salta indietro, mai meno di quanto si consuma in un blocco
            jump = -self.best_lag(pos as usize, true, Self::LAG_MAX, ((ratio - 1.0) * n) as i32 + 2);
        } else if self.delay > Self::LAG_MAX as f64 + margin + n {
            jump = self.best_lag(pos as usize, false, (self.delay - margin) as i32, 0);
        }
        for (i, v) in x.iter_mut().enumerate() {
            let at = pos + ratio * i as f64;
            *v = self.read(at);
            if jump != 0 {
                let fade = i as f32 / (len.max(2) - 1) as f32;
                *v = *v * (1.0 - fade) + self.read(at + jump as f64) * fade;
            }
        }
        self.delay -= ratio * n + jump as f64;
    }
}

/// Prodotto scalare a gruppi di 8: il compilatore lo trasforma in istruzioni vettoriali.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = [0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            sum[i] += x[i] * y[i];
        }
    }
    sum.iter().sum()
}

// --- timbro -----------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Shape {
    Formants(f32), // semitoni: sposta il timbro senza toccare l'altezza
    Vocoder(f32),  // Hz: le corde vocali diventano un ronzio fisso (0 = solo fiato)
}

/// Elabora la voce per spettri sovrapposti, separando timbro (inviluppo) e altezza.
/// Latenza fissa di SIZE campioni, circa 21 ms.
struct Spectral {
    rate: f32,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    tail: Vec<f32>,
    ready: Vec<f32>, // ultimi HOP campioni pronti, scambiati uno a uno con quelli in arrivo
    fresh: Vec<f32>,
    at: usize,
    phase: f64,
    seed: u32,
    time: Vec<f32>,
    spectrum: Vec<Complex32>,
    out: Vec<Complex32>,
    bins: Vec<Complex32>,
    envelope: Vec<f32>,
    scratch: Vec<Complex32>,
}

impl Spectral {
    const SIZE: usize = 1024;
    const HOP: usize = 256;
    const LIFTER: usize = 44; // coefficienti cepstrali tenuti: descrivono la bocca, non le corde vocali

    fn new(rate: f32) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let (forward, inverse) = (planner.plan_fft_forward(Self::SIZE), planner.plan_fft_inverse(Self::SIZE));
        let scratch = forward.get_scratch_len().max(inverse.get_scratch_len());
        let half = Self::SIZE / 2 + 1;
        let zero = Complex32::new(0.0, 0.0);
        Spectral {
            rate, forward, inverse,
            window: (0..Self::SIZE).map(|i| (0.5 - 0.5 * (TAU * i as f32 / Self::SIZE as f32).cos()).sqrt()).collect(),
            input: vec![0.0; Self::SIZE], tail: vec![0.0; Self::SIZE], ready: vec![0.0; Self::HOP], fresh: vec![0.0; Self::HOP],
            at: 0, phase: 0.0, seed: 0x9E37_79B9, time: vec![0.0; Self::SIZE], spectrum: vec![zero; half], out: vec![zero; half],
            bins: vec![zero; half], envelope: vec![0.0; half], scratch: vec![zero; scratch],
        }
    }

    fn reset(&mut self) {
        for b in [&mut self.input, &mut self.tail, &mut self.ready, &mut self.fresh] {
            b.fill(0.0);
        }
        self.at = 0;
        self.phase = 0.0;
    }

    /// Rumore gaussiano (approssimato sommando numeri uniformi).
    fn noise(&mut self) -> f32 {
        let mut sum = 0.0;
        for _ in 0..4 {
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 17;
            self.seed ^= self.seed << 5;
            sum += self.seed as f32 / u32::MAX as f32 - 0.5;
        }
        sum * 1.732_050_8
    }

    fn run(&mut self, x: &mut [f32], shape: Shape) {
        for v in x {
            self.fresh[self.at] = *v;
            *v = self.ready[self.at];
            self.at += 1;
            if self.at == Self::HOP {
                self.at = 0;
                self.frame(shape);
            }
        }
    }

    fn frame(&mut self, shape: Shape) {
        let size = Self::SIZE;
        self.input.copy_within(Self::HOP.., 0);
        self.input[size - Self::HOP..].copy_from_slice(&self.fresh);
        for i in 0..size {
            self.time[i] = self.input[i] * self.window[i];
        }
        let _ = self.forward.process_with_scratch(&mut self.time, &mut self.spectrum, &mut self.scratch);
        self.find_envelope();
        match shape {
            Shape::Formants(semitones) => self.move_formants(2f32.powf(semitones / 12.0)),
            Shape::Vocoder(hz) => self.replace_cords(hz),
        }
        self.out[0].im = 0.0;
        self.out[size / 2].im = 0.0;
        let _ = self.inverse.process_with_scratch(&mut self.out, &mut self.time, &mut self.scratch);
        for i in 0..size {
            self.tail[i] += self.time[i] * self.window[i] * 0.5 / size as f32;
        }
        self.ready.copy_from_slice(&self.tail[..Self::HOP]);
        self.tail.copy_within(Self::HOP.., 0);
        self.tail[size - Self::HOP..].fill(0.0);
    }

    /// Logaritmo dell'inviluppo spettrale.
    fn find_envelope(&mut self) {
        for (b, s) in self.bins.iter_mut().zip(&self.spectrum) {
            *b = Complex32::new((s.norm() + 1e-5).ln(), 0.0);
        }
        let _ = self.inverse.process_with_scratch(&mut self.bins, &mut self.time, &mut self.scratch);
        self.time[Self::LIFTER..Self::SIZE - Self::LIFTER + 1].fill(0.0);
        let _ = self.forward.process_with_scratch(&mut self.time, &mut self.bins, &mut self.scratch);
        for (e, b) in self.envelope.iter_mut().zip(&self.bins) {
            *e = b.re / Self::SIZE as f32;
        }
    }

    fn move_formants(&mut self, ratio: f32) {
        let last = self.envelope.len() - 1;
        for i in 0..=last {
            let at = i as f32 / ratio;
            let k = at as usize;
            let target = if k >= last { self.envelope[last] } else {
                self.envelope[k] + (self.envelope[k + 1] - self.envelope[k]) * (at - k as f32)
            };
            self.out[i] = self.spectrum[i] * (target - self.envelope[i]).clamp(-3.0, 2.0).exp();
        }
    }

    fn replace_cords(&mut self, hz: f32) {
        let size = Self::SIZE;
        let (mut total, mut high) = (0f32, 0f32);
        for (i, s) in self.spectrum.iter().enumerate() {
            let p = s.norm_sqr();
            total += p;
            if i as f32 * self.rate / size as f32 > 3500.0 {
                high += p;
            }
        }
        // "s" ed "f" restano fruscii, altrimenti non si capiscono
        let hiss = high / (total + 1e-9);
        let step = (hz / self.rate) as f64;
        let mut whole = self.phase.floor();
        for i in 0..size {
            let noise = self.noise();
            self.time[i] = self.window[i] * if hz > 0.0 {
                let cycle = (self.phase + step * i as f64).floor();
                let pulse = if cycle > whole { (self.rate / hz).sqrt() } else { 0.0 };
                whole = cycle;
                pulse * (1.0 - hiss) + noise * (0.04 + hiss)
            } else {
                noise
            };
        }
        self.phase = (self.phase + step * Self::HOP as f64) % 1.0;
        let _ = self.forward.process_with_scratch(&mut self.time, &mut self.out, &mut self.scratch);
        let mut power = 0f32;
        for (o, e) in self.out.iter_mut().zip(&self.envelope) {
            *o *= e.exp();
            power += o.norm_sqr();
        }
        let level = (total / (power + 1e-9)).sqrt();
        self.out.iter_mut().for_each(|o| *o *= level);
    }
}

// --- insieme -------------------------------------------------------------------------

pub struct VoiceFx {
    rate: f32,
    one: PitchShifter,
    two: PitchShifter,
    spectral: Spectral,
    phases: [f64; 32],
    held: f32,        // ultimo campione tenuto da "8 bit"
    crush_wait: usize, // campioni che mancano al prossimo prelievo
    copy: Vec<f32>,
    copy2: Vec<f32>,
    // finiture delle voci
    giant_shelf: Filter,
    giant_room: Reverb,
    demon_shelf: Filter,
    demon_room: Reverb,
    phaser: Phaser,
    ghost_cut: Filter,
    ghost_room: Reverb,
    // effetti
    comb: Delay,
    shelf: Filter,
    phone: [Filter; 4],
    horn: [Filter; 3],
    horn_echo: Delay,
    water: [Filter; 2],
    water_chorus: Chorus,
    chorus: Chorus,
    echo: Delay,
    reverb: Reverb,
    slap: Delay,
    arena: Reverb,
    active: Mask,
    last: Option<(Mask, f32)>,
}

impl VoiceFx {
    pub fn new(rate: u32) -> Self {
        let r = rate as f32;
        VoiceFx {
            rate: r,
            one: PitchShifter::new(r),
            two: PitchShifter::new(r),
            spectral: Spectral::new(r),
            phases: [0.0; 32],
            held: 0.0,
            crush_wait: 0,
            copy: Vec::with_capacity(8192),
            copy2: Vec::with_capacity(8192),
            giant_shelf: Filter::low_shelf(r, 180.0, 5.0),
            giant_room: Reverb::new(r, 0.35, 0.5, 0.12, 0.9),
            demon_shelf: Filter::low_shelf(r, 180.0, 4.0),
            demon_room: Reverb::new(r, 0.7, 0.5, 0.18, 0.85),
            phaser: Phaser::new(r),
            ghost_cut: Filter::high_pass(r, 180.0),
            ghost_room: Reverb::new(r, 0.95, 0.2, 0.4, 0.6),
            comb: Delay::new(r, 0.009, 0.5, 0.4),
            shelf: Filter::low_shelf(r, 160.0, 10.0),
            phone: [Filter::high_pass(r, 400.0), Filter::high_pass(r, 400.0), Filter::low_pass(r, 3000.0), Filter::low_pass(r, 3000.0)],
            horn: [Filter::high_pass(r, 550.0), Filter::high_pass(r, 550.0), Filter::low_pass(r, 4200.0)],
            horn_echo: Delay::new(r, 0.045, 0.2, 0.25),
            water: [Filter::low_pass(r, 800.0), Filter::low_pass(r, 800.0)],
            water_chorus: Chorus::new(r, 0.8, 7.0, 0.6, 0.5),
            chorus: Chorus::new(r, 1.2, 12.0, 0.3, 0.4),
            echo: Delay::new(r, 0.28, 0.3, 0.3),
            reverb: Reverb::new(r, 0.5, 0.5, 0.33, 0.4),
            slap: Delay::new(r, 0.19, 0.3, 0.25),
            arena: Reverb::new(r, 0.95, 0.3, 0.3, 0.6),
            active: 0,
            last: None,
        }
    }

    fn configure(&mut self, active: Mask, a: f32) {
        let new = active & !self.active; // niente code vecchie quando si riaccende
        let voices = (1 << VOICES.len()) - 1;
        if new & voices != 0 {
            self.one.reset();
            self.two.reset();
            self.spectral.reset();
        }
        for (i, (id, _)) in VOICES.iter().chain(&EFFECTS).enumerate() {
            if new & (1 << i) == 0 {
                continue;
            }
            match *id {
                "giant" => self.giant_room.reset(),
                "demon" => self.demon_room.reset(),
                "alien" => self.phaser.reset(),
                "ghost" => self.ghost_room.reset(),
                "robot" => self.comb.reset(),
                "megaphone" => self.horn_echo.reset(),
                "underwater" => self.water_chorus.reset(),
                "chorus" => self.chorus.reset(),
                "echo" => self.echo.reset(),
                "reverb" => self.reverb.reset(),
                "stadium" => {
                    self.slap.reset();
                    self.arena.reset();
                }
                _ => {}
            }
        }
        self.active = active;
        self.shelf.tune(Filter::low_shelf(self.rate, 160.0, 3.0 + 15.0 * a));
        for f in &mut self.water {
            f.tune(Filter::low_pass(self.rate, 1200.0 - 850.0 * a));
        }
        self.chorus.depth = 0.1 + 0.4 * a;
        self.chorus.mix = 0.3 + 0.25 * a;
        self.echo.feedback = 0.1 + 0.5 * a;
        self.echo.mix = 0.1 + 0.4 * a;
        self.reverb.room = 0.3 + 0.65 * a;
        self.reverb.wet = 0.08 + 0.42 * a;
        self.reverb.dry = 1.0 - 0.5 * a;
        self.slap.feedback = 0.15 + 0.3 * a;
        self.slap.mix = 0.12 + 0.25 * a;
        self.arena.wet = 0.1 + 0.35 * a;
        self.arena.dry = 0.95 - 0.45 * a;
    }

    /// Moltiplica per un seno che continua da un blocco al successivo.
    fn ring(&mut self, slot: usize, x: &mut [f32], hz: f32, f: impl Fn(f32, f32) -> f32) {
        let whole = std::f64::consts::TAU;
        let step = whole * hz as f64 / self.rate as f64;
        let mut phase = self.phases[slot];
        for v in x {
            *v = f(*v, phase.sin() as f32);
            phase += step;
            if phase > whole {
                phase -= whole;
            }
        }
        self.phases[slot] = phase;
    }

    fn keep(copy: &mut Vec<f32>, x: &[f32]) {
        copy.clear();
        copy.extend_from_slice(x);
    }

    /// La voce scelta. Spostare l'altezza sposta anche il timbro: `Formants` ne recupera una parte.
    fn voice(&mut self, slot: usize, x: &mut [f32], a: f32) {
        use Shape::*;
        match VOICES[slot].0 {
            "pitch_up" => self.one.run(x, 1.0 + 11.0 * a, 0.0, 0.0),
            "pitch_down" => self.one.run(x, -(1.0 + 9.0 * a), 0.0, 0.0),
            "woman" => {
                self.one.run(x, 3.0 + 6.0 * a, 0.0, 0.0);
                self.spectral.run(x, Formants(-(1.0 + 3.5 * a)));
            }
            "man" => {
                self.one.run(x, -(2.0 + 6.0 * a), 0.0, 0.0);
                self.spectral.run(x, Formants(1.0 + 3.5 * a));
            }
            "child" => {
                self.one.run(x, 6.0 + 6.0 * a, 0.0, 0.0);
                self.spectral.run(x, Formants(-(2.0 + 2.0 * a)));
            }
            "chipmunk" => self.one.run(x, 9.0 + 7.0 * a, 0.0, 0.0),
            "giant" => {
                self.one.run(x, -(6.0 + 7.0 * a), 0.0, 0.0);
                self.giant_shelf.run(x);
                self.giant_room.run(x);
                gain(x, -7.0);
            }
            "demon" => {
                Self::keep(&mut self.copy, x);
                self.one.run(x, -(3.0 + 4.0 * a), 0.0, 0.0);
                self.two.run(&mut self.copy, -(8.0 + 6.0 * a), 0.0, 0.0);
                for (v, w) in x.iter_mut().zip(&self.copy) {
                    *v = 0.6 * *v + 0.7 * w;
                }
                drive(x, 4.0 + 20.0 * a, -(9.0 + 14.0 * a));
                self.demon_shelf.run(x);
                self.demon_room.run(x);
            }
            "alien" => {
                self.one.run(x, 2.0 + 5.0 * a, 0.5 + a, 6.0);
                let wet = 0.3 + 0.4 * a;
                self.ring(slot, x, 180.0 + 160.0 * a, |v, s| v * (1.0 - wet) + v * s * 1.5 * wet);
                self.phaser.run(x);
                gain(x, 4.0);
            }
            "android" => self.spectral.run(x, Vocoder(80.0 + 80.0 * a)),
            "whisper" => {
                self.spectral.run(x, Vocoder(0.0));
                x.iter_mut().for_each(|v| *v *= 1.1 + 0.5 * a);
            }
            "ghost" => {
                Self::keep(&mut self.copy, x);
                self.one.run(x, 1.0 + 2.0 * a, 0.5 + 1.5 * a, 3.0);
                self.spectral.run(&mut self.copy, Vocoder(0.0));
                for (v, w) in x.iter_mut().zip(&self.copy) {
                    *v = *v * (1.0 - 0.6 * a) + w * (0.3 + 0.5 * a);
                }
                self.ghost_cut.run(x);
                self.ghost_room.run(x);
            }
            "drunk" => self.one.run(x, -1.5 * a, 0.8 + 2.4 * a, 0.55),
            "clones" => {
                let spread = 0.5 + 4.5 * a;
                Self::keep(&mut self.copy, x);
                Self::keep(&mut self.copy2, x);
                self.one.run(&mut self.copy, spread, 0.0, 0.0);
                self.two.run(&mut self.copy2, -spread, 0.0, 0.0);
                for (i, v) in x.iter_mut().enumerate() {
                    *v = 0.6 * (*v + self.copy[i] + self.copy2[i]);
                }
            }
            _ => {}
        }
    }

    fn effect(&mut self, i: usize, x: &mut [f32], a: f32) {
        let slot = VOICES.len() + i;
        match EFFECTS[i].0 {
            "robot" => {
                // modulazione ad anello: è lei a dare il timbro metallico
                let wet = 0.5 + 0.5 * a;
                self.ring(slot, x, 45.0 + 45.0 * a, |v, s| v * (1.0 - wet) + v * s * 1.4 * wet);
                self.comb.run(x);
            }
            "distortion" => drive(x, 6.0 + 30.0 * a, -(3.0 + 12.0 * a)),
            "bitcrush" => {
                // tiene un campione ogni tanto e arrotonda: il suono dei vecchi videogiochi
                let step = (4.0 + 14.0 * a).round_ties_even() as usize;
                let levels = 2f32.powf(8.0 - 2.0 * a);
                self.crush_wait %= step;
                for v in x {
                    if self.crush_wait == 0 {
                        self.held = *v;
                        self.crush_wait = step;
                    }
                    self.crush_wait -= 1;
                    *v = (self.held * levels).round_ties_even() / levels;
                }
            }
            "bass" => self.shelf.run(x),
            "handset" => {
                self.phone[0].run(x);
                self.phone[1].run(x);
                drive(x, 6.0 + 18.0 * a, 0.0);
                self.phone[2].run(x);
                self.phone[3].run(x);
                gain(x, -(2.0 + 7.0 * a));
            }
            "megaphone" => {
                self.horn[0].run(x);
                self.horn[1].run(x);
                drive(x, 16.0 + 20.0 * a, 0.0);
                self.horn[2].run(x);
                gain(x, -(7.0 + 8.0 * a));
                self.horn_echo.run(x);
            }
            "underwater" => {
                self.water.iter_mut().for_each(|f| f.run(x));
                self.water_chorus.run(x);
                gain(x, 3.0 + 5.0 * a);
            }
            "chorus" => self.chorus.run(x),
            "fan" => self.ring(slot, x, 7.0 + 9.0 * a, |v, s| v * (1.15 - (0.45 + 0.5 * a) * (0.5 + 0.5 * (3.0 * s).tanh()))),
            "echo" => self.echo.run(x),
            "reverb" => self.reverb.run(x),
            "stadium" => {
                self.slap.run(x);
                self.arena.run(x);
            }
            _ => {}
        }
    }

    pub fn process(&mut self, x: &mut [f32], active: Mask, amount: f32) {
        if self.last != Some((active, amount)) {
            self.configure(active, amount);
            self.last = Some((active, amount));
        }
        for i in 0..VOICES.len() {
            if active & (1 << i) != 0 {
                self.voice(i, x, amount);
            }
        }
        for i in 0..EFFECTS.len() {
            if active & (1 << (VOICES.len() + i)) != 0 {
                self.effect(i, x, amount);
            }
        }
    }
}
