//! Lingua dell'app. I testi nel codice sono in italiano e fanno da chiave per la traduzione.
use crate::en::EN;
use std::sync::atomic::{AtomicBool, Ordering};

static ITALIAN: AtomicBool = AtomicBool::new(true);

fn system_is_italian() -> bool {
    #[cfg(windows)]
    return unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF == 0x10;
    #[cfg(not(windows))]
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .is_some_and(|v| v.to_lowercase().starts_with("it"))
}

/// `choice`: "it", "en" oppure vuoto per seguire il sistema.
pub fn set_language(choice: &str) {
    let italian = if choice.is_empty() { system_is_italian() } else { choice == "it" };
    ITALIAN.store(italian, Ordering::Relaxed);
}

pub fn language() -> &'static str {
    if ITALIAN.load(Ordering::Relaxed) { "it" } else { "en" }
}

pub fn t(text: &str) -> String {
    if language() == "it" {
        return text.into();
    }
    EN.binary_search_by(|(k, _)| k.as_bytes().cmp(text.as_bytes())).map_or(text, |i| EN[i].1).into()
}

/// Come `t`, sostituendo {nome} con i valori.
pub fn tf(text: &str, values: &[(&str, &dyn std::fmt::Display)]) -> String {
    values.iter().fold(t(text), |s, (k, v)| s.replace(&format!("{{{k}}}"), &v.to_string()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn sorted() {
        assert!(super::EN.windows(2).all(|w| w[0].0.as_bytes() < w[1].0.as_bytes()));
    }
}
