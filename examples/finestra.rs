//! Prova della finestra vera, comandata da un elenco di passi:
//!     finestra PORTA passo...
//! aspetta:ms  clic:x,y  premi:x,y  lascia:x,y  sposta:x,y  rotella:x,y,dy  tasto:testo  scrivi:testo  foto:file.ppm  misura:nome
//! misure:larghezza,altezza  file:percorso  stato  chiudi (la X)  mostra
use palmix::{core::Core, server, ui};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, SharedString};
use std::rc::Rc;
use std::time::Duration;

fn number(path: &str, key: &str) -> u64 {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_whitespace().nth(1)?.parse().ok()).unwrap_or(0)
}

fn cpu() -> u64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    s.rsplit(')').next().unwrap().split_whitespace().skip(11).take(2).filter_map(|v| v.parse::<u64>().ok()).sum()
}

fn step(ui: &Rc<ui::Ui>, core: &Core, s: &str) -> u64 {
    let (what, arg) = s.split_once(':').unwrap_or((s, ""));
    let n: Vec<f32> = arg.split(',').filter_map(|v| v.parse().ok()).collect();
    let at = || LogicalPosition::new(n[0], n[1]);
    let w = ui.window.window();
    match what {
        "aspetta" => return n[0] as u64,
        "clic" => {
            for e in [WindowEvent::PointerMoved { position: at() }, WindowEvent::PointerPressed { position: at(), button: Left },
                      WindowEvent::PointerReleased { position: at(), button: Left }] {
                w.dispatch_event(e);
            }
        }
        "premi" => w.dispatch_event(WindowEvent::PointerPressed { position: at(), button: Left }),
        "lascia" => w.dispatch_event(WindowEvent::PointerReleased { position: at(), button: Left }),
        "sposta" => w.dispatch_event(WindowEvent::PointerMoved { position: at() }),
        "rotella" => w.dispatch_event(WindowEvent::PointerScrolled { position: at(), delta_x: 0.0, delta_y: n[2] }),
        "tasto" | "scrivi" => {
            let keys: Vec<SharedString> = match arg {
                "esc" => vec![slint::platform::Key::Escape.into()],
                "tab" => vec![slint::platform::Key::Tab.into()],
                "invio" => vec![slint::platform::Key::Return.into()],
                _ => arg.chars().map(|c| c.to_string().into()).collect(),
            };
            for text in keys {
                w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                w.dispatch_event(WindowEvent::KeyReleased { text });
            }
        }
        "foto" => {
            let p = w.take_snapshot().unwrap();
            let mut out = format!("P6 {} {} 255\n", p.width(), p.height()).into_bytes();
            out.extend(p.as_slice().iter().flat_map(|p| [p.r, p.g, p.b]));
            std::fs::write(arg, out).unwrap();
        }
        "misura" => println!("{arg}: PSS {} MB, propria {} MB, cpu totale {} centesimi", number("/proc/self/smaps_rollup", "Pss:") / 1024,
                             number("/proc/self/smaps_rollup", "Private_Dirty:") / 1024, cpu()),
        "file" => ui.add_files(arg.split(',').map(Into::into).collect()),
        "stato" => {
            let mut s = core.state();
            s.as_object_mut().unwrap().remove("levels");
            println!("{s} | errore finestra: {:?} | suoni in griglia: {}", ui.window.get_error(), ui.window.get_sounds_height());
        }
        "misure" => w.set_size(slint::LogicalSize::new(n[0], n[1])),
        "chiudi" => w.dispatch_event(WindowEvent::CloseRequested),
        "mostra" => ui::show(),
        "visibile" => println!("visibile: {}", w.is_visible()),
        _ => panic!("passo sconosciuto: {s}"),
    }
    20
}

fn next(ui: Rc<ui::Ui>, core: std::sync::Arc<Core>, mut steps: std::vec::IntoIter<String>) {
    let Some(s) = steps.next() else {
        println!("FINE");
        return ui::quit();
    };
    let wait = step(&ui, &core, &s);
    slint::Timer::single_shot(Duration::from_millis(wait), move || next(ui, core, steps));
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port = args.next().unwrap().parse().unwrap();
    let Ok(Some((port, listener))) = server::claim(Some(port)) else { return println!("già aperto") };
    let core = Core::new(port, false);
    server::answer_local(listener, ui::show);
    let watcher = core.clone();
    std::thread::spawn(move || watcher.watch());
    let ui = ui::open(&core).unwrap();
    let steps: Vec<String> = args.collect();
    let (ui2, core2) = (ui.clone(), core.clone());
    slint::Timer::single_shot(Duration::from_millis(300), move || next(ui2, core2, steps.into_iter()));
    slint::run_event_loop_until_quit().unwrap();
    core.close();
    std::process::exit(0);
}
