//! Mixer e soundboard. Non sa nulla di dispositivi: quelli sono nei backend.
//!
//!     mic --> antirumore --> effetti --+
//!     app -----------------------------+--> limiter --> microfono virtuale
//!     suoni ---------------------------+
//!       +--> monitor --> cuffie (se attivo; anche la propria voce, se richiesto)
use crate::backend::Backend;
use crate::decode::{decode, DecodeError, MAX_SECONDS};
use crate::denoise::{self, Full, Light};
use crate::effects::{mask_of, Mask, VoiceFx};
use crate::i18n::{t, tf};
use crate::online;
use crate::settings::Settings;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const CACHE_BYTES: usize = 40_000_000; // circa 3 minuti e mezzo di audio decodificato

/// Ciò che serve al callback audio, copiato dalle impostazioni a ogni modifica.
#[derive(Clone, Copy, Default)]
pub struct Params {
    mic_vol: f32,
    pc_vol: f32,
    sb_vol: f32,
    mic_muted: bool,
    pc_muted: bool,
    bypass: bool,
    monitor: bool,
    hear: bool,
    light: bool,
    full: bool,
    effects: Mask,
    intensity: f32,
}

impl Params {
    fn of(s: &Settings) -> Self {
        let full = s.denoise && s.denoise_model == "full";
        Params {
            mic_vol: s.mic_vol, pc_vol: s.pc_vol, sb_vol: s.sb_vol,
            mic_muted: s.mic_muted, pc_muted: s.pc_muted, bypass: s.bypass, monitor: s.monitor, hear: s.hear,
            light: s.denoise && !full, full, effects: mask_of(&s.effects), intensity: s.intensity,
        }
    }
}

/// Un suono in riproduzione, condiviso tra il mixer e il resto dell'app.
pub struct Player {
    data: Arc<Vec<[i16; 2]>>,
    pos: AtomicUsize,
    done: AtomicBool,
}

pub const CHANNELS: [&str; 4] = ["mic", "pc", "sb", "out"];

/// Valori scambiati con il callback senza mai bloccarlo.
#[derive(Default)]
pub struct Shared {
    params: Mutex<Params>,
    full: Mutex<Option<Arc<Full>>>,
    levels: [AtomicU32; 4],
    running: AtomicBool,
    lost: Mutex<String>,
    warning: Mutex<String>, // problema che non ferma il mixer
}

impl Shared {
    pub fn levels(&self) -> [f32; 4] {
        std::array::from_fn(|i| f32::from_bits(self.levels[i].load(Relaxed)))
    }

    pub fn warn(&self, text: String) {
        *self.warning.lock().unwrap() = text;
    }

    /// Il sistema ha chiuso l'audio.
    pub fn lost(&self, reason: String) {
        *self.lost.lock().unwrap() = reason;
        self.running.store(false, Relaxed);
    }
}

// --- callback in tempo reale ---------------------------------------------------------

pub struct Mixer {
    shared: Arc<Shared>,
    params: Params,
    incoming: Receiver<Arc<Player>>,
    players: Vec<Arc<Player>>,
    fx: VoiceFx,
    light: Option<Box<Light>>,
    full: Option<Arc<Full>>,
    gains: [f32; 4], // mic, pc, suoni, propria voce
    levels: [f32; 4],
    mic: Vec<f32>,
}

pub type Out<'a> = [&'a mut [f32]; 4]; // uscita e monitor, sinistra e destra

impl Mixer {
    fn new(shared: Arc<Shared>, incoming: Receiver<Arc<Player>>, rate: u32) -> Self {
        Mixer {
            params: { let p = *shared.params.lock().unwrap(); p }, shared, incoming, players: Vec::with_capacity(64), fx: VoiceFx::new(rate),
            light: (rate == denoise::RATE).then(|| Box::new(Light::new())), full: None,
            // i volumi partono da zero: al primo blocco si alzano senza scatti
            gains: [0.0; 4], levels: [0.0; 4], mic: vec![0.0; 16384],
        }
    }

    pub fn render(&mut self, mic: [&[f32]; 2], pc: [&[f32]; 2], out: Out) {
        let n = out[0].len();
        if let Ok(p) = self.shared.params.try_lock() {
            self.params = *p;
        }
        if let Ok(f) = self.shared.full.try_lock() {
            self.full.clone_from(&f);
        }
        while let Ok(p) = self.incoming.try_recv() {
            self.players.push(p);
        }
        let p = self.params;

        let mut buffer = std::mem::take(&mut self.mic);
        buffer.resize(buffer.len().max(n), 0.0);
        let voice = &mut buffer[..n];
        for i in 0..n {
            voice[i] = (mic[0][i] + mic[1][i]) * 0.5;
        }
        // prima degli effetti: la rete riconosce solo voci normali
        if let Some(l) = &mut self.light {
            l.process(voice, p.light);
        }
        if let Some(f) = &self.full {
            f.process(voice, p.full);
        }
        self.fx.process(voice, if p.bypass { 0 } else { p.effects }, p.intensity);

        let target = [
            if p.mic_muted { 0.0 } else { p.mic_vol },
            if p.bypass || p.pc_muted { 0.0 } else { p.pc_vol },
            p.sb_vol,
            if p.hear { p.mic_vol } else { 0.0 }, // anche a microfono muto: si prova una voce senza farla sentire
        ];
        let step: [f32; 4] = std::array::from_fn(|i| (target[i] - self.gains[i]) / n.max(1) as f32);
        let from = self.gains;
        self.gains = target;

        let [out_l, out_r, mon_l, mon_r] = out;
        mon_l.fill(0.0);
        mon_r.fill(0.0);
        self.players.retain(|player| {
            if player.done.load(Relaxed) {
                return false;
            }
            let pos = player.pos.load(Relaxed);
            let part = &player.data[pos.min(player.data.len())..(pos + n).min(player.data.len())];
            for (i, s) in part.iter().enumerate() {
                mon_l[i] += s[0] as f32 * (1.0 / 32767.0);
                mon_r[i] += s[1] as f32 * (1.0 / 32767.0);
            }
            player.pos.store(pos + n, Relaxed);
            let more = pos + n < player.data.len();
            if !more {
                player.done.store(true, Relaxed);
            }
            more
        });

        let mut peak = [0f32; 4];
        for i in 0..n {
            let g: [f32; 4] = std::array::from_fn(|k| from[k] + step[k] * i as f32); // rampa: niente click
            let (m, own) = (voice[i] * g[0], voice[i] * g[3]);
            let (pl, pr) = (pc[0][i] * g[1], pc[1][i] * g[1]);
            let (sl, sr) = (mon_l[i] * g[2], mon_r[i] * g[2]);
            let (bl, br) = if p.bypass { (0.0, 0.0) } else { (sl, sr) };
            (out_l[i], out_r[i]) = (soft_limit(m + pl + bl), soft_limit(m + pr + br));
            let (hl, hr) = if p.monitor { (sl, sr) } else { (0.0, 0.0) };
            (mon_l[i], mon_r[i]) = (soft_limit(hl + own), soft_limit(hr + own));
            peak[0] = peak[0].max(m.abs());
            peak[1] = peak[1].max(pl.abs()).max(pr.abs());
            peak[2] = peak[2].max(sl.abs()).max(sr.abs());
            peak[3] = peak[3].max(out_l[i].abs()).max(out_r[i].abs());
        }
        let fall = 0.5f32.powf(n as f32 / 7200.0); // si dimezza ogni 150 ms
        for (i, peak) in peak.into_iter().enumerate() {
            self.levels[i] = peak.max(self.levels[i] * fall);
            self.shared.levels[i].store(self.levels[i].to_bits(), Relaxed);
        }
        self.mic = buffer;
    }
}

/// Trasparente fino a 0,8, poi comprime dolcemente senza superare 1.
fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh()) }
}

// --- comando -------------------------------------------------------------------------

#[derive(Default)]
struct Board {
    playing: Vec<(String, Arc<Player>)>,
    loading: HashMap<String, u64>,
}

#[derive(PartialEq, Clone)]
struct CacheKey(String, Option<SystemTime>, u32);

pub struct Engine {
    sounds_dir: PathBuf,
    pub shared: Arc<Shared>,
    pub backend: Mutex<Backend>,
    pub xruns: Arc<AtomicU32>,
    rate: AtomicU32,
    files: Mutex<BTreeMap<String, PathBuf>>,
    cache: Mutex<VecDeque<(CacheKey, Arc<Vec<[i16; 2]>>)>>,
    board: Mutex<Board>,
    outgoing: Mutex<Option<Sender<Arc<Player>>>>,
    tokens: AtomicU64,
    notice: Mutex<String>, // ultimo problema con un suono
    denoise_error: Mutex<String>,
}

impl Engine {
    pub fn new(sounds_dir: PathBuf) -> Arc<Self> {
        let shared = Arc::<Shared>::default();
        let xruns = Arc::new(AtomicU32::new(0));
        Arc::new(Engine {
            sounds_dir, backend: Mutex::new(Backend::new(shared.clone(), xruns.clone())), shared, xruns,
            rate: AtomicU32::new(48000), files: Mutex::default(), cache: Mutex::default(), board: Mutex::default(),
            outgoing: Mutex::default(), tokens: AtomicU64::new(1), notice: Mutex::default(), denoise_error: Mutex::default(),
        })
    }

    pub fn running(&self) -> bool {
        self.shared.running.load(Relaxed)
    }

    pub fn start(&self, settings: &Settings) -> Result<(), String> {
        let mut backend = self.backend.lock().unwrap();
        if self.running() {
            return Ok(());
        }
        self.shared.lost.lock().unwrap().clear();
        self.stop_sounds(None);
        let result = (|| {
            let rate = backend.open()?;
            self.rate.store(rate, Relaxed);
            self.apply(settings);
            let (sender, receiver) = channel();
            *self.outgoing.lock().unwrap() = Some(sender);
            backend.run(Mixer::new(self.shared.clone(), receiver, rate), settings)
        })();
        match &result {
            Ok(()) => self.shared.running.store(true, Relaxed),
            Err(_) => backend.close(),
        }
        result
    }

    pub fn stop(&self) {
        let mut backend = self.backend.lock().unwrap();
        self.shared.running.store(false, Relaxed);
        backend.close();
        *self.outgoing.lock().unwrap() = None;
        self.stop_sounds(None);
        self.shared.levels.iter().for_each(|l| l.store(0, Relaxed));
    }

    /// Porta al mixer le impostazioni nuove.
    pub fn apply(&self, settings: &Settings) {
        let mut error = String::new();
        if settings.denoise && self.rate.load(Relaxed) != denoise::RATE {
            error = tf("Antirumore non disponibile: serve l'audio a 48 kHz, il tuo è a {rate} Hz", &[("rate", &self.rate.load(Relaxed))]);
        } else if settings.denoise && settings.denoise_model == "full" {
            // caricarlo richiede qualche decimo di secondo: il callback intanto va avanti
            let missing = self.shared.full.lock().unwrap().is_none();
            if missing {
                match denoise::load_full() {
                    Ok(full) => *self.shared.full.lock().unwrap() = Some(full),
                    Err(e) => error = e,
                }
            }
        }
        *self.denoise_error.lock().unwrap() = error;
        *self.shared.params.lock().unwrap() = Params::of(settings);
    }

    /// Chiamata ogni secondo: dispositivi e app possono cambiare.
    pub fn tick(&self, settings: &Settings, now: bool) {
        self.board.lock().unwrap().playing.retain(|(_, p)| !p.done.load(Relaxed));
        if self.running() {
            self.backend.lock().unwrap().sync(settings, now);
        }
    }

    pub fn error(&self) -> String {
        for source in [&self.shared.lost, &self.shared.warning, &self.denoise_error, &self.notice] {
            let text = source.lock().unwrap();
            if !text.is_empty() {
                return text.clone();
            }
        }
        String::new()
    }

    pub fn set_error(&self, text: String) {
        *self.shared.lost.lock().unwrap() = text;
    }

    // --- soundboard ---

    pub fn scan_sounds(&self) -> Vec<String> {
        fn walk(dir: &Path, base: &Path, found: &mut Vec<(String, PathBuf)>, depth: u32) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if depth < 8 {
                        walk(&path, base, found, depth + 1);
                    }
                } else if extension(&path.to_string_lossy()).is_some() {
                    if let Ok(name) = path.strip_prefix(base) {
                        found.push((name.to_string_lossy().into_owned(), path.clone()));
                    }
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.sounds_dir, &self.sounds_dir, &mut found, 0);
        found.sort_by_key(|(name, _)| name.to_lowercase());
        let names = found.iter().map(|(n, _)| n.clone()).collect();
        *self.files.lock().unwrap() = found.into_iter().collect();
        names
    }

    pub fn knows(&self, name: &str) -> bool {
        online::is_online(name) || self.files.lock().unwrap().contains_key(name)
    }

    pub fn sound_path(&self, name: &str) -> Option<PathBuf> {
        if online::is_online(name) { None } else { self.files.lock().unwrap().get(name).cloned() }
    }

    /// Suono decodificato. In memoria restano solo gli ultimi usati.
    fn load(&self, name: &str, rate: u32) -> Result<Arc<Vec<[i16; 2]>>, String> {
        let path = self.sound_path(name);
        let changed = path.as_ref().and_then(|p| p.metadata().ok()).and_then(|m| m.modified().ok());
        let key = CacheKey(name.into(), changed, rate);
        {
            let mut cache = self.cache.lock().unwrap();
            if let Some(i) = cache.iter().position(|(k, _)| *k == key) {
                let hit = cache.remove(i).unwrap();
                let data = hit.1.clone();
                cache.push_back(hit);
                return Ok(data);
            }
        }
        let cannot = |e: &str| tf("Non riesco a leggere {name}: {e}", &[("name", &name.rsplit('/').next().unwrap_or(name)), ("e", &e)]);
        let bytes = match path {
            Some(p) => std::fs::read(p).map_err(|e| cannot(&e.to_string()))?,
            None => online::download(name, online::MAX_BYTES)?,
        };
        let data = Arc::new(decode(bytes, extension(name).unwrap_or("mp3"), rate).map_err(|e| match e {
            DecodeError::TooLong => cannot(&t("suono più lungo di 10 minuti")),
            DecodeError::Unreadable(e) => cannot(&e),
        })?);
        let size = |d: &Arc<Vec<[i16; 2]>>| d.len() * 4;
        if size(&data) <= CACHE_BYTES {
            // uno molto lungo non deve svuotare la memoria degli altri
            let mut cache = self.cache.lock().unwrap();
            cache.push_back((key, data.clone()));
            while cache.iter().map(|(_, d)| size(d)).sum::<usize>() > CACHE_BYTES {
                cache.pop_front();
            }
        }
        Ok(data)
    }

    /// Risponde subito: caricamento (ed eventuale download) in un thread, così "Ferma"
    /// funziona anche mentre un suono si sta scaricando.
    pub fn play(self: &Arc<Self>, name: &str) -> Result<(), String> {
        if !self.running() {
            return Err(t("Prima crea il microfono virtuale"));
        }
        self.notice.lock().unwrap().clear();
        let token = self.tokens.fetch_add(1, Relaxed);
        self.board.lock().unwrap().loading.insert(name.into(), token);
        let (engine, name, rate) = (self.clone(), name.to_string(), self.rate.load(Relaxed));
        std::thread::spawn(move || {
            let result = engine.load(&name, rate);
            let mut board = engine.board.lock().unwrap();
            if board.loading.get(&name) != Some(&token) {
                return; // fermato nel frattempo
            }
            board.loading.remove(&name);
            match result {
                Ok(data) => {
                    let player = Arc::new(Player { data, pos: AtomicUsize::new(0), done: AtomicBool::new(false) });
                    board.playing.retain(|(n, p)| {
                        if *n == name {
                            p.done.store(true, Relaxed);
                        }
                        *n != name
                    });
                    if engine.outgoing.lock().unwrap().as_ref().is_some_and(|s| s.send(player.clone()).is_ok()) {
                        board.playing.push((name, player));
                    }
                }
                Err(e) => *engine.notice.lock().unwrap() = e,
            }
        });
        Ok(())
    }

    /// Ferma un suono, o tutti se non si indica il nome.
    pub fn stop_sounds(&self, name: Option<&str>) {
        let mut board = self.board.lock().unwrap();
        board.loading.retain(|n, _| name.is_some_and(|x| x != n));
        board.playing.retain(|(n, p)| {
            let keep = name.is_some_and(|x| x != n);
            if !keep {
                p.done.store(true, Relaxed);
            }
            keep
        });
    }

    /// Suoni in corso e quanto è già passato, da 0 a 1; poi quelli che si stanno caricando.
    pub fn playing(&self) -> (Vec<(String, f32)>, Vec<String>) {
        let board = self.board.lock().unwrap();
        let playing = board.playing.iter().filter(|(_, p)| !p.done.load(Relaxed));
        (playing.map(|(n, p)| (n.clone(), (p.pos.load(Relaxed) as f32 / p.data.len().max(1) as f32).min(1.0))).collect(),
         board.loading.keys().cloned().collect())
    }

    /// Aggiunge un file alla cartella dei suoni, dopo aver verificato che si legga.
    pub fn add_sound(&self, filename: &str, data: Vec<u8>) -> Result<String, String> {
        let clean: String = filename.chars().map(|c| if c < ' ' || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
        let clean = clean.trim_matches([' ', '.']);
        let ext = extension(clean);
        let stem: String = clean.rsplit_once('.').map_or("", |(s, _)| s).trim().chars().take(100).collect();
        let (Some(ext), false) = (ext, stem.is_empty()) else {
            return Err(t("Si possono aggiungere solo file .mp3 e .wav"));
        };
        // per controllarlo basta decodificarlo a bassa frequenza
        decode(data.clone(), ext, 8000).map_err(|e| match e {
            DecodeError::TooLong => tf("{name} dura più di 10 minuti", &[("name", &clean)]),
            DecodeError::Unreadable(_) => tf("{name} non è un file audio leggibile", &[("name", &clean)]),
        })?;
        std::fs::create_dir_all(&self.sounds_dir).map_err(|e| e.to_string())?;
        let mut name = format!("{stem}.{ext}");
        let mut n = 2;
        while self.sounds_dir.join(&name).exists() {
            name = format!("{stem} {n}.{ext}");
            n += 1;
        }
        std::fs::write(self.sounds_dir.join(&name), data).map_err(|e| e.to_string())?;
        Ok(name)
    }
}

const _: () = assert!(MAX_SECONDS == 600); // i messaggi parlano di 10 minuti

fn extension(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    ["mp3", "wav"].into_iter().find(|e| lower.ends_with(&format!(".{e}")))
}

/// Prova e confronto del mixer senza dispositivi.
pub fn offline(settings: &Settings, rate: u32) -> (Mixer, Arc<Shared>) {
    let shared = Arc::<Shared>::default();
    *shared.params.lock().unwrap() = Params::of(settings);
    if settings.denoise && settings.denoise_model == "full" {
        *shared.full.lock().unwrap() = denoise::load_full().ok();
    }
    (Mixer::new(shared.clone(), channel().1, rate), shared)
}
