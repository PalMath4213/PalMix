//! Il cuore dell'app: la finestra e il telefono passano entrambi da qui.
use crate::engine::{Engine, CHANNELS};
use crate::look::{Look, Stamp};
use crate::i18n::{language, set_language, t, tf};
use crate::server::Lan;
use crate::settings::{is_color, Favorite, Settings, THEMES};
use crate::updates::{self, Updater};
use crate::waves::Waves;
use crate::{effects, online, paths};
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Core {
    pub settings: Mutex<Settings>,
    pub engine: Arc<Engine>,
    pub waves: Arc<Waves>,
    pub updater: Updater,
    pub lan: Lan,
    look: Mutex<(Look, Stamp)>,
    pub closing: AtomicBool,
    pub changes: AtomicU32, // cresce a ogni modifica delle impostazioni: la finestra ridisegna solo allora
}

pub type Reply = Result<(), String>;

impl Core {
    pub fn new(port: u16, lan: bool) -> Arc<Self> {
        let mut settings = Settings::load();
        settings.lan |= lan;
        set_language(&settings.lang);
        settings.save();
        let _ = std::fs::create_dir_all(paths::sounds());
        let engine = Engine::new(paths::sounds());
        engine.scan_sounds();
        Arc::new(Core {
            settings: Mutex::new(settings), waves: Waves::new(engine.clone()), engine, updater: Updater::default(), lan: Lan::new(port),
            look: Mutex::new((Look::load(), Look::stamp())), closing: AtomicBool::new(false), changes: AtomicU32::new(1),
        })
    }

    /// Una volta al secondo, finché l'app è aperta.
    pub fn watch(self: &Arc<Self>) {
        if std::env::var_os("PALMIX_ON").is_some() || self.get().auto_on {
            if let Err(e) = self.power(true) {
                self.engine.set_error(tf("Microfono virtuale: {e}", &[("e", &e)]));
            }
        }
        while !self.closing.load(Relaxed) {
            self.engine.tick(&self.get(), false);
            self.refresh_look();
            self.lan.sync(self);
            if self.updater.due() {
                let core = self.clone();
                std::thread::spawn(move || core.updater.check(true));
            }
            std::thread::park_timeout(Duration::from_secs(1));
        }
    }

    pub fn get(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    fn edit<R>(&self, f: impl FnOnce(&mut Settings) -> R) -> (Settings, R) {
        let mut s = self.settings.lock().unwrap();
        let result = f(&mut s);
        s.save();
        self.changes.fetch_add(1, Relaxed);
        (s.clone(), result)
    }

    pub fn change(&self, patch: Value) -> Reply {
        let links = ["mic", "app", "monitor", "hear"].iter().any(|k| patch.get(k).is_some());
        let (s, result) = self.edit(|s| s.patch(patch));
        result?;
        set_language(&s.lang);
        self.engine.apply(&s);
        if links {
            self.engine.tick(&s, true);
        }
        Ok(())
    }

    pub fn look(&self) -> Look {
        self.look.lock().unwrap().0.clone()
    }

    /// Rilegge il tema se PalMix Temi l'ha cambiato.
    pub fn refresh_look(&self) {
        let mut l = self.look.lock().unwrap();
        let stamp = Look::stamp();
        if l.1 != stamp {
            *l = (Look::load(), stamp);
            self.changes.fetch_add(1, Relaxed);
        }
    }

    pub fn set_color(&self, color: &str) -> Reply {
        if !is_color(color) {
            return Err(t("Richiesta non valida"));
        }
        self.refresh_look();
        let mut l = self.look.lock().unwrap();
        l.0.color = color.into();
        l.0.save();
        l.1 = Look::stamp();
        self.changes.fetch_add(1, Relaxed);
        Ok(())
    }

    pub fn favorite(&self, f: Favorite, on: bool) -> Reply {
        let color = is_color(&f.color);
        if f.id.is_empty() || f.id.len() > 500 || f.title.chars().count() > 300 || !color {
            return Err(t("Richiesta non valida"));
        }
        self.edit(|s| {
            s.favorites.retain(|x| x.id != f.id);
            if on {
                s.favorites.push(f);
            }
        });
        Ok(())
    }

    pub fn power(&self, on: bool) -> Reply {
        if on {
            return self.engine.start(&self.get());
        }
        self.engine.stop();
        Ok(())
    }

    pub fn play(&self, name: &str) -> Reply {
        if !self.engine.knows(name) {
            return Err(t("Suono non trovato: forse è stato tolto dalla cartella"));
        }
        self.engine.play(name)
    }

    pub fn set_lan(self: &Arc<Self>, on: bool) {
        self.edit(|s| s.lan = on);
        self.lan.sync(self);
    }

    pub fn mic_name(&self) -> String {
        crate::backend::mic_name()
    }

    /// Stato completo, come lo legge la pagina del telefono.
    pub fn state(&self) -> Value {
        let mut settings = self.get();
        settings.token.clear(); // vuoto = non viene scritto
        let (playing, loading) = self.engine.playing();
        let levels: Map<_, _> = CHANNELS.iter().zip(self.engine.shared.levels()).map(|(k, v)| (k.to_string(), json!(v))).collect();
        json!({
            "app": "palmix", "on": self.engine.running(), "mic_name": self.mic_name(), "settings": settings, "theme": self.look(), "levels": levels,
            "playing": playing.into_iter().map(|(k, v)| (k, json!(v))).collect::<Map<_, _>>(), "loading": loading,
            "xruns": self.engine.xruns.load(Relaxed), "update": *self.updater.state.lock().unwrap(), "error": self.engine.error(),
        })
    }

    /// Dati che cambiano di rado.
    pub fn info(&self) -> Value {
        let names = |list: &[(&str, &str)]| list.iter().map(|(k, v)| (k.to_string(), json!(t(v)))).collect::<Map<_, _>>();
        let lists: Vec<_> = online::LISTS.iter().map(|(k, v, _)| (*k, *v)).collect();
        json!({
            "version": updates::version(), "lang": language(), "voices": names(&effects::VOICES), "effects": names(&effects::EFFECTS),
            "lists": names(&lists), "themes": THEMES.map(|(name, color)| json!([t(name), color])), "setup": null, "local": false,
        })
    }

    pub fn close(&self) {
        self.closing.store(true, Relaxed);
        self.lan.stop();
        self.engine.stop(); // il microfono virtuale sparisce sempre
    }
}
