//! Dispositivi audio: ogni sistema ha il suo backend, con le stesse funzioni.
#[cfg(not(windows))]
#[path = "backend_linux.rs"]
mod system;
#[cfg(windows)]
#[path = "backend_windows.rs"]
mod system;

#[cfg(not(windows))]
pub use system::remove_mics;
pub use system::{mic_name, Backend};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub mics: Vec<(String, String)>, // id, nome
    pub default_mic: Option<String>,
    pub apps: Vec<(String, String)>,
}

impl Devices {
    pub fn json(&self) -> serde_json::Value {
        let list = |v: &[(String, String)]| v.iter().map(|(id, label)| serde_json::json!({"id": id, "label": label})).collect::<Vec<_>>();
        serde_json::json!({"mics": list(&self.mics), "default_mic": self.default_mic, "apps": list(&self.apps)})
    }
}
