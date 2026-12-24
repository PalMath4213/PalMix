//! Audio su Linux: client JACK servito da PipeWire, microfono virtuale con pactl,
//! collegamenti con pw-link.
//!
//! I collegamenti si fanno per ID di porta, letti da `pw-dump`: i nomi possono essere duplicati
//! (es. due schede di Firefox), gli ID no.
use super::Devices;
use crate::engine::{Mixer, Shared};
use crate::i18n::{t, tf};
use crate::paths;
use crate::settings::Settings;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn mic_name() -> String {
    paths::name() + "Mic"
}

fn run(program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new(program).args(args).env("LC_ALL", "C.UTF-8").output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    Err(format!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim()))
}

// --- microfono virtuale ----------------------------------------------------------------------

/// Priorità bassa: WirePlumber non deve mai sceglierlo da solo come microfono di sistema.
fn create_mic() -> Result<(), String> {
    let name = mic_name();
    run("pactl", &["load-module", "module-null-sink", "media.class=Audio/Source/Virtual", &format!("sink_name={name}"),
        "channel_map=front-left,front-right", &format!("sink_properties=device.description={name} priority.session=1 priority.driver=1")]).map(drop)
}

/// Scarica SOLO i moduli creati da PalMix (anche quelli rimasti da un crash).
pub fn remove_mics() -> Result<u32, String> {
    let list = run("pactl", &["list", "short", "modules"])?;
    let (wanted, mut removed) = (format!("sink_name={}", mic_name()), 0);
    for line in String::from_utf8_lossy(&list).lines() {
        let cols: Vec<_> = line.split('\t').collect();
        if cols.len() > 2 && cols[1] == "module-null-sink" && cols[2].split(' ').any(|a| a == wanted) {
            run("pactl", &["unload-module", cols[0]])?;
            removed += 1;
        }
    }
    Ok(removed)
}

// --- grafo --------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Object {
    id: u32,
    #[serde(rename = "type")]
    kind: String,
    info: Option<Info>,
    props: Option<Props>,
    metadata: Option<Vec<Meta>>,
}

#[derive(Deserialize)]
struct Info {
    direction: Option<String>,
    #[serde(rename = "output-port-id")]
    out_port: Option<u32>,
    #[serde(rename = "input-port-id")]
    in_port: Option<u32>,
    props: Option<Props>,
}

#[derive(Deserialize)]
struct Meta {
    key: Option<String>,
    value: Option<Value>,
}

/// pw-dump scrive come numeri anche i testi che lo sembrano: si legge tutto come `Value`.
#[derive(Deserialize, Default)]
struct Props {
    #[serde(rename = "node.name")]
    name: Option<Value>,
    #[serde(rename = "node.description")]
    description: Option<Value>,
    #[serde(rename = "media.class")]
    class: Option<Value>,
    #[serde(rename = "priority.session")]
    priority: Option<Value>,
    #[serde(rename = "application.name")]
    app: Option<Value>,
    #[serde(rename = "application.process.binary")]
    binary: Option<Value>,
    #[serde(rename = "node.id")]
    node: Option<Value>,
    #[serde(rename = "port.name")]
    port: Option<Value>,
    #[serde(rename = "audio.channel")]
    channel: Option<Value>,
    #[serde(rename = "metadata.name")]
    metadata: Option<Value>,
}

fn text(v: &Option<Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => String::new(),
        Some(v) => v.to_string(),
    }
}

struct Node {
    id: u32,
    name: String,
    label: String,
    class: String,
    priority: i64,
    app: String,
}

struct Port {
    id: u32,
    out: bool,
    name: String,
    channel: String,
}

type Pair = (u32, u32);

/// Fotografia del grafo PipeWire in questo momento.
#[derive(Default)]
struct Graph {
    nodes: Vec<Node>,
    ports: HashMap<u32, Vec<Port>>,
    links: HashSet<Pair>,
    default_sink: String,
    default_source: String,
}

/// Svuota i blocchi "params", che non servono: un pw-dump più vecchio del sistema (quello del
/// flatpak) ci scrive voci senza nome quando non le conosce, e il testo non è più JSON valido.
fn without_params(dump: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(dump.len() / 2);
    let mut inside = None;
    for line in dump.split_inclusive(|b| *b == b'\n') {
        let indent = line.iter().take_while(|b| **b == b' ').count();
        let text = line[indent..].trim_ascii_end();
        if inside == Some(indent) && text.starts_with(b"}") {
            inside = None;
        }
        if inside.is_none() {
            out.extend_from_slice(line);
            if text == b"\"params\": {" {
                inside = Some(indent);
            }
        }
    }
    out
}

impl Graph {
    fn read() -> Result<Self, String> {
        let dump = run("pw-dump", &[])?;
        Self::parse(&dump, &mic_name())
    }

    fn parse(dump: &[u8], own_mic: &str) -> Result<Self, String> {
        let objects: Vec<Object> = serde_json::from_slice(&without_params(dump)).map_err(|e| format!("pw-dump: {e}"))?;
        let mut g = Graph::default();
        for o in objects {
            let mut info = o.info;
            let p = info.as_mut().and_then(|i| i.props.take()).unwrap_or_default();
            match o.kind.rsplit(':').next().unwrap_or("") {
                "Node" => {
                    let name = text(&p.name);
                    let label = Some(text(&p.description)).filter(|d| !d.is_empty()).unwrap_or_else(|| name.clone());
                    let app = [text(&p.app), name.clone(), "?".into()].into_iter().find(|s| !s.is_empty()).unwrap();
                    let binary = text(&p.binary);
                    let app = if binary.is_empty() || binary.to_lowercase() == app.to_lowercase() { app } else { format!("{app} ({binary})") };
                    let priority = text(&p.priority).parse().unwrap_or(0);
                    g.nodes.push(Node { id: o.id, name, label, class: text(&p.class), priority, app });
                }
                "Port" => {
                    let node = text(&p.node).parse().unwrap_or(u32::MAX);
                    let out = info.and_then(|i| i.direction).as_deref() == Some("output");
                    g.ports.entry(node).or_default().push(Port { id: o.id, out, name: text(&p.port), channel: text(&p.channel) });
                }
                "Link" => {
                    if let Some(Info { out_port: Some(a), in_port: Some(b), .. }) = info {
                        g.links.insert((a, b));
                    }
                }
                "Metadata" if o.props.is_some_and(|p| text(&p.metadata) == "default") => {
                    for m in o.metadata.into_iter().flatten() {
                        let name = m.value.as_ref().and_then(|v| v["name"].as_str()).unwrap_or("").to_string();
                        match m.key.as_deref() {
                            Some("default.audio.sink") => g.default_sink = name,
                            Some("default.audio.source") => g.default_source = name,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        g.ports.values_mut().for_each(|p| p.sort_by_key(|p| p.id));
        if g.default_source == own_mic {
            // PalMixMic scelto come predefinito di sistema: PalMix ascolterebbe sé stesso
            g.default_source = g.nodes.iter().filter(|n| n.class == "Audio/Source" && !n.name.is_empty())
                .max_by_key(|n| n.priority).map(|n| n.name.clone()).unwrap_or_default();
        }
        Ok(g)
    }

    fn node(&self, name: &str) -> Option<u32> {
        self.nodes.iter().find(|n| !name.is_empty() && n.name == name).map(|n| n.id)
    }

    fn port(&self, node: Option<u32>, name: &str) -> Option<u32> {
        self.ports.get(&node?)?.iter().find(|p| p.name == name).map(|p| p.id)
    }

    /// Porte (sinistra, destra) di un nodo; se è mono la stessa porta due volte.
    fn stereo(&self, node: Option<u32>, out: bool) -> Option<Pair> {
        let ports: Vec<_> = self.ports.get(&node?)?.iter().filter(|p| p.out == out).collect();
        let channel = |c: &str| ports.iter().rev().find(|p| p.channel == c).map(|p| p.id);
        match (channel("FL"), channel("FR")) {
            (Some(l), Some(r)) => Some((l, r)),
            _ => Some((ports.first()?.id, ports[1.min(ports.len() - 1)].id)),
        }
    }

    fn streams(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|n| n.class == "Stream/Output/Audio")
    }

    fn devices(&self, own_mic: &str) -> Devices {
        let apps: BTreeMap<_, _> = self.streams().map(|n| (n.app.clone(), n.app.clone())).collect();
        Devices {
            mics: self.nodes.iter().filter(|n| n.class.starts_with("Audio/Source") && !n.name.is_empty() && n.name != own_mic)
                .map(|n| (n.name.clone(), n.label.clone())).collect(),
            default_mic: Some(self.default_source.clone()).filter(|s| !s.is_empty()),
            apps: apps.into_iter().collect(),
        }
    }
}

// --- JACK ------------------------------------------------------------------------------------------

type Client = *mut c_void;
type JackPort = *mut c_void;

macro_rules! jack {
    ($($name:ident: fn($($arg:ty),* $(, ...$dots:tt)?) $(-> $ret:ty)?;)*) => {
        #[derive(Clone, Copy)]
        struct Jack { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }
        impl Jack {
            unsafe fn from(lib: &libloading::Library) -> Result<Self, libloading::Error> {
                Ok(Jack { $($name: *lib.get(concat!("jack_", stringify!($name), "\0").as_bytes())?,)* })
            }
        }
    };
}

type Notify = unsafe extern "C" fn(*mut c_void) -> c_int;

jack! {
    client_close: fn(Client) -> c_int;
    get_client_name: fn(Client) -> *const c_char;
    get_sample_rate: fn(Client) -> c_uint;
    activate: fn(Client) -> c_int;
    deactivate: fn(Client) -> c_int;
    port_register: fn(Client, *const c_char, *const c_char, std::ffi::c_ulong, std::ffi::c_ulong) -> JackPort;
    port_get_buffer: fn(JackPort, u32) -> *mut f32;
    set_process_callback: fn(Client, unsafe extern "C" fn(u32, *mut c_void) -> c_int, *mut c_void) -> c_int;
    set_xrun_callback: fn(Client, Notify, *mut c_void) -> c_int;
    set_port_registration_callback: fn(Client, unsafe extern "C" fn(u32, c_int, *mut c_void), *mut c_void) -> c_int;
    set_port_connect_callback: fn(Client, unsafe extern "C" fn(u32, u32, c_int, *mut c_void), *mut c_void) -> c_int;
    on_info_shutdown: fn(Client, unsafe extern "C" fn(c_uint, *const c_char, *mut c_void), *mut c_void);
}

type Open = unsafe extern "C" fn(*const c_char, c_uint, *mut c_uint, ...) -> Client;

/// La libjack di PipeWire spesso sta fuori dai percorsi standard: cercandola qui non serve
/// avviare il programma con `pw-jack`.
fn load_jack() -> Result<(Jack, Open), String> {
    let folders = |dir: &str| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let mut candidates = Vec::new();
    for lib in ["/usr/lib64", "/usr/lib"].into_iter().map(Into::into).chain(folders("/usr/lib")) {
        for f in folders(&lib.to_string_lossy()) {
            if f.file_name().is_some_and(|n| n.to_string_lossy().starts_with("pipewire-")) {
                candidates.push(f.join("jack/libjack.so.0"));
            }
        }
    }
    candidates.push("libjack.so.0".into()); // nel flatpak è già quella di PipeWire
    for path in candidates {
        unsafe {
            if let Ok(lib) = libloading::Library::new(&path) {
                if let (Ok(jack), Ok(open)) = (Jack::from(&lib), lib.get::<Open>(b"jack_client_open\0").map(|f| *f)) {
                    std::mem::forget(lib); // i suoi thread possono durare quanto l'app
                    return Ok((jack, open));
                }
            }
        }
    }
    Err(t("Manca il supporto JACK di PipeWire (pacchetto pipewire-jack)"))
}

const PORTS: [&str; 8] = ["mic_L", "mic_R", "pc_L", "pc_R", "out_L", "out_R", "monitor_L", "monitor_R"];

/// Dati del callback: vivono finché il client è chiuso.
struct Audio {
    jack: Jack,
    ports: [JackPort; 8],
    mixer: Option<Mixer>,
    silence: Vec<f32>,
    trash: [Vec<f32>; 4],
    shared: Arc<Shared>,
    xruns: Arc<AtomicU32>,
    changed: Arc<AtomicBool>,
}

const MAX_BLOCK: usize = 16384;

unsafe extern "C" fn process(frames: u32, arg: *mut c_void) -> c_int {
    let audio = &mut *(arg as *mut Audio);
    let n = (frames as usize).min(MAX_BLOCK);
    let buffer = |i: usize| (audio.jack.port_get_buffer)(audio.ports[i], frames);
    let silence = &audio.silence;
    let input = |i: usize| {
        let b = buffer(i);
        if b.is_null() { &silence[..n] } else { std::slice::from_raw_parts(b, n) }
    };
    let [t0, t1, t2, t3] = &mut audio.trash;
    let output = |i: usize, spare: *mut f32| {
        let b = buffer(i);
        std::slice::from_raw_parts_mut(if b.is_null() { spare } else { b }, n)
    };
    let out = [output(4, t0.as_mut_ptr()), output(5, t1.as_mut_ptr()), output(6, t2.as_mut_ptr()), output(7, t3.as_mut_ptr())];
    let (mic, pc) = ([input(0), input(1)], [input(2), input(3)]);
    let Some(mixer) = &mut audio.mixer else {
        out.into_iter().for_each(|o| o.fill(0.0));
        return 0;
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mixer.render(mic, pc, out)));
    if result.is_err() {
        audio.mixer = None; // da qui in poi silenzio, invece di fermare tutto l'audio del PC
        audio.shared.lost(tf("Errore audio: {e}", &[("e", &"mixer")]));
    }
    0
}

unsafe extern "C" fn xrun(arg: *mut c_void) -> c_int {
    (*(arg as *const Audio)).xruns.fetch_add(1, Relaxed);
    0
}

unsafe extern "C" fn registered(_: u32, _: c_int, arg: *mut c_void) {
    (*(arg as *const Audio)).changed.store(true, Relaxed);
}

unsafe extern "C" fn connected(_: u32, _: u32, _: c_int, arg: *mut c_void) {
    (*(arg as *const Audio)).changed.store(true, Relaxed);
}

unsafe extern "C" fn shutdown(_: c_uint, reason: *const c_char, arg: *mut c_void) {
    let reason = if reason.is_null() { "".into() } else { CStr::from_ptr(reason).to_string_lossy() };
    (*(arg as *const Audio)).shared.lost(tf("PipeWire ha chiuso il mixer: {reason}", &[("reason", &reason)]));
}

struct Running {
    jack: Jack,
    client: Client,
    name: String,
    audio: *mut Audio,
}

// --- backend ----------------------------------------------------------------------------------------

pub struct Backend {
    shared: Arc<Shared>,
    xruns: Arc<AtomicU32>,
    changed: Arc<AtomicBool>, // PipeWire ha segnalato porte o collegamenti nuovi
    running: Option<Running>,
    owns_mic: bool,
    my_links: HashSet<Pair>,
    graph: Option<(Instant, Graph)>,
}

unsafe impl Send for Backend {} // i puntatori JACK si possono usare da qualsiasi thread

impl Backend {
    pub fn new(shared: Arc<Shared>, xruns: Arc<AtomicU32>) -> Self {
        Backend { shared, xruns, changed: Arc::default(), running: None, owns_mic: false, my_links: HashSet::new(), graph: None }
    }

    /// Testo e indirizzo di ciò che manca per funzionare: qui niente.
    pub fn setup(&mut self) -> Option<(String, String)> {
        None
    }

    /// Leggere il grafo costa: se è recente e non è cambiato niente si riusa.
    fn graph(&mut self, max_age: Duration) -> Result<&Graph, String> {
        let changed = self.changed.swap(false, Relaxed);
        if changed || self.graph.as_ref().is_none_or(|(when, _)| when.elapsed() > max_age) {
            self.graph = Some((Instant::now(), Graph::read()?));
        }
        Ok(&self.graph.as_ref().unwrap().1)
    }

    pub fn devices(&mut self) -> Devices {
        let own = mic_name();
        match self.graph(Duration::from_secs(3)) {
            Ok(g) => g.devices(&own),
            Err(e) => {
                eprintln!("{e}");
                Devices::default()
            }
        }
    }

    /// Crea il microfono e il client. Restituisce la frequenza.
    pub fn open(&mut self) -> Result<u32, String> {
        self.close();
        let (jack, open) = load_jack()?;
        remove_mics()?; // residui di un eventuale crash
        self.xruns.store(0, Relaxed);
        create_mic()?;
        self.owns_mic = true;
        unsafe {
            let name = CString::new(paths::name()).map_err(|e| e.to_string())?;
            let mut status = 0;
            let client = open(name.as_ptr(), 1, &mut status); // 1 = non avviare un server
            if client.is_null() {
                return Err(tf("PipeWire ha chiuso il mixer: {reason}", &[("reason", &format!("JACK {status}"))]));
            }
            let audio = Box::into_raw(Box::new(Audio {
                jack, ports: [std::ptr::null_mut(); 8], mixer: None, silence: vec![0.0; MAX_BLOCK],
                trash: std::array::from_fn(|_| vec![0.0; MAX_BLOCK]), shared: self.shared.clone(), xruns: self.xruns.clone(),
                changed: self.changed.clone(),
            }));
            let actual = CStr::from_ptr((jack.get_client_name)(client)).to_string_lossy().into_owned();
            self.running = Some(Running { jack, client, name: actual, audio });
            for (i, port) in PORTS.iter().enumerate() {
                let port = CString::new(*port).unwrap();
                let direction = if i < 4 { 1 } else { 2 }; // ingresso, uscita
                (*audio).ports[i] = (jack.port_register)(client, port.as_ptr(), c"32 bit float mono audio".as_ptr(), direction, 0);
            }
            let arg = audio as *mut c_void;
            (jack.set_process_callback)(client, process, arg);
            (jack.set_xrun_callback)(client, xrun, arg);
            (jack.set_port_registration_callback)(client, registered, arg);
            (jack.set_port_connect_callback)(client, connected, arg);
            (jack.on_info_shutdown)(client, shutdown, arg);
            Ok((jack.get_sample_rate)(client))
        }
    }

    pub fn run(&mut self, mixer: Mixer, settings: &Settings) -> Result<(), String> {
        let r = self.running.as_ref().ok_or("JACK")?;
        unsafe {
            (*r.audio).mixer = Some(mixer); // il client non è ancora attivo: nessuno lo sta usando
            (r.jack.activate)(r.client);
        }
        for _ in 0..30 {
            if self.connect(settings).unwrap_or(false) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(t("PipeWire non ha collegato il mixer a PalMixMic"))
    }

    pub fn close(&mut self) {
        if let Some(r) = self.running.take() {
            unsafe {
                (r.jack.deactivate)(r.client);
                (r.jack.client_close)(r.client);
                drop(Box::from_raw(r.audio));
            }
        }
        self.my_links.clear();
        self.graph = None;
        // Solo se creato da questa istanza: un secondo avvio per sbaglio non deve togliere
        // il microfono a quella già in funzione.
        if std::mem::take(&mut self.owns_mic) {
            if let Err(e) = remove_mics() {
                eprintln!("{e}");
            }
        }
    }

    pub fn sync(&mut self, settings: &Settings, now: bool) {
        // i cambi di dispositivo predefinito non arrivano da JACK: per quelli si guarda ogni tanto
        let old = self.graph.as_ref().is_none_or(|(when, _)| when.elapsed() > Duration::from_secs(5));
        if now || old || self.changed.load(Relaxed) {
            if let Err(e) = self.connect(settings) {
                eprintln!("{e}");
            }
        }
    }

    /// Porta i collegamenti allo stato voluto: i browser creano un flusso nuovo a ogni video e le
    /// cuffie possono cambiare. Tocca solo i link creati da PalMix, mai quelli fatti a mano.
    fn connect(&mut self, settings: &Settings) -> Result<bool, String> {
        let Some(name) = self.running.as_ref().map(|r| r.name.clone()) else { return Ok(false) };
        self.changed.store(false, Relaxed);
        let g = Graph::read()?;
        let me = g.node(&name);
        let own = |l: &str, r: &str| Some((g.port(me, l)?, g.port(me, r)?));
        let mut wanted = HashSet::new();
        let mut join = |from: Option<Pair>, to: Option<Pair>| {
            if let (Some(a), Some(b)) = (from, to) {
                wanted.extend([(a.0, b.0), (a.1, b.1)]);
            }
        };
        let mic = if settings.mic.is_empty() { &g.default_source } else { &settings.mic };
        join(g.stereo(g.node(mic), true), own("mic_L", "mic_R"));
        for stream in g.streams().filter(|n| n.app == settings.app) {
            join(g.stereo(Some(stream.id), true), own("pc_L", "pc_R"));
        }
        let (out, mic_in) = (own("out_L", "out_R"), g.stereo(g.node(&mic_name()), false));
        join(out, mic_in);
        if settings.monitor || settings.hear {
            join(own("monitor_L", "monitor_R"), g.stereo(g.node(&g.default_sink), false));
        }
        let extra: Vec<Pair> = self.my_links.iter().filter(|l| g.links.contains(l) && !wanted.contains(l)).copied().collect();
        let missing: Vec<Pair> = wanted.difference(&g.links).copied().collect();
        // il flusso può sparire nel frattempo: si riprova al giro dopo
        for (a, b) in extra {
            let _ = run("pw-link", &["-d", &a.to_string(), &b.to_string()]).map_err(|e| eprintln!("{e}"));
        }
        for (a, b) in missing {
            let _ = run("pw-link", &[&a.to_string(), &b.to_string()]).map_err(|e| eprintln!("{e}"));
        }
        self.my_links = wanted;
        self.graph = Some((Instant::now(), g));
        Ok(out.is_some() && mic_in.is_some())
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

    #[test]
    fn unnamed_params_are_skipped() {
        let dump = br#"[
  {
    "id": 7,
    "type": "PipeWire:Interface:Node",
    "info": {
      "params": {
        "Tag": [
          {
            "direction": "Input"
          }
        ],
        [ ],
        [
          {
            "id-00000030": null
          }
        ]
      },
      "props": {
        "node.name": "video"
      }
    }
  }
]
"#;
        assert!(serde_json::from_slice::<serde_json::Value>(dump).is_err());
        let g = Graph::parse(dump, "PalMixMic").unwrap();
        assert_eq!((g.nodes[0].id, g.nodes[0].name.as_str()), (7, "video"));
    }

    #[test]
    fn graph() {
        let dump = r#"[
          {"id":1,"type":"PipeWire:Interface:Node","info":{"props":{"node.name":"mic","media.class":"Audio/Source","priority.session":9,"node.description":"Mic"}}},
          {"id":2,"type":"PipeWire:Interface:Node","info":{"props":{"node.name":"PalMixMic","media.class":"Audio/Source/Virtual"}}},
          {"id":3,"type":"PipeWire:Interface:Node","info":{"props":{"node.name":"ff","media.class":"Stream/Output/Audio","application.name":"Firefox","application.process.binary":"firefox-bin"}}},
          {"id":4,"type":"PipeWire:Interface:Node","info":{"props":{"node.name":7,"media.class":"Stream/Output/Audio","application.name":123}}},
          {"id":12,"type":"PipeWire:Interface:Port","info":{"direction":"output","props":{"node.id":3,"port.name":"b","audio.channel":"FL"}}},
          {"id":11,"type":"PipeWire:Interface:Port","info":{"direction":"output","props":{"node.id":3,"port.name":"a","audio.channel":"FR"}}},
          {"id":13,"type":"PipeWire:Interface:Port","info":{"direction":"output","props":{"node.id":1,"port.name":"m","audio.channel":"MONO"}}},
          {"id":20,"type":"PipeWire:Interface:Link","info":{"output-port-id":11,"input-port-id":5}},
          {"id":30,"type":"PipeWire:Interface:Metadata","props":{"metadata.name":"default"},"metadata":[
             {"subject":0,"key":"default.audio.source","type":"Spa:String:JSON","value":{"name":"PalMixMic"}},{"subject":0,"key":"x","value":3}]},
          {"id":40,"type":"PipeWire:Interface:Core","info":null}]"#;
        let g = Graph::parse(dump.as_bytes(), "PalMixMic").unwrap();
        assert_eq!(g.default_source, "mic");
        assert_eq!(g.stereo(g.node("ff"), true), Some((12, 11)));
        assert_eq!(g.stereo(g.node("mic"), true), Some((13, 13)));
        assert_eq!(g.stereo(g.node("mic"), false), None);
        assert!(g.links.contains(&(11, 5)));
        let d = g.devices("PalMixMic");
        assert_eq!(d.mics, [("mic".to_string(), "Mic".to_string())]);
        assert_eq!(d.apps.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["123", "Firefox (firefox-bin)"]);
    }
}
