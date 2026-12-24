//! Dove stanno programma, impostazioni, suoni e aggiornamenti.
use std::path::PathBuf;
use std::sync::OnceLock;

pub const WINDOWS: bool = cfg!(windows);

/// Cartella d'installazione (con `lib/`): resta quella anche quando gira un aggiornamento scaricato.
pub fn base() -> PathBuf {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        std::env::var_os("PALMIX_BASE").map(PathBuf::from).unwrap_or_else(|| {
            let exe = std::env::current_exe().and_then(|p| p.canonicalize()).unwrap_or_default();
            exe.parent().map(Into::into).unwrap_or_default()
        })
    })
    .clone()
}

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home() -> PathBuf {
    var(if WINDOWS { "USERPROFILE" } else { "HOME" }).unwrap_or_default()
}

fn data() -> PathBuf {
    if WINDOWS {
        var("APPDATA").unwrap_or_else(home).join("PalMix")
    } else {
        var("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share")).join("palmix")
    }
}

pub fn config() -> PathBuf {
    var("PALMIX_CONFIG").unwrap_or_else(|| {
        if WINDOWS { data() } else { var("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config")).join("palmix") }.join("config.json")
    })
}

pub fn sounds() -> PathBuf {
    var("PALMIX_SOUNDS").unwrap_or_else(|| data().join("sounds"))
}

pub fn updates() -> PathBuf {
    // copia di prova: anche i suoi aggiornamenti stanno a parte
    match var("PALMIX_CONFIG") {
        Some(c) => c.parent().unwrap_or(&c).join("updates"),
        None => data().join("updates"),
    }
}

/// Forme d'onda già calcolate.
pub fn waves() -> PathBuf {
    match var("PALMIX_CONFIG") {
        Some(c) => c.parent().unwrap_or(&c).join("waves.txt"),
        None => data().join("waves.txt"),
    }
}

/// Nome dell'app: la copia di prova ne usa un altro.
pub fn name() -> String {
    std::env::var("PALMIX_NAME").unwrap_or_else(|_| "PalMix".into())
}

pub fn app_id() -> String {
    std::env::var("PALMIX_APP_ID").unwrap_or_else(|_| "org.palmix.PalMix".into())
}
