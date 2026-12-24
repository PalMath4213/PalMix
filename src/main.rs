#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Avvio dell'app.
use palmix::i18n::{set_language, t, tf};
use palmix::{core::Core, paths, server, settings::Settings, ui, updates};
use std::sync::atomic::Ordering::Relaxed;

fn main() {
    // Richiesta (non imposizione) di latenza a PipeWire: 256 campioni = 5,3 ms.
    if std::env::var_os("PIPEWIRE_LATENCY").is_none() {
        std::env::set_var("PIPEWIRE_LATENCY", "256/48000");
    }
    set_language(&Settings::load().lang);
    let (mut port, mut lan) = (None, false);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--lan" => lan = true,
            "--port" => port = args.next().and_then(|p| p.parse().ok()),
            "--version" => return println!("PalMix {}", updates::version()),
            #[cfg(target_os = "linux")]
            "--clean" => return println!("Virtual microphones removed: {}", palmix::backend::remove_mics().unwrap_or(0)),
            _ => {
                return println!("PalMix {}. {}\n\n  --lan        {}\n  --port N     {}\n  --version", updates::version(),
                    t("Mixer, effetti voce e soundboard per il microfono"), t("attiva l'accesso dal telefono"),
                    t("porta (predefinita: 8000, o la prima libera)"));
            }
        }
    }
    updates::hand_over();

    let (port, listener) = match server::claim(port) {
        Ok(Some(found)) => found,
        Ok(None) => {
            println!("{}", t("PalMix è già aperto"));
            return updates::not_counted();
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    mark_open();
    let core = Core::new(port, lan);
    server::answer_local(listener, ui::show);
    let _ = ctrlc::set_handler(ui::quit); // Ctrl+C e SIGTERM: si esce sempre togliendo il microfono
    let watcher = {
        let core = core.clone();
        std::thread::spawn(move || core.watch())
    };
    println!("\n  {}\n  {}\n", t("PalMix è aperto nella sua finestra"), t("Ctrl+C per uscire (rimuove il microfono virtuale)"));

    let result = ui::run(&core);
    let mic_on = core.engine.running();
    core.closing.store(true, Relaxed);
    watcher.thread().unpark();
    let _ = watcher.join();
    core.close();
    match result {
        Ok(true) => updates::restart(mic_on), // se riesce non ritorna
        Ok(false) => {}
        Err(e) => {
            let text = tf("Errore della finestra: {e}", &[("e", &e)]);
            eprintln!("{text}");
            if paths::WINDOWS {
                rfd::MessageDialog::new().set_title("PalMix").set_description(text).show();
            }
            std::process::exit(1);
        }
    }
    std::process::exit(0); // senza aspettare richieste ancora in corso
}

/// L'installer di Windows guarda se esiste per sapere se PalMix è aperto; sparisce alla chiusura.
fn mark_open() {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::System::Threading::CreateMutexW(None, false, &windows::core::HSTRING::from(paths::name() + "Open"));
    }
}
