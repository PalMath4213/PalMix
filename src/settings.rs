//! Impostazioni salvate, nello stesso formato delle versioni precedenti.
use crate::effects;
use crate::i18n::t;
use crate::paths;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Favorite {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mic: String, // vuoto = microfono predefinito di sistema
    pub app: String, // vuoto = nessuna app
    pub mic_vol: f32,
    pub pc_vol: f32,
    pub sb_vol: f32,
    pub mic_muted: bool,
    pub pc_muted: bool,
    pub bypass: bool,
    pub monitor: bool,
    pub denoise: bool,
    pub denoise_model: String, // "light" o "full"
    pub hear: bool,            // la propria voce in cuffia
    pub effects: Vec<String>,
    pub intensity: f32,
    pub favorites: Vec<Favorite>,
    pub auto_on: bool, // accende il microfono virtuale all'avvio
    pub lan: bool,
    pub lang: String, // vuoto = come il sistema
    #[serde(skip_serializing_if = "String::is_empty")]
    pub token: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mic: String::new(), app: String::new(), mic_vol: 1.0, pc_vol: 0.5, sb_vol: 0.7, mic_muted: false, pc_muted: false,
            bypass: false, monitor: false, denoise: false, denoise_model: "light".into(), hear: false, effects: vec![],
            intensity: 0.5, favorites: vec![], auto_on: false, lan: false, lang: String::new(), token: String::new(),
        }
    }
}

/// Colori proposti: nome e valore. Il primo è quello di base.
pub const THEMES: [(&str, &str); 8] = [
    ("Grigio", ""), ("Blu", "#0346ff"), ("Turchese", "#00a7c4"), ("Verde", "#0c9d4b"),
    ("Arancione", "#e8710a"), ("Rosso", "#e0263c"), ("Rosa", "#f2389b"), ("Viola", "#8a3ffc"),
];

/// "#rrggbb", oppure vuoto.
pub fn is_color(c: &str) -> bool {
    c.is_empty() || (c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn random_key(bytes: usize) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut raw = vec![0u8; bytes];
    getrandom::fill(&mut raw).expect("numeri casuali non disponibili");
    raw.iter().map(|b| LETTERS[(b & 63) as usize] as char).collect()
}

impl Settings {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(paths::config()).unwrap_or_default();
        Self::parse(&text)
    }

    fn parse(text: &str) -> Self {
        // una voce rovinata non deve far perdere le altre
        let mut all = serde_json::to_value(Settings::default()).unwrap();
        let mut old = false;
        if let Ok(Value::Object(saved)) = serde_json::from_str(text) {
            old = !saved.contains_key("denoise_model") && saved.get("denoise") == Some(&Value::Bool(true));
            for (k, v) in saved {
                let mut attempt = all.clone();
                attempt[&k] = v;
                if serde_json::from_value::<Settings>(attempt.clone()).is_ok() {
                    all = attempt;
                }
            }
        }
        let mut s: Settings = serde_json::from_value(all).unwrap_or_default();
        if old {
            s.denoise_model = "full".into(); // chi usava già l'antirumore ritrova quello di prima
        }
        for v in [&mut s.mic_vol, &mut s.pc_vol, &mut s.sb_vol] {
            *v = v.clamp(0.0, 2.0);
        }
        s.intensity = s.intensity.clamp(0.0, 1.0);
        s.effects.retain(|e| effects::index_of(e).is_some());
        // riaprendo l'app non ci si ritrova muti né con l'eco
        (s.bypass, s.mic_muted, s.hear) = (false, false, false);
        if s.token.is_empty() {
            s.token = random_key(12);
        }
        s
    }

    pub fn save(&self) {
        let path = paths::config();
        let result = (|| {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("tmp");
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600); // contiene il codice di accesso dalla LAN
            std::io::Write::write_all(&mut options.open(&tmp)?, &serde_json::to_vec_pretty(self)?)?;
            std::fs::rename(&tmp, &path)
        })();
        if let Err(e) = result {
            eprintln!("impostazioni: {e}");
        }
    }

    /// Applica una modifica parziale, rifiutando ciò che non è valido.
    pub fn patch(&mut self, patch: Value) -> Result<(), String> {
        let bad = || t("Richiesta non valida");
        let Value::Object(patch) = patch else { return Err(bad()) };
        let mut all = serde_json::to_value(&*self).map_err(|_| bad())?;
        for (k, v) in patch {
            if v.is_null() {
                continue;
            }
            if matches!(k.as_str(), "token" | "favorites" | "lan") || (all.get(&k).is_none()) {
                return Err(bad());
            }
            all[&k] = v;
        }
        let new: Settings = serde_json::from_value(all).map_err(|_| bad())?;
        if new.effects.iter().any(|e| effects::index_of(e).is_none()) {
            return Err(t("Effetto sconosciuto"));
        }
        if new.effects.iter().filter(|e| effects::is_voice(e)).count() > 1 {
            return Err(t("Si può usare una sola voce alla volta"));
        }
        let volume = |v: f32| (0.0..=2.0).contains(&v);
        if ![new.mic_vol, new.pc_vol, new.sb_vol].into_iter().all(volume) || !(0.0..=1.0).contains(&new.intensity)
            || !matches!(new.lang.as_str(), "" | "it" | "en") || !matches!(new.denoise_model.as_str(), "light" | "full") {
            return Err(bad());
        }
        *self = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_settings_are_kept() {
        let s = Settings::parse(r##"{"mic":"m","mic_vol":9,"pc_vol":"x","denoise":true,"mic_muted":true,"boh":1,"token":"abc",
            "favorites":[{"id":"/media/sounds/a.mp3","title":"A","color":"#000000"}],"effects":["robot","sparito"]}"##);
        assert_eq!((s.mic.as_str(), s.mic_vol, s.pc_vol, s.token.as_str()), ("m", 2.0, 0.5, "abc"));
        assert_eq!((s.denoise_model.as_str(), s.mic_muted, s.favorites.len()), ("full", false, 1));
        assert_eq!(s.effects, ["robot"]);
        assert_eq!(Settings::parse("rotto{").denoise_model, "light");
    }

    #[test]
    fn patches_are_checked() {
        let mut s = Settings::default();
        assert!(s.patch(json!({"mic_vol": 1.5, "effects": ["woman", "echo"]})).is_ok());
        assert!(THEMES.iter().all(|(_, c)| is_color(c)) && !is_color("blu") && !is_color("#12345g"));
        for bad in [json!({"mic_vol": 3}), json!({"token": "x"}), json!({"effects": ["woman", "man"]}), json!({"effects": ["x"]}),
                    json!({"lang": "fr"}), json!({"boh": 1}), json!([1]), json!({"mic_vol": "a"})] {
            assert!(s.patch(bad).is_err());
        }
        assert_eq!((s.mic_vol, s.effects.len()), (1.5, 2));
    }
}
