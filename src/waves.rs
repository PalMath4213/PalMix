//! Forma d'onda dei suoni, per vedere quanto sono forti prima di farli sentire.
//!
//! I valori sono assoluti (non adattati al suono), così si confrontano tra loro. Quelli di
//! Myinstants si calcolano scaricando il file una volta sola: poi restano su disco.
use crate::decode::stream;
use crate::engine::Engine;
use crate::{online, paths};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const BARS: usize = 64;
/// Volume di ogni tratto: 0 = -42 dB o meno, 255 = -4 dB o più.
pub type Wave = [u8; BARS];

const MAX_BYTES: u64 = 3_000_000; // un'anteprima non vale uno scaricamento più grande
const KEEP: usize = 3000; // circa 500 KB
const CALM: Duration = Duration::from_millis(200); // scorrendo in fretta non si scarica niente
const BLOCK: usize = 128;

#[derive(Default)]
struct State {
    stored: Option<HashMap<String, Wave>>, // ciò che è su disco
    seen: HashMap<String, Option<Wave>>,   // nome -> forma d'onda; None = non riuscita
    queue: VecDeque<String>,
    at: Option<Instant>,
}

pub struct Waves {
    engine: Arc<Engine>,
    state: Mutex<State>,
    wake: Condvar,
    pub changes: AtomicU32, // cresce a ogni forma d'onda pronta
}

impl Waves {
    pub fn new(engine: Arc<Engine>) -> Arc<Self> {
        let waves = Arc::new(Waves { engine, state: Mutex::default(), wake: Condvar::new(), changes: AtomicU32::new(0) });
        for _ in 0..2 {
            let waves = waves.clone();
            std::thread::spawn(move || waves.work());
        }
        waves
    }

    /// Risponde subito: None se non c'è ancora.
    pub fn get(&self, name: &str) -> Option<Wave> {
        let mut s = self.state.lock().unwrap();
        s.seen.get(name).copied().flatten().or_else(|| if online::is_online(name) { stored(&mut s).get(name).copied() } else { None })
    }

    /// I suoni che si vedono adesso: prende il posto della richiesta precedente.
    pub fn want(&self, names: impl Iterator<Item = String>) {
        let mut s = self.state.lock().unwrap();
        s.queue = names.filter(|n| !s.seen.contains_key(n)).collect();
        s.at = Some(Instant::now());
        self.wake.notify_all();
    }

    /// Riprova quelle non riuscite; con `all` rilegge anche i file, che possono essere cambiati.
    pub fn forget(&self, all: bool) {
        self.state.lock().unwrap().seen.retain(|_, w| !all && w.is_some());
    }

    /// Aspetta che sia pronta. None se il suono non si legge.
    pub fn obtain(&self, name: &str) -> Option<Wave> {
        if let Some(w) = self.get(name) {
            return Some(w);
        }
        if self.state.lock().unwrap().seen.contains_key(name) {
            return None;
        }
        let result = self.compute(name);
        self.state.lock().unwrap().seen.insert(name.into(), result);
        self.changes.fetch_add(1, Relaxed);
        result
    }

    fn work(&self) {
        loop {
            let name = {
                let mut s = self.state.lock().unwrap();
                loop {
                    if s.queue.is_empty() {
                        s = self.wake.wait(s).unwrap();
                        continue;
                    }
                    let left = CALM.saturating_sub(s.at.map_or(CALM, |at| at.elapsed()));
                    if left.is_zero() {
                        break s.queue.pop_front().unwrap();
                    }
                    s = self.wake.wait_timeout(s, left).unwrap().0;
                }
            };
            // un file rovinato non deve fermare le altre
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.obtain(&name))).is_err() {
                self.state.lock().unwrap().seen.insert(name, None);
            }
        }
    }

    fn compute(&self, name: &str) -> Option<Wave> {
        let path = self.engine.sound_path(name);
        let key = match &path {
            None => name.to_string(),
            Some(p) => {
                let m = p.metadata().ok()?;
                let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
                format!("{name}?{}?{time}", m.len())
            }
        };
        if let Some(w) = stored(&mut self.state.lock().unwrap()).get(&key) {
            return Some(*w);
        }
        let data = match path {
            Some(p) => std::fs::read(p).ok()?,
            None if online::is_online(name) => online::download(name, MAX_BYTES).ok()?,
            None => return None,
        };
        let wave = measure(data, name)?;
        let mut s = self.state.lock().unwrap();
        stored(&mut s).insert(key.clone(), wave);
        let _ = std::fs::OpenOptions::new().append(true).create(true).open(paths::waves()).and_then(|mut f| f.write_all(line(&key, &wave).as_bytes()));
        Some(wave)
    }
}

fn line(key: &str, wave: &Wave) -> String {
    let hex: String = wave.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex} {}\n", online::encode(key, "/?"))
}

fn parse(line: &str) -> Option<(String, Wave)> {
    let (hex, key) = line.split_once(' ')?;
    if hex.len() != 2 * BARS || !hex.is_ascii() {
        return None;
    }
    let mut wave = [0; BARS];
    for (i, b) in wave.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some((online::decode(key), wave))
}

/// Il contenuto del file, letto alla prima richiesta e accorciato se è cresciuto troppo.
fn stored(s: &mut State) -> &mut HashMap<String, Wave> {
    s.stored.get_or_insert_with(|| {
        let text = std::fs::read_to_string(paths::waves()).unwrap_or_default();
        let mut lines: Vec<&str> = text.lines().collect();
        if lines.len() > KEEP {
            lines.drain(..lines.len() - KEEP / 2);
            let _ = std::fs::write(paths::waves(), lines.join("\n") + "\n");
        }
        if let Some(dir) = paths::waves().parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        lines.into_iter().filter_map(parse).collect()
    })
}

fn measure(data: Vec<u8>, name: &str) -> Option<Wave> {
    let extension = if name.to_lowercase().ends_with(".wav") { "wav" } else { "mp3" };
    let (mut blocks, mut sum, mut n) = (Vec::<f32>::new(), 0f32, 0);
    stream(data, extension, |_, frames| {
        for f in frames {
            sum += (f[0] * f[0] + f[1] * f[1]) * 0.5;
            n += 1;
            if n == BLOCK {
                blocks.push(sum / BLOCK as f32);
                (sum, n) = (0.0, 0);
            }
        }
        true
    }).ok()?;
    if n > 0 {
        blocks.push(sum / n as f32);
    }
    let len = blocks.len();
    (len > 0).then(|| std::array::from_fn(|i| {
        let from = i * len / BARS;
        let part = &blocks[from..((i + 1) * len / BARS).clamp(from + 1, len)];
        let db = 10.0 * (part.iter().sum::<f32>() / part.len() as f32).max(1e-9).log10();
        ((db + 42.0) / 38.0 * 255.0).clamp(0.0, 255.0) as u8
    }))
}

/// Volume complessivo: 1 normale, 2 forte, 3 fortissimo. Contano i tratti più forti.
pub fn loudness(wave: &Wave) -> i32 {
    let mut sorted = *wave;
    sorted.sort_unstable();
    match sorted[BARS * 3 / 4..].iter().map(|b| *b as u32).sum::<u32>() / (BARS as u32 / 4) {
        221.. => 3,   // da circa -9 dB
        188.. => 2, // da circa -14 dB
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(seconds: f32, volume: impl Fn(f32) -> f32) -> Vec<u8> {
        let n = (seconds * 8000.0) as u32;
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend((36 + n * 2).to_le_bytes());
        out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        out.extend(8000u32.to_le_bytes());
        out.extend(16000u32.to_le_bytes());
        out.extend(b"\x02\0\x10\0data");
        out.extend((n * 2).to_le_bytes());
        for i in 0..n {
            let t = i as f32 / 8000.0;
            out.extend((((t * 440.0 * std::f32::consts::TAU).sin() * volume(t)) * 32767.0).round().to_le_bytes_i16());
        }
        out
    }

    trait I16 {
        fn to_le_bytes_i16(self) -> [u8; 2];
    }
    impl I16 for f32 {
        fn to_le_bytes_i16(self) -> [u8; 2] {
            (self as i16).to_le_bytes()
        }
    }

    #[test]
    fn volume_is_absolute() {
        // un seno di ampiezza v vale 20 log v - 3 dB
        for (v, db, class) in [(1.0, -3.0, 3), (0.5, -9.0, 3), (0.3, -13.5, 2), (0.1, -23.0, 1), (0.02, -37.0, 1)] {
            let w = measure(wav(2.0, |_| v), "a.wav").unwrap();
            let expected = ((db + 42.0) / 38.0 * 255.0_f32).min(255.0);
            assert!((w[30] as f32 - expected).abs() < 6.0, "{v}: {} invece di {expected}", w[30]);
            assert_eq!(loudness(&w), class, "{v}");
        }
        let half = measure(wav(2.0, |t| if t < 1.0 { 0.0 } else { 0.5 }), "a.wav").unwrap();
        assert!(half[..31].iter().all(|b| *b == 0) && half[33..].iter().all(|b| *b > 200));
        assert!(measure(wav(0.05, |_| 0.5), "a.wav").is_some());
        assert!(measure(b"no".to_vec(), "a.mp3").is_none());
    }

    #[test]
    fn lines() {
        let w: Wave = std::array::from_fn(|i| i as u8 * 3);
        for key in ["/media/sounds/a.mp3", "è una\nprova%.wav?12?34"] {
            let l = line(key, &w);
            assert_eq!(l.matches('\n').count(), 1);
            assert_eq!(parse(l.trim_end()), Some((key.to_string(), w)));
        }
        assert_eq!(parse("zz a"), None);
    }
}
