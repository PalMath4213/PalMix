//! Audio su Windows: WASAPI e microfono virtuale di VB-CABLE.
//!
//! Windows non permette di creare un microfono senza un driver: il mixer suona dentro
//! "CABLE Input" e le altre app lo ascoltano da "CABLE Output".
//!
//! Ogni flusso ha il suo thread. Il ritmo lo dà il cavo virtuale; gli altri dispositivi hanno
//! un orologio leggermente diverso e passano da un `Ring` che segue la deriva.
use super::Devices;
use crate::engine::{Mixer, Shared};
use crate::i18n::{t, tf};
use crate::settings::Settings;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use wasapi::{AudioClient, Device, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat};
use windows::core::w;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;

const RATE: u32 = 48000;
const CABLE_IN: &str = "CABLE Input";
const CABLE_OUT: &str = "CABLE Output";
const MISSING: &str = "Per creare il microfono virtuale su Windows serve VB-CABLE, un driver audio gratuito. \
                       Installalo, riavvia il PC e riapri PalMix.";

type Frame = [f32; 2];

pub fn mic_name() -> String {
    CABLE_OUT.into()
}

// --- ponte tra due orologi ---------------------------------------------------------------

/// Buffer stereo che varia di poco la velocità di lettura, così non si svuota né accumula ritardo.
struct Ring(Mutex<RingState>);

struct RingState {
    buf: Vec<Frame>,
    target: f64,
    written: u64,
    read: f64,
    average: f64,
    ready: bool,
}

impl Ring {
    fn new(target_ms: u32) -> Arc<Self> {
        let target = (target_ms * RATE / 1000) as f64;
        Arc::new(Ring(Mutex::new(RingState {
            buf: vec![[0.0; 2]; (target as usize * 8).max(RATE as usize / 2)], target, written: 0, read: 0.0, average: target, ready: false,
        })))
    }

    fn write(&self, x: &[Frame]) {
        let mut s = self.0.lock().unwrap();
        let size = s.buf.len();
        for f in &x[x.len().saturating_sub(size)..] {
            let i = (s.written % size as u64) as usize;
            s.buf[i] = *f;
            s.written += 1;
        }
        if s.written as f64 - s.read > s.target * 4.0 {
            s.read = s.written as f64 - s.target; // troppo indietro: recupera
            s.average = s.target;
        }
    }

    /// Falso se l'audio si è interrotto adesso.
    fn read(&self, out: &mut [Frame]) -> bool {
        let mut s = self.0.lock().unwrap();
        let fill = s.written as f64 - s.read;
        if !s.ready {
            if fill < s.target {
                out.fill([0.0; 2]);
                return true;
            }
            (s.ready, s.average) = (true, fill);
        }
        s.average += 0.02 * (fill - s.average);
        let ratio = 1.0 + ((s.average - s.target) / s.target * 0.01).clamp(-0.005, 0.005);
        if fill < ratio * out.len() as f64 + 2.0 {
            s.ready = false;
            out.fill([0.0; 2]);
            return false;
        }
        let size = s.buf.len();
        for (k, o) in out.iter_mut().enumerate() {
            let pos = s.read + ratio * k as f64;
            let (i, frac) = (pos as usize, pos.fract() as f32);
            let (a, b) = (s.buf[i % size], s.buf[(i + 1) % size]);
            *o = [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac];
        }
        s.read += ratio * out.len() as f64;
        true
    }
}

// --- flussi ------------------------------------------------------------------------------

/// Un flusso audio nel suo thread. Si ferma quando viene eliminato.
struct Stream {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

type Failure = Box<dyn std::error::Error>;

impl Stream {
    /// `body` apre il dispositivo, chiama `ready` e poi lavora finché `stop` non diventa vero.
    fn start(body: impl FnOnce(&AtomicBool, &dyn Fn()) -> Result<(), Failure> + Send + 'static, ended: impl FnOnce() + Send + 'static) -> Result<Self, String> {
        let (stop, alive) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)));
        let (tell, opened) = sync_channel::<Result<(), String>>(2);
        let thread = {
            let (stop, alive) = (stop.clone(), alive.clone());
            std::thread::spawn(move || {
                let _ = wasapi::initialize_mta();
                unsafe {
                    // priorità da audio: senza, un gioco pesante farebbe saltare la voce
                    let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut 0);
                }
                let result = body(&stop, &|| drop(tell.try_send(Ok(()))));
                alive.store(false, Relaxed);
                if let Err(e) = result {
                    eprintln!("audio: {e}");
                    let _ = tell.try_send(Err(e.to_string()));
                }
                if !stop.load(Relaxed) {
                    ended();
                }
            })
        };
        let stream = Stream { stop, alive, thread: Some(thread) };
        match opened.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(stream),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                let mut stream = stream;
                stream.thread = None; // Windows non risponde: non si aspetta anche la fine del thread
                Err("timeout".into())
            }
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn format() -> WaveFormat {
    WaveFormat::new(32, 32, SampleType::Float, RATE as usize, 2, None)
}

fn mode() -> StreamMode {
    StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 200_000 } // 20 ms
}

fn bytes(frames: &mut [Frame]) -> &mut [u8] {
    // f32 non ha valori non validi e u8 non ha allineamento
    unsafe { std::slice::from_raw_parts_mut(frames.as_mut_ptr().cast(), std::mem::size_of_val(frames)) }
}

/// Suona su un dispositivo ciò che `fill` prepara. `gap` conta le interruzioni.
fn play(name: String, gap: Option<Arc<AtomicU32>>, mut fill: impl FnMut(&mut [Frame]) + Send + 'static, ended: impl FnOnce() + Send + 'static) -> Result<Stream, String> {
    Stream::start(move |stop, ready| {
        let mut client = find(Direction::Render, &name).ok_or("missing")?.get_iaudioclient()?;
        client.initialize_client(&format(), Direction::Render, mode(), None)?;
        let (event, render, size) = (client.set_get_eventhandle()?, client.get_audiorenderclient()?, client.get_buffer_size()?);
        let mut buffer = vec![[0f32; 2]; size as usize];
        render.write_to_device(bytes(&mut buffer), None)?; // si parte con il buffer pieno di silenzio
        client.start_stream()?;
        ready();
        while !stop.load(Relaxed) {
            event.wait_for_event(2000)?;
            let free = client.get_available_space_in_frames()?;
            if free == 0 {
                continue;
            }
            if let (Some(gap), true) = (&gap, free >= size) {
                gap.fetch_add(1, Relaxed);
            }
            let block = &mut buffer[..free as usize];
            fill(block);
            render.write_to_device(bytes(block), None)?;
        }
        client.stop_stream()?;
        Ok(())
    }, ended)
}

fn pump(client: &AudioClient, ring: &Ring, stop: &AtomicBool, ready: &dyn Fn(), quiet: bool) -> Result<(), Failure> {
    let (event, capture) = (client.set_get_eventhandle()?, client.get_audiocaptureclient()?);
    client.start_stream()?;
    ready();
    let mut buffer = vec![[0f32; 2]; 4800];
    while !stop.load(Relaxed) {
        // un'app che non suona non manda niente: non è un errore. Un microfono sì
        if let Err(e) = event.wait_for_event(if quiet { 200 } else { 2000 }) {
            if quiet {
                continue;
            }
            return Err(e.into());
        }
        while let Some(n) = capture.get_next_packet_size()?.filter(|n| *n > 0) {
            if buffer.len() < n as usize {
                buffer.resize(n as usize, [0.0; 2]);
            }
            let (n, _) = capture.read_from_device(bytes(&mut buffer))?;
            ring.write(&buffer[..n as usize]);
        }
    }
    client.stop_stream()?;
    Ok(())
}

fn record(name: String, ring: Arc<Ring>) -> Result<Stream, String> {
    Stream::start(move |stop, ready| {
        let mut client = find(Direction::Capture, &name).ok_or("missing")?.get_iaudioclient()?;
        client.initialize_client(&format(), Direction::Capture, mode(), None)?;
        pump(&client, &ring, stop, ready, false)
    }, || {})
}

/// Audio di un solo processo e dei suoi figli (Windows 10 2004 o successivo).
fn record_app(pid: u32, ring: Arc<Ring>) -> Result<Stream, String> {
    Stream::start(move |stop, ready| {
        let mut client = AudioClient::new_application_loopback_client(pid, true)
            .map_err(|_| t("Questa versione di Windows non permette di catturare una singola app"))?;
        client.initialize_client(&format(), Direction::Capture, mode(), None)?;
        pump(&client, &ring, stop, ready, true)
    }, || {})
}

// --- dispositivi e app -------------------------------------------------------------------

fn all(direction: Direction) -> Vec<(String, Device)> {
    let list = || -> Result<Vec<_>, wasapi::WasapiError> {
        let devices = DeviceEnumerator::new()?.get_device_collection(direction)?;
        Ok((&devices).into_iter().flatten().filter_map(|d| Some((d.get_friendlyname().ok()?, d))).collect())
    };
    list().unwrap_or_else(|e| {
        eprintln!("audio: {e}");
        Vec::new()
    })
}

fn find(direction: Direction, name: &str) -> Option<Device> {
    let mut devices = all(direction);
    let at = devices.iter().position(|(n, _)| n == name).or_else(|| devices.iter().position(|(n, _)| n.starts_with(name)))?;
    Some(devices.swap_remove(at).1)
}

/// Predefinito di sistema, evitando il cavo virtuale (farebbe un anello).
fn default(direction: Direction) -> Option<String> {
    let name = DeviceEnumerator::new().and_then(|e| e.get_default_device(direction)).and_then(|d| d.get_friendlyname()).ok();
    name.filter(|n| !n.starts_with("CABLE")).or_else(|| all(direction).into_iter().map(|d| d.0).find(|n| !n.starts_with("CABLE")))
}

/// Processi in esecuzione: pid -> (pid del padre, eseguibile).
fn processes() -> HashMap<u32, (u32, String)> {
    let mut found = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            found.insert(entry.th32ProcessID, (entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

/// I browser suonano da un processo figlio: si risale al principale, finché ha lo stesso nome.
fn main_process(processes: &HashMap<u32, (u32, String)>, mut pid: u32) -> Option<(u32, String)> {
    let name = processes.get(&pid)?.1.clone();
    for _ in 0..16 {
        let parent = processes[&pid].0;
        match processes.get(&parent) {
            Some((_, n)) if *n == name && parent != pid => pid = parent,
            _ => break,
        }
    }
    Some((pid, name.rsplit_once('.').map_or(name.clone(), |(s, _)| s.into())))
}

/// App che usano l'audio: nome -> processi principali.
fn apps() -> BTreeMap<String, BTreeSet<u32>> {
    let mut found: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    let running = processes();
    for (_, device) in all(Direction::Render) {
        let Ok(sessions) = device.get_iaudiosessionmanager().and_then(|m| m.get_audiosessionenumerator()) else { continue };
        for pid in (&sessions).into_iter().flatten().filter_map(|s| s.get_process_id().ok()) {
            if pid == 0 || pid == std::process::id() {
                continue;
            }
            if let Some((pid, name)) = main_process(&running, pid).filter(|(_, n)| !n.eq_ignore_ascii_case("palmix")) {
                found.entry(name).or_default().insert(pid);
            }
        }
    }
    found
}

// --- backend -----------------------------------------------------------------------------

pub struct Backend {
    shared: Arc<Shared>,
    xruns: Arc<AtomicU32>,
    out: Option<Stream>,
    mic: Option<(Stream, String)>,
    monitor: Option<(Stream, String)>,
    captures: BTreeMap<u32, Stream>,
    failed: BTreeSet<u32>,
    rings: Arc<Rings>,
    checked: Option<Instant>,
}

/// Buffer letti dal mixer: cambiano quando cambiano i dispositivi.
#[derive(Default)]
struct Rings {
    mic: Mutex<Option<Arc<Ring>>>,
    monitor: Mutex<Option<Arc<Ring>>>,
    apps: Mutex<BTreeMap<u32, Arc<Ring>>>,
}

impl Backend {
    pub fn new(shared: Arc<Shared>, xruns: Arc<AtomicU32>) -> Self {
        Backend { shared, xruns, out: None, mic: None, monitor: None, captures: BTreeMap::new(), failed: BTreeSet::new(), rings: Arc::default(), checked: None }
    }

    /// Testo e indirizzo di ciò che manca per funzionare.
    pub fn setup(&mut self) -> Option<(String, String)> {
        let _ = wasapi::initialize_mta();
        (self.out.is_none() && find(Direction::Render, CABLE_IN).is_none()).then(|| (MISSING.into(), "https://vb-audio.com/Cable/".into()))
    }

    pub fn devices(&mut self) -> Devices {
        let _ = wasapi::initialize_mta();
        let mics = all(Direction::Capture).into_iter().map(|d| d.0).filter(|n| !n.starts_with(CABLE_OUT)).map(|n| (n.clone(), n)).collect();
        let mut apps: Vec<_> = apps().into_keys().map(|name| {
            let mut letters = name.chars();
            let label = letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default();
            (name, label)
        }).collect::<Vec<(String, String)>>();
        apps.sort_by_key(|a| a.1.to_lowercase());
        Devices { mics, default_mic: default(Direction::Capture), apps }
    }

    pub fn open(&mut self) -> Result<u32, String> {
        let _ = wasapi::initialize_mta();
        self.close();
        self.xruns.store(0, Relaxed);
        find(Direction::Render, CABLE_IN).map(|_| RATE).ok_or_else(|| t(MISSING))
    }

    pub fn run(&mut self, mut mixer: Mixer, settings: &Settings) -> Result<(), String> {
        let (rings, xruns, shared) = (self.rings.clone(), self.xruns.clone(), self.shared.clone());
        let mut planes: [Vec<f32>; 8] = Default::default(); // microfono, app, uscita, monitor
        let mut frames: Vec<Frame> = Vec::new();
        let render = move |out: &mut [Frame]| {
            let n = out.len();
            planes.iter_mut().for_each(|p| {
                p.clear();
                p.resize(n, 0.0);
            });
            frames.resize(frames.len().max(n), [0.0; 2]);
            let frames = &mut frames[..n];
            let [mic_l, mic_r, pc_l, pc_r, out_l, out_r, mon_l, mon_r] = &mut planes;
            if let Some(ring) = &*rings.mic.lock().unwrap() {
                if !ring.read(frames) {
                    xruns.fetch_add(1, Relaxed);
                }
                for (i, f) in frames.iter().enumerate() {
                    (mic_l[i], mic_r[i]) = (f[0], f[1]);
                }
            }
            for ring in rings.apps.lock().unwrap().values() {
                ring.read(frames);
                for (i, f) in frames.iter().enumerate() {
                    pc_l[i] += f[0];
                    pc_r[i] += f[1];
                }
            }
            mixer.render([mic_l, mic_r], [pc_l, pc_r], [out_l, out_r, mon_l, mon_r]);
            if let Some(ring) = &*rings.monitor.lock().unwrap() {
                for (i, f) in frames.iter_mut().enumerate() {
                    *f = [mon_l[i], mon_r[i]];
                }
                ring.write(frames);
            }
            for (i, f) in out.iter_mut().enumerate() {
                *f = [out_l[i], out_r[i]];
            }
        };
        self.out = Some(play(CABLE_IN.into(), Some(self.xruns.clone()), render, move || shared.lost(t("Windows ha chiuso il dispositivo audio")))?);
        self.sync(settings, true);
        if self.mic.is_none() {
            return Err(t("Non riesco ad aprire il microfono: controlla che Windows permetta alle app desktop di usarlo (Impostazioni > Privacy > Microfono)"));
        }
        Ok(())
    }

    pub fn close(&mut self) {
        (self.mic, self.monitor, self.out) = (None, None, None);
        self.captures.clear();
        self.failed.clear();
        *self.rings.mic.lock().unwrap() = None;
        *self.rings.monitor.lock().unwrap() = None;
        self.rings.apps.lock().unwrap().clear();
        self.shared.warn(String::new());
    }

    pub fn sync(&mut self, settings: &Settings, now: bool) {
        if self.out.is_none() || !now && self.checked.is_some_and(|c| c.elapsed() < Duration::from_secs(2)) {
            return;
        }
        let _ = wasapi::initialize_mta();
        self.checked = Some(Instant::now());
        self.sync_mic(&settings.mic);
        self.sync_monitor(settings.monitor || settings.hear);
        self.sync_apps(&settings.app);
    }

    fn sync_mic(&mut self, wanted: &str) {
        let name = if wanted.is_empty() { default(Direction::Capture) } else { find(Direction::Capture, wanted).map(|_| wanted.to_owned()) };
        if let Some((stream, now)) = &self.mic {
            if stream.alive.load(Relaxed) && name.as_ref() == Some(now) {
                return;
            }
        }
        *self.rings.mic.lock().unwrap() = None;
        self.mic = None;
        let Some(name) = name else { return };
        let ring = Ring::new(25);
        if let Ok(stream) = record(name.clone(), ring.clone()) {
            self.mic = Some((stream, name));
            *self.rings.mic.lock().unwrap() = Some(ring);
        }
    }

    fn sync_monitor(&mut self, on: bool) {
        let name = if on { default(Direction::Render) } else { None };
        if let Some((stream, now)) = &self.monitor {
            if stream.alive.load(Relaxed) && name.as_ref() == Some(now) {
                return;
            }
        }
        *self.rings.monitor.lock().unwrap() = None;
        self.monitor = None;
        let Some(name) = name else { return };
        let ring = Ring::new(30);
        let source = ring.clone();
        if let Ok(stream) = play(name.clone(), None, move |out| {
            source.read(out);
        }, || {}) {
            self.monitor = Some((stream, name));
            *self.rings.monitor.lock().unwrap() = Some(ring);
        }
    }

    fn sync_apps(&mut self, wanted: &str) {
        let pids = if wanted.is_empty() { BTreeSet::new() } else { apps().remove(wanted).unwrap_or_default() };
        self.captures.retain(|pid, stream| {
            let keep = pids.contains(pid) && stream.alive.load(Relaxed);
            if !keep {
                self.rings.apps.lock().unwrap().remove(pid);
            }
            keep
        });
        self.failed.retain(|pid| pids.contains(pid));
        if pids.is_empty() {
            self.shared.warn(String::new());
        }
        for pid in pids {
            if self.captures.contains_key(&pid) || self.failed.contains(&pid) {
                continue;
            }
            let ring = Ring::new(45);
            match record_app(pid, ring.clone()) {
                Ok(stream) => {
                    self.captures.insert(pid, stream);
                    self.rings.apps.lock().unwrap().insert(pid, ring);
                    self.shared.warn(String::new());
                }
                Err(e) => {
                    self.failed.insert(pid); // non si riprova di continuo
                    self.shared.warn(tf("Non riesco a catturare {wanted}: {e}", &[("wanted", &wanted), ("e", &e)]));
                }
            }
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Due orologi diversi dello 0,1 %: niente buchi, ritardo stabile, segnale intatto.
    #[test]
    fn drift() {
        let ring = Ring::new(25);
        let (mut written, mut gaps, mut peak) = (0u64, 0, 0f32);
        let mut out = [[0f32; 2]; 480];
        for block in 0..6000u64 {
            let until = ((block + 1) as f64 * 480.0 * 1.001) as u64;
            let x: Vec<Frame> = (written..until).map(|i| [(i as f32 * 0.05).sin(); 2]).collect();
            written = until;
            ring.write(&x);
            gaps += u32::from(!ring.read(&mut out));
            peak = out.iter().fold(peak, |p, f| p.max(f[0].abs()));
        }
        let s = ring.0.lock().unwrap();
        let fill = s.written as f64 - s.read;
        assert!(gaps == 0 && (0.99..=1.0).contains(&peak) && (600.0..2000.0).contains(&fill), "{gaps} {peak} {fill}");
    }

    #[test]
    fn tree() {
        let p = HashMap::from([(1, (0, "explorer.exe".into())), (10, (1, "chrome.exe".into())), (11, (10, "chrome.exe".into())), (12, (11, "chrome.exe".into())), (7, (7, "x.exe".into()))]);
        assert_eq!(main_process(&p, 12), Some((10, "chrome".into())));
        assert_eq!(main_process(&p, 7), Some((7, "x".into())));
        assert_eq!(main_process(&p, 99), None);
    }
}
