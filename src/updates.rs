//! Aggiornatore: cerca le nuove versioni su GitHub e scarica solo il programma.
//!
//! Il programma nuovo va nella cartella dell'utente, così funziona con ogni pacchetto (anche
//! flatpak e deb, che non si possono modificare). All'avvio quello installato passa il comando
//! all'aggiornamento più recente; uno che per due volte non arriva a mostrare la finestra si salta.
use crate::i18n::{t, tf};
use crate::online::agent;
use crate::paths::{base, updates, WINDOWS};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Da aumentare quando cambia lib/ o ciò che si chiede al sistema: chi ha un pacchetto con un
/// numero diverso deve scaricare quello completo. (1 = versioni in Python)
const RUNTIME: u32 = 2;
const SITE: &str = "https://github.com/PalMath4213/PalMix/";
const API: &str = "https://api.github.com/repos/PalMath4213/PalMix/releases/latest";
const EVERY: Duration = Duration::from_secs(6 * 3600);
const MAX_BYTES: u64 = 60_000_000;
const EXE: &str = if WINDOWS { "palmix.exe" } else { "palmix" };

pub type Version = (u32, u32, u32);

pub fn version_of(text: &str) -> Option<Version> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.').map(|p| p.parse().ok());
    let v = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(v)
}

pub fn current() -> Version {
    version_of(version()).unwrap()
}

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn asset_name(version: Version) -> String {
    format!("PalMix-{}.{}.{}-update-r{RUNTIME}-{}.gz", version.0, version.1, version.2, if WINDOWS { "windows" } else { "linux" })
}

/// Pacchetto messo da PalLauncher: gli aggiornamenti li fa lui e PalMix non li cerca.
/// Il segno sta in lib/, che ogni installazione rifà da capo.
pub fn by_launcher() -> bool {
    base().join("lib/launcher").exists()
}

// --- avvio ------------------------------------------------------------------------------

fn tries(folder: &Path) -> u32 {
    std::fs::read_to_string(folder.join("tries")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

fn set_tries(folder: &Path, n: u32) {
    let _ = std::fs::write(folder.join("tries"), n.to_string());
}

fn folder_version(folder: &Path) -> Option<Version> {
    let name = folder.file_name()?.to_str()?;
    version_of(name.strip_suffix(&format!("-r{RUNTIME}"))?)
}

/// L'aggiornamento in uso, se questo processo non è quello installato.
fn active() -> Option<PathBuf> {
    std::env::var_os("PALMIX_ACTIVE").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Se c'è un aggiornamento più nuovo, passa il comando a lui: ritorna solo se non c'è o non parte.
pub fn hand_over() {
    if std::env::var_os("PALMIX_ACTIVE").is_some() || by_launcher() {
        return;
    }
    let folders = std::fs::read_dir(updates()).into_iter().flatten().flatten().map(|e| e.path());
    let best = folders
        .filter_map(|f| Some((folder_version(&f)?, f)))
        .filter(|(v, f)| *v > current() && f.join(EXE).is_file() && tries(f) < 2)
        .max();
    let Some((_, folder)) = best else { return };
    set_tries(&folder, tries(&folder) + 1); // `works` lo azzera quando la finestra è aperta
    let mut command = Command::new(folder.join(EXE));
    command.args(std::env::args_os().skip(1)).env("PALMIX_BASE", base()).env("PALMIX_ACTIVE", &folder);
    run(command);
}

/// Sostituisce questo processo con un altro (su Windows lo avvia e termina).
fn run(mut command: Command) {
    #[cfg(unix)]
    {
        // stesso processo: dentro il flatpak è l'unico che conta
        let e = std::os::unix::process::CommandExt::exec(&mut command);
        eprintln!("aggiornamento: {e}");
    }
    #[cfg(not(unix))]
    match command.spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => eprintln!("aggiornamento: {e}"),
    }
}

/// Riparte da capo, trovando l'aggiornamento appena scaricato.
pub fn restart(mic_on: bool) {
    let mut command = Command::new(base().join(EXE));
    command.args(std::env::args_os().skip(1)).env_remove("PALMIX_ACTIVE").env_remove("PALMIX_BASE");
    if mic_on {
        command.env("PALMIX_ON", "1");
    }
    run(command);
}

/// La finestra si è aperta e funziona: questo aggiornamento è buono.
pub fn works() {
    if let Some(folder) = active() {
        set_tries(&folder, 0);
    }
}

/// Era solo un secondo avvio con PalMix già aperto.
pub fn not_counted() {
    if let Some(folder) = active() {
        set_tries(&folder, tries(&folder).saturating_sub(1));
    }
}

// --- ricerca e scaricamento -----------------------------------------------------------------

#[derive(Clone, Default, Serialize, PartialEq)]
pub struct State {
    pub enabled: bool,
    pub version: String,
    pub full: bool, // serve il pacchetto completo
    pub url: String,
    pub busy: bool,
    pub error: String,
    pub latest: bool,
}

#[derive(Default)]
struct Found {
    version: Option<Version>,
    url: String,
    digest: String,
}

pub struct Updater {
    pub state: Mutex<State>,
    found: Mutex<Found>,
    checked: Mutex<Option<Instant>>,
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    let mut r = agent().get(url).config().timeout_global(Some(Duration::from_secs(300))).build().call().map_err(|e| e.to_string())?;
    if r.status().as_u16() != 200 {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    r.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|e| e.to_string())
}

impl Default for Updater {
    fn default() -> Self {
        let state = State { enabled: !cfg!(debug_assertions) && !by_launcher(), url: format!("{SITE}releases/latest"), ..Default::default() };
        Updater { state: Mutex::new(state), found: Mutex::default(), checked: Mutex::default() }
    }
}

impl Updater {
    /// Chiamata ogni secondo: controlla all'avvio e poi ogni sei ore.
    pub fn due(&self) -> bool {
        let mut checked = self.checked.lock().unwrap();
        let due = self.state.lock().unwrap().enabled && checked.is_none_or(|c| c.elapsed() > EVERY);
        if due {
            *checked = Some(Instant::now());
        }
        due
    }

    /// `quiet`: senza disturbare se manca internet.
    pub fn check(&self, quiet: bool) {
        let mut found = self.found.lock().unwrap();
        {
            let mut s = self.state.lock().unwrap();
            (s.error, s.latest) = (String::new(), false);
        }
        static ADDRESS: OnceLock<String> = OnceLock::new();
        let address = ADDRESS.get_or_init(|| std::env::var("PALMIX_UPDATE_API").unwrap_or_else(|_| API.into()));
        let result = get(address).and_then(|data| {
            let release: serde_json::Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
            let version = release["tag_name"].as_str().ok_or("tag_name")?;
            let Some(version) = version_of(version).filter(|v| *v > current()) else { return Ok(None) };
            let wanted = asset_name(version);
            let asset = release["assets"].as_array().into_iter().flatten().find(|a| a["name"] == wanted.as_str());
            let text = |k: &str| asset.and_then(|a| a[k].as_str()).unwrap_or("").to_string();
            Ok(Some(Found { version: Some(version), url: text("browser_download_url"), digest: text("digest") }))
        });
        let mut s = self.state.lock().unwrap();
        match result {
            Ok(None) => (s.version, s.latest, *found) = (String::new(), true, Found::default()),
            Ok(Some(f)) => {
                let v = f.version.unwrap();
                s.version = format!("{}.{}.{}", v.0, v.1, v.2);
                s.full = f.url.is_empty();
                *found = f;
            }
            Err(e) => {
                eprintln!("aggiornamenti: {e}");
                if !quiet {
                    s.error = t("Non riesco a cercare aggiornamenti: controlla internet e riprova.");
                }
            }
        }
    }

    /// Scarica, verifica e mette al suo posto la nuova versione: parte al prossimo avvio.
    pub fn install(&self) -> bool {
        let found = self.found.lock().unwrap();
        let (Some(version), false) = (found.version, found.url.is_empty()) else { return false };
        {
            let mut s = self.state.lock().unwrap();
            (s.busy, s.error) = (true, String::new());
        }
        let result = self.fetch(version, &found);
        let mut s = self.state.lock().unwrap();
        s.busy = false;
        if let Err(e) = &result {
            s.error = tf("Aggiornamento non riuscito: {e}", &[("e", e)]);
        }
        result.is_ok()
    }

    fn fetch(&self, version: Version, found: &Found) -> Result<(), String> {
        let broken = || t("il file scaricato è rovinato");
        let packed = get(&found.url)?;
        let digest: String = Sha256::digest(&packed).iter().map(|b| format!("{b:02x}")).collect();
        if found.digest != format!("sha256:{digest}") {
            return Err(broken());
        }
        let mut program = Vec::new();
        flate2::read::GzDecoder::new(&packed[..]).take(4 * MAX_BYTES).read_to_end(&mut program).map_err(|_| broken())?;
        if !program.starts_with(if WINDOWS { b"MZ" } else { b"\x7fELF" }) {
            return Err(broken());
        }
        let dir = updates();
        let target = dir.join(format!("{}.{}.{}-r{RUNTIME}", version.0, version.1, version.2));
        let tmp = dir.join(format!("tmp-{}", crate::settings::random_key(8)));
        let result = (|| {
            std::fs::create_dir_all(&tmp)?;
            std::fs::write(tmp.join(EXE), &program)?;
            #[cfg(unix)]
            std::fs::set_permissions(tmp.join(EXE), std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
            // restano solo la versione in uso e quella nuova (e i file che non sono di PalMix)
            for old in std::fs::read_dir(&dir)?.flatten().map(|e| e.path()) {
                let name = old.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let ours = name.starts_with("tmp-") || name.rsplit_once("-r").is_some_and(|(v, r)| version_of(v).is_some() && r.parse::<u32>().is_ok());
                if ours && old != tmp && Some(&old) != active().as_ref() {
                    let _ = std::fs::remove_dir_all(&old);
                }
            }
            std::fs::rename(&tmp, &target)
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        result.map_err(|e: std::io::Error| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(version_of("v1.10.2"), Some((1, 10, 2)));
        assert!(version_of("1.10.0") > version_of("1.9.9"));
        for bad in ["1.2", "1.2.3.4", "1.2.x", "", "v"] {
            assert_eq!(version_of(bad), None, "{bad}");
        }
        assert_eq!(folder_version(Path::new("/a/2.0.1-r2")), Some((2, 0, 1)));
        assert_eq!(folder_version(Path::new("/a/1.9.0-r1")), None);
    }
}
