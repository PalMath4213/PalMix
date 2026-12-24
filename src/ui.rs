//! La finestra: unisce l'interfaccia (cartella ui/) al resto dell'app.
//!
//! Tutto ciò che può farla aspettare (comandi, elenchi, file) lavora in altri thread e torna qui
//! con `later`. Venti volte al secondo si leggono livelli e suoni in corso, ma si ridisegna solo
//! ciò che è cambiato; a finestra nascosta non si fa niente.
use crate::backend::Devices;
use crate::core::Core;
use crate::i18n::{t, tf};
use crate::settings::{Favorite, Settings};
use crate::{effects, online, paths, updates};
use serde_json::{json, Map, Value};
use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedPixelBuffer, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

slint::include_modules!();

const TILE: f32 = 118.0;
const GAP: f32 = 10.0;
const EDGE: f32 = 4.0; // spazio perché il riquadro cresca sotto il puntatore
const FAVORITES: i32 = 0;
const ONLINE: i32 = 1;
const LOCAL: i32 = 2;

thread_local!(static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) });

/// Esegue qualcosa nel thread della finestra.
fn later(f: impl FnOnce(&Rc<Ui>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = UI.with_borrow(Clone::clone) {
            f(&ui);
        }
    });
}

/// PalMix aperto una seconda volta, magari dal sottofondo.
pub fn show() {
    later(|ui| ui.present());
}

pub fn quit() {
    let _ = slint::quit_event_loop();
}

type Job = Box<dyn FnOnce(&Arc<Core>) + Send>;

/// Un suono dell'elenco mostrato.
#[derive(Clone)]
struct Entry {
    id: String,
    title: String,
    color: String,
}

#[derive(Default)]
struct Data {
    changes: u32, // versione delle impostazioni già mostrata
    settings: Settings,
    devices: Devices,
    mic_ids: Vec<String>,
    app_ids: Vec<String>,
    entries: Vec<Entry>, // ciò che la griglia mostra adesso
    local: Vec<Entry>,
    favorites: HashSet<String>,
    playing: Vec<(String, f32)>,
    loading: Vec<String>,
    now: Vec<String>,
    seen: HashSet<String>,
    page: u32,
    run: u32, // cambia a ogni ricerca: le risposte alla precedente vanno ignorate
    busy: bool,
    end: bool,
    first: usize, // primo suono con un riquadro
    pending: Map<String, Value>, // cursori mossi e non ancora inviati
    action_error: String,
    asked: bool,
    updating: bool,
    list: usize,
}

pub struct Ui {
    pub window: Main,
    core: Arc<Core>,
    jobs: Sender<Job>,
    data: RefCell<Data>,
    tiles: Rc<VecModel<Sound>>,
    restart: Cell<bool>,
    devices_at: Cell<Option<Instant>>,
}

/// Apre la finestra e aspetta la chiusura. Vero se bisogna ripartire dopo un aggiornamento.
pub fn run(core: &Arc<Core>) -> Result<bool, slint::PlatformError> {
    let ui = open(core)?;
    slint::run_event_loop_until_quit()?;
    let restart = ui.restart.get();
    let _ = ui.window.hide();
    Ok(restart)
}

pub fn open(core: &Arc<Core>) -> Result<Rc<Ui>, slint::PlatformError> {
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()?;
    let _ = slint::set_xdg_app_id(paths::app_id());
    let window = Main::new()?;
    let (jobs, queue) = channel::<Job>();
    {
        let core = core.clone();
        std::thread::spawn(move || queue.into_iter().for_each(|job| job(&core))); // comandi, uno alla volta e in ordine
    }
    let ui = Rc::new(Ui {
        window, core: core.clone(), jobs, data: RefCell::default(), tiles: Rc::new(VecModel::default()), restart: Cell::new(false),
        devices_at: Cell::new(None),
    });
    UI.set(Some(ui.clone()));
    ui.connect();
    ui.translate();
    ui.window.show()?;
    ui.choose(ONLINE);
    ui.load_local();
    let timer = Box::leak(Box::new(slint::Timer::default()));
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), || {
        if let Some(ui) = UI.with_borrow(Clone::clone) {
            ui.tick();
        }
    });
    let core = core.clone();
    std::thread::spawn(move || {
        let missing = core.engine.backend.lock().unwrap().setup();
        later(move |ui| ui.window.set_setup_text(missing.map(|m| t(&m.0)).unwrap_or_default().into()));
    });
    updates::works();
    Ok(ui)
}

fn strings(list: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from_iter(list.into_iter().map(SharedString::from)))
}

fn position(ids: &[String], id: &str) -> usize {
    ids.iter().position(|x| x == id).unwrap_or(0)
}

/// Titolo di un suono di cui si conosce solo il file.
fn file_title(id: &str) -> String {
    let name = id.rsplit(['/', '\\']).next().unwrap_or(id);
    name.rsplit_once('.').map_or(name, |(s, _)| s).into()
}

/// Confronto senza maiuscole né accenti.
fn plain(text: &str) -> String {
    text.to_lowercase().chars().map(|c| match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a', 'è' | 'é' | 'ê' | 'ë' => 'e', 'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o', 'ù' | 'ú' | 'û' | 'ü' => 'u', 'ç' => 'c', 'ñ' => 'n', c => c,
    }).collect()
}

fn percent(level: f32) -> f32 {
    (1.0 + 20.0 * level.max(1e-4).log10() / 54.0).clamp(0.0, 1.0)
}

/// Stessa luminosità per tutti i riquadri, così il testo si legge sempre (come oklch nella pagina).
fn tile_color(id: &str, color: &str) -> Color {
    const PALETTE: [u32; 8] = [0xff6a5e, 0xffb53d, 0x5fd38a, 0x35c4d8, 0x5b8cff, 0xb07cff, 0xff74b8, 0xb9d84a];
    let given = color.strip_prefix('#').and_then(|c| u32::from_str_radix(c, 16).ok());
    let bright = given.filter(|c| c.to_be_bytes()[1..].iter().any(|b| *b > 90));
    let rgb = bright.unwrap_or_else(|| {
        let h = id.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
        PALETTE[h as usize % PALETTE.len()]
    });
    let [_, r, g, b] = rgb.to_be_bytes().map(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let (mut a, mut b) = (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s);
    let chroma = a.hypot(b);
    if chroma > 0.15 {
        (a, b) = (a * 0.15 / chroma, b * 0.15 / chroma);
    }
    let l = (0.76 + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (0.76 - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (0.76 - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let out = |v: f32| {
        let v = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Color::from_rgb_u8(
        out(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        out(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        out(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
    )
}

/// Apre un indirizzo o una cartella con il programma del sistema.
fn open_outside(target: &std::ffi::OsStr) {
    #[cfg(windows)]
    unsafe {
        use windows::core::{w, HSTRING};
        use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL);
    }
    #[cfg(not(windows))]
    if let Ok(mut child) = std::process::Command::new("xdg-open").arg(target).stdout(std::process::Stdio::null()).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

macro_rules! on {
    ($ui:ident . $event:ident ( $($arg:ident),* ) $body:block) => {{
        let weak = Rc::downgrade($ui);
        $ui.window.$event(move |$($arg),*| {
            if let Some($ui) = weak.upgrade() { $body }
        });
    }};
}

impl Ui {
    fn connect(self: &Rc<Self>) {
        let ui = self;
        let w = &ui.window;
        w.set_app_name(paths::name().into());
        w.set_updates_enabled(ui.core.updater.state.lock().unwrap().enabled);
        w.set_sounds(ModelRc::from(ui.tiles.clone()));
        w.global::<Tr>().on_translate(|text, _| t(&text).into());

        on!(ui.on_power() {
            let on = !ui.core.engine.running();
            ui.window.set_power_busy(true);
            ui.act(move |core| {
                let result = core.power(on);
                later(|ui| ui.window.set_power_busy(false));
                result
            });
        });
        on!(ui.on_set_number(name, value) {
            // i cursori si muovono molto in fretta: si invia al massimo uno stato per giro
            ui.data.borrow_mut().pending.insert(name.into(), json!(value / 100.0));
        });
        on!(ui.on_set_switch(name, value) {
            if name == "denoise_full" {
                ui.set(json!({"denoise_model": if value { "full" } else { "light" }}));
            } else {
                ui.set(json!({name.as_str(): value}));
            }
        });
        on!(ui.on_pick_mic(i) {
            let id = ui.data.borrow().mic_ids.get(i as usize).cloned();
            ui.set(json!({"mic": id}));
        });
        on!(ui.on_pick_app(i) {
            let id = ui.data.borrow().app_ids.get(i as usize).cloned();
            ui.set(json!({"app": id}));
        });
        on!(ui.on_pick_list(i) {
            ui.data.borrow_mut().list = i as usize;
            ui.window.set_list(i);
            ui.choose(ONLINE);
        });
        on!(ui.on_pick_language(i) {
            let lang = ["", "it", "en"][i.clamp(0, 2) as usize];
            ui.set(json!({"lang": lang}));
            ui.act(|_| { later(|ui| ui.translate()); Ok(()) });
        });
        on!(ui.on_refresh_devices() { ui.load_devices(); });
        on!(ui.on_chip(id) {
            // subito, così due clic veloci non si annullano
            let on = {
                let mut d = ui.data.borrow_mut();
                let list = &mut d.settings.effects;
                if !list.iter().any(|e| *e == id.as_str()) {
                    if effects::is_voice(&id) {
                        list.retain(|e| !effects::is_voice(e)); // una voce prende il posto dell'altra, gli effetti si sommano
                    }
                    list.push(id.into());
                } else {
                    list.retain(|e| *e != id.as_str());
                }
                list.clone()
            };
            ui.show_chips();
            ui.set(json!({"effects": on}));
        });
        on!(ui.on_pick_source(i) { ui.window.set_search("".into()); ui.choose(i); });
        on!(ui.on_searched() {
            if ui.window.get_source() != ONLINE {
                return ui.choose(ui.window.get_source());
            }
            // si cerca quando si smette di scrivere
            let weak = Rc::downgrade(&ui);
            let text = ui.window.get_search();
            slint::Timer::single_shot(Duration::from_millis(350), move || {
                if let Some(ui) = weak.upgrade() {
                    if ui.window.get_source() == ONLINE && ui.window.get_search() == text {
                        ui.choose(ONLINE);
                    }
                }
            });
        });
        on!(ui.on_layout() { ui.layout(); });
        on!(ui.on_play(slot) {
            let entry = ui.entry(slot);
            if let Some(e) = entry { ui.toggle(e.id); }
        });
        on!(ui.on_star(slot) {
            let Some(e) = ui.entry(slot) else { return };
            let on = !ui.data.borrow().favorites.contains(&e.id);
            let title = e.title.chars().take(300).collect();
            ui.act(move |core| core.favorite(Favorite { id: e.id, title, color: e.color }, on));
        });
        on!(ui.on_digit(n) {
            let id = ui.data.borrow().settings.favorites.get(n as usize - 1).map(|f| f.id.clone());
            if let Some(id) = id { ui.toggle(id); }
        });
        on!(ui.on_stop_one(i) {
            let id = ui.data.borrow().now.get(i as usize).cloned();
            if let Some(id) = id { ui.core.engine.stop_sounds(Some(&id)); }
        });
        on!(ui.on_stop_all() { ui.core.engine.stop_sounds(None); });
        on!(ui.on_add_files() {
            let _ = &ui;
            std::thread::spawn(|| {
                let files = rfd::FileDialog::new().set_title(t("Aggiungi file")).add_filter("MP3, WAV", &["mp3", "wav", "MP3", "WAV"]).pick_files();
                later(|ui| ui.add_files(files.unwrap_or_default()));
            });
        });
        on!(ui.on_open_folder() { let _ = &ui; open_outside(paths::sounds().as_os_str()); });
        on!(ui.on_rescan() { ui.load_local(); });
        on!(ui.on_load_more() { ui.load_online(); });
        on!(ui.on_open_link(what) {
            let url = if what == "cable" { "https://vb-audio.com/Cable/".into() } else { ui.core.updater.state.lock().unwrap().url.clone() };
            open_outside(url.as_ref());
        });
        on!(ui.on_check_update() {
            ui.data.borrow_mut().asked = true;
            ui.window.set_checking(true);
            let core = ui.core.clone();
            std::thread::spawn(move || {
                core.updater.check(false);
                later(|ui| ui.window.set_checking(false));
            });
        });
        on!(ui.on_install_update() {
            ui.data.borrow_mut().updating = true;
            let core = ui.core.clone();
            std::thread::spawn(move || {
                let done = core.updater.install();
                later(move |ui| {
                    ui.data.borrow_mut().updating = false;
                    if done {
                        ui.restart.set(true);
                        quit();
                    }
                });
            });
        });
        on!(ui.on_open_phone() { ui.show_phone(); ui.window.set_phone_open(true); });
        on!(ui.on_set_lan(on) {
            ui.act(move |core| {
                core.set_lan(on);
                later(|ui| ui.show_phone());
                Ok(())
            });
        });
        on!(ui.on_background_app() { let _ = ui.window.hide(); });
        w.on_quit(quit);
        // la X chiede sempre: chiudere tutto o nascondere solo la finestra
        let weak = w.as_weak();
        w.window().on_close_requested(move || {
            if let Some(w) = weak.upgrade() {
                w.set_phone_open(false);
                w.set_close_open(true);
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        let dropped = RefCell::new(Vec::new());
        w.window().on_winit_window_event(move |_, event| {
            if let winit::event::WindowEvent::DroppedFile(path) = event {
                // ne arriva uno alla volta: si aggiungono tutti insieme
                dropped.borrow_mut().push(path.clone());
                let files = dropped.take();
                later(|ui| ui.add_files(files));
            }
            EventResult::Propagate
        });
    }

    fn present(&self) {
        let _ = self.window.show();
        self.window.window().set_minimized(false);
        self.window.window().with_winit_window(|w: &winit::window::Window| w.focus_window());
    }

    // --- comandi ---

    /// Comando dell'utente, in un altro thread: se non riesce si mostra il motivo.
    fn act(&self, job: impl FnOnce(&Arc<Core>) -> Result<(), String> + Send + 'static) {
        let _ = self.jobs.send(Box::new(move |core| {
            let error = job(core).err().unwrap_or_default();
            later(|ui| ui.data.borrow_mut().action_error = error);
        }));
    }

    fn set(&self, patch: Value) {
        self.act(move |core| core.change(patch));
    }

    /// Un clic avvia, un altro mentre suona (o si carica) ferma.
    fn toggle(&self, id: String) {
        let (playing, loading) = self.core.engine.playing();
        if loading.contains(&id) || playing.iter().any(|(n, _)| *n == id) {
            self.core.engine.stop_sounds(Some(&id));
            self.data.borrow_mut().action_error.clear();
        } else {
            self.act(move |core| core.play(&id));
        }
    }

    // --- stato -> finestra ---

    pub fn tick(self: &Rc<Self>) {
        if !self.window.window().is_visible() || self.window.window().is_minimized() {
            return;
        }
        let w = &self.window;
        let pending = std::mem::take(&mut self.data.borrow_mut().pending);
        if !pending.is_empty() {
            self.set(Value::Object(pending));
        } else if self.data.borrow().changes != self.core.changes.load(Relaxed) {
            self.show_settings();
        }

        let on = self.core.engine.running();
        w.set_on(on);
        let [mic, pc, sb, out] = self.core.engine.shared.levels().map(percent);
        let step = |v: f32| (v * 150.0).round() / 150.0; // variazioni invisibili non fanno ridisegnare
        w.set_mic_level(step(mic));
        w.set_pc_level(step(pc));
        w.set_sb_level(step(sb));
        w.set_out_level((out * 24.0).round() as i32);
        let dropouts = self.core.engine.xruns.load(Relaxed);
        w.set_xruns(if dropouts > 5 { tf("{n} interruzioni", &[("n", &dropouts)]).into() } else { "".into() });

        let (playing, loading) = self.core.engine.playing();
        if !playing.is_empty() || playing != self.data.borrow().playing || loading != self.data.borrow().loading {
            {
                let mut d = self.data.borrow_mut();
                (d.playing, d.loading) = (playing, loading);
            }
            self.show_playing();
        }
        self.show_update();
        let error = Some(self.data.borrow().action_error.clone()).filter(|e| !e.is_empty()).unwrap_or_else(|| self.core.engine.error());
        w.set_error(if error == w.get_setup_text().as_str() { String::new() } else { error }.into()); // già scritto sopra
        if self.devices_at.get().is_none_or(|at| at.elapsed() > Duration::from_secs(10)) {
            self.load_devices();
        }
    }

    fn show_settings(self: &Rc<Self>) {
        let changes = self.core.changes.load(Relaxed);
        let s = self.core.get();
        let w = &self.window;
        for (value, now, set) in [
            (s.mic_vol, w.get_mic_vol(), Main::set_mic_vol as fn(&Main, f32)), (s.pc_vol, w.get_pc_vol(), Main::set_pc_vol),
            (s.sb_vol, w.get_sb_vol(), Main::set_sb_vol), (s.intensity, w.get_intensity(), Main::set_intensity),
        ] {
            let value = (value * 100.0).round();
            if value != now {
                set(w, value);
            }
        }
        w.set_mic_muted(s.mic_muted);
        w.set_pc_muted(s.pc_muted);
        w.set_bypass(s.bypass);
        w.set_monitor(s.monitor);
        w.set_denoise(s.denoise);
        w.set_denoise_full(s.denoise_model == "full");
        w.set_hear(s.hear);
        w.set_auto_on(s.auto_on);
        w.set_lan(s.lan);
        w.set_mic_name(self.core.mic_name().into());
        w.set_language(match s.lang.as_str() { "it" => 1, "en" => 2, _ => 0 });
        let old = {
            let mut d = self.data.borrow_mut();
            d.changes = changes;
            d.favorites = s.favorites.iter().map(|f| f.id.clone()).collect();
            std::mem::replace(&mut d.settings, s)
        };
        let (effects, favorites, devices) = {
            let d = self.data.borrow();
            let n = &d.settings;
            (old.effects != n.effects, old.favorites != n.favorites, old.mic != n.mic || old.app != n.app)
        };
        if effects || w.get_voices().row_count() == 0 {
            self.show_chips();
        }
        if devices {
            self.show_devices();
        }
        if favorites {
            if w.get_source() == FAVORITES { self.refill(false) } else { self.layout() }
        }
    }

    fn show_chips(&self) {
        let d = self.data.borrow();
        let chips = |list: &[(&str, &str)]| -> Vec<Chip> {
            list.iter().map(|(id, text)| Chip { id: (*id).into(), text: t(text).into(), on: d.settings.effects.iter().any(|e| e == id) }).collect()
        };
        // si aggiornano sul posto, così il colore cambia con la sua animazione
        let update = |model: ModelRc<Chip>, new: Vec<Chip>, set: &dyn Fn(ModelRc<Chip>)| {
            if model.row_count() != new.len() {
                return set(ModelRc::new(VecModel::from(new)));
            }
            for (i, c) in new.into_iter().enumerate() {
                if model.row_data(i).as_ref() != Some(&c) {
                    model.set_row_data(i, c);
                }
            }
        };
        update(self.window.get_voices(), chips(&effects::VOICES), &|m| self.window.set_voices(m));
        update(self.window.get_effects(), chips(&effects::EFFECTS), &|m| self.window.set_effects(m));
    }

    /// Testi che dipendono dalla lingua e non sono scritti nell'interfaccia.
    fn translate(self: &Rc<Self>) {
        let tr = self.window.global::<Tr>();
        tr.set_lang(tr.get_lang() + 1);
        if self.data.borrow().changes == 0 {
            self.show_settings();
            self.data.borrow_mut().list = usize::from(crate::i18n::language() != "it");
        }
        self.show_chips();
        self.show_devices();
        self.window.set_lists(strings(online::LISTS.iter().map(|(_, name, _)| t(name))));
        self.window.set_list(self.data.borrow().list as i32);
    }

    fn show_playing(self: &Rc<Self>) {
        let now: Vec<String> = {
            let d = self.data.borrow();
            let mut now: Vec<String> = d.playing.iter().map(|(n, _)| n.clone()).collect();
            now.extend(d.loading.iter().filter(|n| !now.contains(n)).cloned().collect::<Vec<_>>());
            now
        };
        if now != self.data.borrow().now {
            let titles: Vec<String> = now.iter().map(|id| self.title_of(id)).collect();
            self.window.set_now(strings(titles));
            self.data.borrow_mut().now = now;
        }
        self.layout();
    }

    fn title_of(&self, id: &str) -> String {
        let d = self.data.borrow();
        d.entries.iter().find(|e| e.id == id).map(|e| e.title.clone())
            .or_else(|| d.settings.favorites.iter().find(|f| f.id == id).map(|f| f.title.clone()))
            .unwrap_or_else(|| file_title(id))
    }

    fn show_update(&self) {
        let u = self.core.updater.state.lock().unwrap().clone();
        let d = self.data.borrow();
        let text = if u.full { "È uscito PalMix {version}. Questa volta serve il pacchetto completo." } else { "È uscito PalMix {version}." };
        let news = if u.version.is_empty() { String::new() } else if !u.error.is_empty() { u.error.clone() } else { tf(text, &[("version", &u.version)]) };
        self.window.set_news(news.into());
        self.window.set_news_full(u.full);
        self.window.set_updating(u.busy || d.updating);
        let extra = if !u.version.is_empty() { String::new() } else if !u.error.is_empty() { u.error } else if u.latest && d.asked { t("È l'ultima versione.") } else { String::new() };
        let version = format!("PalMix {}", updates::version());
        self.window.set_version_text(if extra.is_empty() { version } else { format!("{version}. {extra}") }.into());
    }

    // --- dispositivi ---

    fn load_devices(&self) {
        self.devices_at.set(Some(Instant::now()));
        let core = self.core.clone();
        std::thread::spawn(move || {
            let devices = core.engine.backend.lock().unwrap().devices();
            later(move |ui| {
                if ui.data.borrow().devices != devices {
                    ui.data.borrow_mut().devices = devices;
                    ui.show_devices();
                }
            });
        });
    }

    fn show_devices(&self) {
        let (mics, apps) = {
            let mut d = self.data.borrow_mut();
            let default = d.devices.default_mic.as_ref().and_then(|m| d.devices.mics.iter().find(|(id, _)| id == m)).map(|m| m.1.clone());
            let default = default.map_or_else(|| t("Predefinito"), |name| tf("Predefinito: {name}", &[("name", &name)]));
            let fill = |first: String, list: &[(String, String)], chosen: &str| -> (Vec<String>, Vec<String>) {
                let mut all = vec![(String::new(), first)];
                all.extend(list.iter().cloned());
                if !all.iter().any(|(id, _)| id == chosen) {
                    all.push((chosen.into(), tf("{name} (non in uso ora)", &[("name", &chosen)])));
                }
                all.into_iter().unzip()
            };
            let mics = fill(default, &d.devices.mics, &d.settings.mic);
            let apps = fill(t("Nessuna app"), &d.devices.apps, &d.settings.app);
            (d.mic_ids, d.app_ids) = (mics.0, apps.0);
            (mics.1, apps.1)
        };
        let d = self.data.borrow();
        self.window.set_mics(strings(mics));
        self.window.set_apps(strings(apps));
        self.window.set_mic(position(&d.mic_ids, &d.settings.mic) as i32);
        self.window.set_app(position(&d.app_ids, &d.settings.app) as i32);
    }

    // --- suoni ---

    /// Cambia scheda, elenco o ricerca: la griglia riparte dall'alto con una breve dissolvenza.
    fn choose(self: &Rc<Self>, source: i32) {
        self.window.set_source(source);
        self.window.set_board_offset(0.0);
        self.window.set_fresh(true);
        self.window.set_appear(0.0);
        let weak = self.window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(16), move || {
            if let Some(w) = weak.upgrade() {
                w.set_fresh(false);
                w.set_appear(1.0);
            }
        });
        self.window.set_retry("".into());
        if source == ONLINE {
            {
                let mut d = self.data.borrow_mut();
                d.run += 1;
                (d.page, d.busy, d.end) = (0, false, false);
                d.seen.clear();
                d.entries.clear();
            }
            self.window.set_empty("".into());
            self.layout();
            self.load_online();
        } else {
            self.refill(true);
        }
    }

    /// Preferiti e suoni locali, filtrati dalla ricerca.
    fn refill(self: &Rc<Self>, moved: bool) {
        let source = self.window.get_source();
        let search = plain(&self.window.get_search());
        let words: Vec<&str> = search.split_whitespace().collect();
        let nothing;
        {
            let mut d = self.data.borrow_mut();
            let all: Vec<Entry> = if source == FAVORITES {
                d.settings.favorites.iter().map(|f| Entry { id: f.id.clone(), title: f.title.clone(), color: f.color.clone() }).collect()
            } else {
                d.local.clone()
            };
            nothing = all.is_empty();
            d.entries = all.into_iter().filter(|e| { let title = plain(&e.title); words.iter().all(|w| title.contains(w)) }).collect();
        }
        let drag = paths::WINDOWS || std::env::var_os("WAYLAND_DISPLAY").is_none(); // con Wayland non arrivano i file trascinati
        let empty = if !self.data.borrow().entries.is_empty() { "" } else if !nothing { "Nessun suono con questo nome." } else if source == FAVORITES {
            "Ancora nessun preferito. Premi ☆ su un suono e lo ritrovi qui. I primi nove si suonano anche con i tasti da 1 a 9."
        } else if drag {
            "Qui vanno i tuoi file .mp3 e .wav. Premi Aggiungi file, oppure trascinali in questa finestra."
        } else {
            "Qui vanno i tuoi file .mp3 e .wav. Premi Aggiungi file."
        };
        self.window.set_empty(if empty.is_empty() { "".into() } else { t(empty).into() });
        if moved {
            self.window.set_board_offset(0.0);
        }
        self.layout();
    }

    fn entry(&self, slot: i32) -> Option<Entry> {
        let d = self.data.borrow();
        let n = self.tiles.row_count();
        let at = (d.first..d.first + n).find(|i| i % n.max(1) == slot as usize)?;
        d.entries.get(at).cloned()
    }

    /// Crea solo i riquadri che si vedono (più qualche riga) e li riusa scorrendo.
    fn layout(self: &Rc<Self>) {
        let (width, height) = (self.window.get_board_width(), self.window.get_board_height());
        if width < 50.0 {
            return;
        }
        let columns = ((width / 170.0) as usize).max(2);
        let row = TILE + GAP;
        let cell = (width - 2.0 * EDGE - GAP * (columns - 1) as f32) / columns as f32;
        let total = self.data.borrow().entries.len();
        let content = (total.div_ceil(columns) as f32 * row).max(0.0) + 70.0; // spazio per la barra dei suoni in corso
        self.window.set_sounds_height(if total == 0 { 0.0 } else { content });
        let offset = (-self.window.get_board_offset()).clamp(0.0, (content - height).max(0.0));
        let slots = ((height / row) as usize + 3) * columns;
        let first = ((offset / row) as usize).saturating_sub(1) * columns;
        self.data.borrow_mut().first = first;
        if self.tiles.row_count() != slots {
            self.tiles.set_vec(vec![Sound::default(); slots]);
        }
        {
            let d = self.data.borrow();
            let favorites = self.window.get_source() == FAVORITES && self.window.get_search().is_empty();
            for i in first..first + slots {
                let slot = i % slots;
                let old = self.tiles.row_data(slot).unwrap_or_default();
                let new = match d.entries.get(i) {
                    None => Sound { shown: false, playing: false, ..old.clone() },
                    Some(e) => {
                        let progress = d.playing.iter().find(|(n, _)| *n == e.id).map(|p| p.1);
                        Sound {
                            title: if old.title == e.title.as_str() { old.title.clone() } else { e.title.as_str().into() },
                            color: tile_color(&e.id, &e.color), x: EDGE + (i % columns) as f32 * (cell + GAP), y: 4.0 + (i / columns) as f32 * row, width: cell,
                            favorite: d.favorites.contains(&e.id), key: if favorites && i < 9 { i as i32 + 1 } else { 0 },
                            playing: progress.is_some(), loading: d.loading.contains(&e.id), progress: progress.unwrap_or(0.0), shown: true,
                        }
                    }
                };
                if new != old {
                    self.tiles.set_row_data(slot, new);
                }
            }
        }
        if self.window.get_source() == ONLINE && total > 0 && content - offset - height < 600.0 && self.window.get_retry().is_empty() {
            self.load_online();
        }
    }

    fn load_online(self: &Rc<Self>) {
        let (run, page, which) = {
            let mut d = self.data.borrow_mut();
            if d.busy || d.end || self.window.get_source() != ONLINE {
                return;
            }
            d.busy = true;
            (d.run, d.page + 1, online::LISTS[d.list.min(online::LISTS.len() - 1)].0)
        };
        self.window.set_retry("".into());
        let query: String = self.window.get_search().trim().chars().take(100).collect();
        std::thread::spawn(move || {
            let result = online::page(&query, which, page);
            later(move |ui| {
                if ui.data.borrow().run != run {
                    return;
                }
                let mut d = ui.data.borrow_mut();
                d.busy = false;
                match result {
                    Ok(items) => {
                        d.page = page;
                        d.end = items.is_empty();
                        for i in items {
                            if d.seen.insert(i.id.clone()) {
                                d.entries.push(Entry { id: i.id, title: i.title, color: i.color });
                            }
                        }
                        let nothing = d.entries.is_empty();
                        drop(d);
                        ui.window.set_empty(if nothing { t("Myinstants non ha suoni con questo nome.").into() } else { "".into() });
                    }
                    Err(e) => {
                        drop(d);
                        ui.window.set_retry(tf("{error}. Riprova", &[("error", &e)]).into());
                    }
                }
                ui.layout();
            });
        });
    }

    fn load_local(&self) {
        let core = self.core.clone();
        std::thread::spawn(move || {
            let names = core.engine.scan_sounds();
            later(move |ui| {
                let entry = |id: String| Entry { title: id.rsplit_once('.').map_or(id.as_str(), |(s, _)| s).into(), id, color: String::new() };
                ui.data.borrow_mut().local = names.into_iter().map(entry).collect();
                if ui.window.get_source() == LOCAL {
                    ui.refill(false);
                }
            });
        });
    }

    pub fn add_files(&self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        let core = self.core.clone();
        std::thread::spawn(move || {
            let (mut problems, mut added) = (Vec::new(), false);
            for f in files {
                let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let result = match f.metadata() {
                    Ok(m) if m.len() > 40_000_000 => Err(tf("{name} supera i 40 MB", &[("name", &name)])),
                    _ => std::fs::read(&f).map_err(|e| e.to_string()).and_then(|data| core.engine.add_sound(&name, data)),
                };
                match result {
                    Ok(_) => added = true,
                    Err(e) => problems.push(e),
                }
            }
            later(move |ui| {
                ui.data.borrow_mut().action_error = problems.join(". ");
                if added {
                    ui.window.set_search("".into());
                    ui.choose(LOCAL);
                }
                ui.load_local();
            });
        });
    }

    // --- telefono ---

    fn show_phone(&self) {
        let s = self.core.get();
        let (url, error) = self.core.lan.address(&s.token);
        self.window.set_lan(s.lan);
        self.window.set_has_qr(!url.is_empty());
        if let Ok(code) = qrcode::QrCode::with_error_correction_level(url.as_bytes(), qrcode::EcLevel::M) {
            let n = code.width();
            let side = (n + 4) as u32; // due moduli di margine per lato
            let mut image = SharedPixelBuffer::<slint::Rgb8Pixel>::new(side, side);
            let colors = code.to_colors();
            for (i, p) in image.make_mut_slice().iter_mut().enumerate() {
                let (x, y) = ((i as u32 % side) as i32 - 2, (i as u32 / side) as i32 - 2);
                let inside = (0..n as i32).contains(&x) && (0..n as i32).contains(&y);
                let dark = inside && colors[y as usize * n + x as usize] == qrcode::Color::Dark;
                *p = if dark { slint::Rgb8Pixel::new(0x1c, 0x19, 0x17) } else { slint::Rgb8Pixel::new(255, 255, 255) };
            }
            self.window.set_qr(slint::Image::from_rgb8(image));
        }
        let text = if !error.is_empty() { error } else if !url.is_empty() {
            t("Inquadra il codice col telefono, collegato alla stessa rete. Vale come chiave: non condividerlo.")
        } else {
            t("Attiva l'accesso per vedere il codice da inquadrare. Usalo solo su reti di cui ti fidi.")
        };
        self.window.set_phone_text(text.into());
    }
}
