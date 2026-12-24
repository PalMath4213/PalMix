//! Catalogo Myinstants: elenco e ricerca al volo, audio scaricato solo in memoria.
use crate::i18n::{t, tf};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use ureq::ResponseExt;

const HOST: &str = "www.myinstants.com";
pub const MAX_BYTES: u64 = 10_000_000;
const PAGE_TTL: Duration = Duration::from_secs(600); // tornando su un elenco non si ricontatta il sito

pub const LISTS: [(&str, &str, &str); 17] = [
    ("it", "Popolari in Italia", "/it/index/it/"),
    ("us", "Popolari negli USA", "/it/index/us/"),
    ("best", "Migliori di sempre", "/it/best_of_all_time/it/"),
    ("recent", "Appena aggiunti", "/it/recent/"),
    ("memes", "Meme", "/it/categories/memes/"),
    ("reactions", "Reazioni", "/it/categories/reactions/"),
    ("effects", "Effetti sonori", "/it/categories/sound%20effects/"),
    ("games", "Giochi", "/it/categories/games/"),
    ("anime", "Anime e manga", "/it/categories/anime%20&%20manga/"),
    ("movies", "Film", "/it/categories/movies/"),
    ("tv", "Televisione", "/it/categories/television/"),
    ("music", "Musica", "/it/categories/music/"),
    ("pranks", "Scherzi", "/it/categories/pranks/"),
    ("sports", "Sport", "/it/categories/sports/"),
    ("tiktok", "TikTok", "/it/categories/tiktok%20trends/"),
    ("viral", "Virali", "/it/categories/viral/"),
    ("whatsapp", "Audio WhatsApp", "/it/categories/whatsapp%20audios/"),
];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub color: String,
}

/// I suoni locali hanno percorsi relativi, quindi non iniziano mai con '/'.
pub fn is_online(name: &str) -> bool {
    name.strip_prefix("/media/sounds/")
        .is_some_and(|f| !f.is_empty() && !f.contains(|c: char| "/\\?#".contains(c) || c.is_whitespace()))
}

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        #[allow(deprecated)] // l'alternativa pesa molto di più da compilare e nel programma
        let _ = rustls::crypto::ring::default_provider().install_default();
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .user_agent("PalMix/2.0")
            .build()
            .into()
    })
}

/// Contenuto e codice di risposta.
fn get(path: &str, limit: u64) -> Result<(u16, Vec<u8>), String> {
    let unreachable = |_| t("Myinstants non è raggiungibile");
    let mut r = agent().get(format!("https://{HOST}{path}")).call().map_err(unreachable)?;
    if r.get_uri().host() != Some(HOST) {
        return Err(t("Myinstants rimanda a un altro sito"));
    }
    let data = r.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| match e {
        ureq::Error::BodyExceedsLimit(_) => t("File troppo grande"),
        e => unreachable(e),
    })?;
    Ok((r.status().as_u16(), data))
}

pub fn encode(text: &str, keep: &str) -> String {
    text.bytes().map(|b| {
        let c = b as char;
        if c.is_ascii_alphanumeric() || "-_.~".contains(c) || keep.contains(c) { c.to_string() } else { format!("%{b:02X}") }
    }).collect()
}

pub fn decode(text: &str) -> String {
    let (raw, mut out, mut i) = (text.as_bytes(), Vec::new(), 0);
    while i < raw.len() {
        let code = if raw[i] == b'%' { text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) } else { None };
        out.push(code.unwrap_or(raw[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unescape(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest.find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => ' ',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) { Some(h) => u32::from_str_radix(h, 16), None => n.parse() };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((c, end + 1))
        });
        let (c, used) = found.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[used..];
    }
    out + rest
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    Some(&text[from..from + text[from..].find(end)?])
}

fn parse(text: &str) -> Vec<Item> {
    text.split("<div class=\"instant\">").skip(1).filter_map(|block| {
        let id = unescape(between(block, "play('", "'")?);
        let title = between(&block[block.find("class=\"instant-link")?..], ">", "</a>")?;
        if !is_online(&id) || title.contains('<') {
            return None;
        }
        let color = between(block, "background-color:", ";").map(str::trim)
            .filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()));
        Some(Item { id, title: unescape(title).trim().into(), color: color.unwrap_or("").into() })
    }).collect()
}

/// Una pagina di suoni; vuota quando sono finiti.
pub fn page(query: &str, which: &str, number: u32) -> Result<Vec<Item>, String> {
    static PAGES: Mutex<Option<HashMap<String, (Instant, Vec<Item>)>>> = Mutex::new(None);
    let list = LISTS.iter().find(|(k, ..)| *k == which).ok_or_else(|| t("Elenco sconosciuto"))?;
    let path = if query.is_empty() { format!("{}?page={number}", list.2) } else {
        format!("/it/search/?name={}&page={number}", encode(query, ""))
    };
    if let Some((when, items)) = PAGES.lock().unwrap().get_or_insert_default().get(&path) {
        if when.elapsed() < PAGE_TTL {
            return Ok(items.clone());
        }
    }
    let items = match get(&path, MAX_BYTES)? {
        (200, data) => parse(&String::from_utf8_lossy(&data)),
        (404, _) => vec![], // nessun risultato, o pagine finite
        (code, _) => return Err(tf("Myinstants ha risposto con errore {code}", &[("code", &code)])),
    };
    let mut pages = PAGES.lock().unwrap();
    let pages = pages.get_or_insert_default();
    if pages.len() > 100 {
        pages.clear();
    }
    pages.insert(path, (Instant::now(), items.clone()));
    Ok(items)
}

pub fn download(name: &str, limit: u64) -> Result<Vec<u8>, String> {
    match get(&encode(name, "/%"), limit)? {
        (200, data) => Ok(data),
        (code, _) => Err(tf("Suono non disponibile (errore {code})", &[("code", &code)])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_text() {
        assert!(is_online("/media/sounds/a-b.mp3"));
        for bad in ["/media/sounds/", "/media/sounds/../x", "a.mp3", "/media/sounds/a?b", "/media/sounds/a b"] {
            assert!(!is_online(bad), "{bad}");
        }
        assert_eq!(unescape("a &amp; b &#x27;c&#39; & d &boh; é"), "a & b 'c' & d &boh; é");
        assert_eq!(encode("è & x/%41", "/%"), "%C3%A8%20%26%20x/%41");
        assert_eq!(decode("%C3%A8%20a+%zz%"), "è a+%zz%");
    }
}
