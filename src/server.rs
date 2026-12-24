//! Accesso dal telefono: pagina web e API sull'indirizzo di rete, solo quando è attivo.
use crate::core::Core;
use crate::i18n::{language, t, tf};
use crate::online;
use crate::settings::Favorite;
use crate::waves;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tiny_http::{Header, Method, Request, Response, Server};

const MAX_UPLOAD: u64 = 40_000_000;
const MAX_BODY: u64 = 100_000;

const FILES: [(&str, &str, &[u8]); 7] = [
    ("/", "text/html; charset=utf-8", include_bytes!("../static/index.html")),
    ("/app.js", "text/javascript; charset=utf-8", include_bytes!("../static/app.js")),
    ("/i18n.js", "text/javascript; charset=utf-8", include_bytes!("../static/i18n.js")),
    ("/style.css", "text/css; charset=utf-8", include_bytes!("../static/style.css")),
    ("/font.woff2", "font/woff2", include_bytes!("../static/font.woff2")),
    ("/font-LICENSE.txt", "text/plain; charset=utf-8", include_bytes!("../static/font-LICENSE.txt")),
    ("/icon.svg", "image/svg+xml", include_bytes!("../static/icon.svg")),
];

// --- un solo PalMix alla volta -----------------------------------------------------------

/// Chiede a un PalMix già aperto su questa porta di mostrarsi.
fn already_running(port: u16) -> bool {
    let ask = |request: &str| -> std::io::Result<String> {
        let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500))?;
        s.set_read_timeout(Some(Duration::from_secs(1)))?;
        s.write_all(format!("{request} HTTP/1.1\r\nHost: localhost:{port}\r\nX-PalMix: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())?;
        let mut answer = String::new();
        s.take(2000).read_to_string(&mut answer)?;
        Ok(answer)
    };
    let ours = ask("GET /api/ping").is_ok_and(|a| a.contains("\"palmix\""));
    if ours {
        let _ = ask("POST /api/show");
    }
    ours
}

/// La prima porta libera, oppure None se PalMix è già aperto (e allora si mostra lui).
pub fn claim(wanted: Option<u16>) -> Result<Option<(u16, TcpListener)>, String> {
    let ports = match wanted {
        Some(p) => p..=p,
        None => 8000..=8009,
    };
    for port in ports {
        if already_running(port) {
            return Ok(None);
        }
        if let Ok(l) = TcpListener::bind(("127.0.0.1", port)) {
            return Ok(Some((port, l)));
        }
    }
    Err(t("Nessuna porta libera per PalMix"))
}

/// Risponde ai secondi avvii. L'intestazione X-PalMix non si può inviare da un sito aperto nel browser.
pub fn answer_local(listener: TcpListener, show: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut lines = BufReader::new((&stream).take(4000)).lines().map_while(Result::ok);
            let first = lines.next().unwrap_or_default();
            let known = lines.take_while(|l| !l.is_empty()).any(|l| l.to_lowercase().starts_with("x-palmix:"));
            let (code, body) = if first.starts_with("GET /api/ping ") {
                ("200 OK", json!({"app": "palmix"}).to_string())
            } else if first.starts_with("POST /api/show ") && known {
                show();
                ("200 OK", "{}".into())
            } else {
                ("403 Forbidden", t("PalMix si usa dalla sua finestra, non dal browser."))
            };
            let _ = (&stream).write_all(format!("HTTP/1.1 {code}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
}

// --- rete di casa --------------------------------------------------------------------------

pub fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?; // UDP: non invia nulla, sceglie solo l'interfaccia
    Some(s.local_addr().ok()?.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

#[derive(Default)]
struct LanState {
    server: Option<Arc<Server>>,
    ip: Option<IpAddr>,
    error: String,
}

pub struct Lan {
    port: u16,
    state: Mutex<LanState>,
}

const WORKERS: usize = 6;

impl Lan {
    pub fn new(port: u16) -> Self {
        Lan { port, state: Mutex::default() }
    }

    pub fn sync(&self, core: &Arc<Core>) {
        let on = core.settings.lock().unwrap().lan;
        let mut s = self.state.lock().unwrap();
        let ip = if on { lan_ip() } else { None };
        if ip == s.ip && (ip.is_none() || s.server.is_some()) {
            s.error = if on && ip.is_none() { t("Il PC non è collegato a una rete") } else { String::new() };
            return;
        }
        Self::shut(&mut s);
        let Some(ip) = ip else { return };
        match Server::http((ip, self.port)) {
            Ok(server) => {
                let server = Arc::new(server);
                for _ in 0..WORKERS {
                    let (server, core) = (server.clone(), core.clone());
                    std::thread::spawn(move || {
                        while let Ok(request) = server.recv() {
                            handle(&core, request);
                        }
                    });
                }
                *s = LanState { server: Some(server), ip: Some(ip), error: String::new() };
            }
            Err(e) => s.error = tf("Accesso dal telefono non disponibile: {e}", &[("e", &e)]),
        }
    }

    fn shut(s: &mut LanState) {
        if let Some(server) = s.server.take() {
            (0..WORKERS).for_each(|_| server.unblock());
        }
        s.ip = None;
    }

    pub fn stop(&self) {
        Self::shut(&mut self.state.lock().unwrap());
    }

    /// Indirizzo con la chiave (vuoto se spento) ed eventuale errore.
    pub fn address(&self, token: &str) -> (String, String) {
        let s = self.state.lock().unwrap();
        (s.ip.map(|ip| format!("http://{ip}:{}/?k={token}", self.port)).unwrap_or_default(), s.error.clone())
    }
}

// --- richieste ---------------------------------------------------------------------------------

type Answer = (u16, &'static str, Vec<u8>, Option<(&'static str, String)>);

fn text(code: u16, value: Value) -> Answer {
    (code, "application/json", value.to_string().into_bytes(), None)
}

fn fail(code: u16, detail: String) -> Answer {
    text(code, json!({ "detail": detail }))
}

fn header<'a>(r: &'a Request, name: &str) -> Option<&'a str> {
    r.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn handle(core: &Arc<Core>, mut request: Request) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(core, &mut request)));
    let (code, kind, body, extra) = result.unwrap_or_else(|_| fail(500, "error".into()));
    let make = |k: &str, v: &str| Header::from_bytes(k, v).unwrap();
    let mut response = Response::from_data(body).with_status_code(code)
        .with_header(make("Content-Type", kind)).with_header(make("Cache-Control", "no-cache"));
    if let Some((k, v)) = extra {
        response = response.with_header(make(k, &v));
        if k == "Set-Cookie" {
            response = response.with_header(make("Location", "/"));
        }
    }
    let _ = request.respond(response);
}

fn no_code_page() -> Vec<u8> {
    format!(r#"<!doctype html><html lang="{}"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1"><title>PalMix</title>
<style>body{{background:#0e0f11;color:#f4f4f5;font:17px/1.5 system-ui,sans-serif;margin:0 auto;padding:18vh 26px 0;max-width:420px}}
h1{{font-size:25px;line-height:1.25;margin:0 0 14px}}li{{margin:9px 0}}ol{{padding-left:22px}}</style>
<h1>{}</h1><p>{}</p><ol><li>{}</li><li>{}</li></ol><p>{}</p></html>"#,
        language(), t("Collega il telefono con il codice QR"),
        t("Scrivere l'indirizzo a mano non basta: il codice QR contiene la chiave d'accesso."),
        t("Sul PC, in PalMix, premi il pulsante del telefono in alto."), t("Inquadra il codice QR con la fotocamera."),
        t("Basta farlo una volta per ogni browser.")).into_bytes()
}

fn answer(core: &Arc<Core>, r: &mut Request) -> Answer {
    let url = r.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let query = |name: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == name)
        .map(|(_, v)| online::decode(&v.replace('+', " "))).unwrap_or_default();

    // I controlli su Host e Origin impediscono ad altri siti aperti nel browser di comandare il mixer.
    let token = core.settings.lock().unwrap().token.clone();
    let expected = core.lan.address("").0.trim_start_matches("http://").trim_end_matches("/?k=").to_string();
    let host = header(r, "Host").unwrap_or("");
    if host != expected || header(r, "Origin").is_some_and(|o| o.trim_start_matches("http://") != host) {
        return fail(403, t("Origine non ammessa"));
    }
    if path == "/" && same(&query("k"), &token) {
        // "Lax" e non "Strict": il QR si apre da un'altra app, e con "Strict" il browser non
        // rimanderebbe il cookie subito dopo. Le richieste POST restano protette da Origin.
        let cookie = format!("palmix={token}; HttpOnly; Max-Age=31536000; Path=/; SameSite=lax");
        return (303, "text/plain", vec![], Some(("Set-Cookie", cookie)));
    }
    let known = header(r, "Cookie").unwrap_or("").split(';').any(|c| c.trim().strip_prefix("palmix=").is_some_and(|v| same(v, &token)));
    if !known {
        return if path == "/" { (401, "text/html; charset=utf-8", no_code_page(), None) } else {
            fail(401, t("Inquadra il codice QR mostrato da PalMix sul PC"))
        };
    }
    if *r.method() == Method::Get {
        if let Some((_, kind, data)) = FILES.iter().find(|(p, ..)| *p == path) {
            return (200, kind, data.to_vec(), None);
        }
    }
    let Some(path) = path.strip_prefix("/api/") else { return fail(404, "Not Found".into()) };

    let method = r.method().clone();
    if let (Method::Put, Some(name)) = (&method, path.strip_prefix("sounds/")) {
        let name = online::decode(name);
        let too_big = || fail(413, tf("{name} supera i 40 MB", &[("name", &name)]));
        if r.body_length().is_some_and(|n| n as u64 > MAX_UPLOAD) {
            return too_big();
        }
        let mut data = Vec::new();
        let read = r.as_reader().take(MAX_UPLOAD + 1).read_to_end(&mut data);
        return match read {
            Ok(n) if n as u64 > MAX_UPLOAD => too_big(),
            Ok(_) => core.engine.add_sound(&name, data).map_or_else(|e| fail(422, e), |n| text(200, json!({ "name": n }))),
            Err(e) => fail(400, e.to_string()),
        };
    }
    if method == Method::Get {
        return match path {
            "state" => text(200, core.state()),
            "info" => text(200, core.info()),
            "sounds" => text(200, json!(core.engine.scan_sounds())),
            // forma d'onda e volume (0 = non disponibile): può servire scaricare il suono
            "wave" => {
                let wave = Some(query("name")).filter(|n| core.engine.knows(n)).and_then(|n| core.waves.obtain(&n));
                text(200, json!({"loud": wave.as_ref().map_or(0, waves::loudness), "bars": wave.map(|w| w.to_vec()).unwrap_or_default()}))
            }
            "devices" => text(200, core.engine.backend.lock().unwrap().devices().json()),
            "online" => {
                let which = Some(query("which")).filter(|w| !w.is_empty()).unwrap_or("it".into());
                let page = query("page").parse().unwrap_or(1).clamp(1, 1000);
                let words: String = query("q").trim().chars().take(100).collect();
                online::page(&words, &which, page).map_or_else(|e| fail(502, e), |items| text(200, json!(items)))
            }
            _ => fail(404, "Not Found".into()),
        };
    }
    if method != Method::Post {
        return fail(405, "Method Not Allowed".into());
    }
    let mut body = Vec::new();
    let invalid = || fail(422, t("Richiesta non valida"));
    if r.as_reader().take(MAX_BODY).read_to_end(&mut body).is_err() {
        return invalid();
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body) else { return invalid() };
    let (name, on) = (body["name"].as_str(), body["on"].as_bool());
    let (code, result) = match (path, name, on) {
        ("settings", ..) => (422, core.change(body)),
        ("theme", ..) => (422, core.set_color(body["color"].as_str().unwrap_or("?"))),
        ("power", _, Some(on)) => (500, core.power(on)),
        ("play", Some(name), _) => (409, core.play(name)),
        ("stop", name, _) => (422, { core.engine.stop_sounds(name); Ok(()) }),
        ("favorite", _, Some(on)) => match serde_json::from_value::<Favorite>(body) {
            Ok(f) => (422, core.favorite(f, on)),
            Err(_) => return invalid(),
        },
        ("sounds/folder" | "update" | "update/check" | "phone", ..) => (403, Err(t("Si può fare solo dal PC"))),
        ("power" | "play" | "favorite", ..) => return invalid(),
        _ => return fail(404, "Not Found".into()),
    };
    result.map_or_else(|e| fail(code, e), |()| text(200, core.state()))
}
