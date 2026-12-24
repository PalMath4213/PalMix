//! L'aspetto di PalMix: colore, disposizione, riquadri. Sta in un file suo, che cambia anche
//! PalMix Temi (programma a parte): PalMix se ne accorge dalla data del file.
use crate::paths;
use crate::settings::is_color;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub color: String, // "#rrggbb" delle parti grigie; vuoto = grigio
    pub strength: f32, // quanto si colorano, da 0 a 1
    pub black: bool,   // sfondo nero
    pub layout: u8,    // indici: i valori possibili sono qui sotto
    pub tiles: u8,
    pub size: u8,
    pub corners: u8,
}

const LAYOUTS: u8 = 4; // classica, specchiata, tre colonne, solo suoni
const TILES: u8 = 3; // pulsanti, colorati, elenco
const SIZES: u8 = 3; // piccoli, medi, grandi
const CORNERS: u8 = 3; // squadrati, normali, tondi

impl Default for Look {
    fn default() -> Self {
        Look { color: String::new(), strength: 0.5, black: false, layout: 0, tiles: 0, size: 1, corners: 1 }
    }
}

pub type Stamp = Option<(SystemTime, u64)>;

fn file() -> PathBuf {
    paths::config().with_file_name("theme.json")
}

fn write(path: PathBuf, text: String) {
    let result = (|| {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id())); // le due app possono scrivere insieme
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)
    })();
    if let Err(e) = result {
        eprintln!("tema: {e}");
    }
}

impl Look {
    fn valid(mut self) -> Self {
        let base = Look::default();
        if !is_color(&self.color) {
            self.color.clear();
        }
        self.strength = if self.strength.is_finite() { self.strength.clamp(0.0, 1.0) } else { base.strength };
        for (v, n, d) in [(&mut self.layout, LAYOUTS, base.layout), (&mut self.tiles, TILES, base.tiles),
                          (&mut self.size, SIZES, base.size), (&mut self.corners, CORNERS, base.corners)] {
            if *v >= n {
                *v = d;
            }
        }
        self
    }

    fn parse(text: &str) -> Self {
        serde_json::from_str::<Look>(text).unwrap_or_default().valid()
    }

    /// Data del file: cambia a ogni salvataggio.
    pub fn stamp() -> Stamp {
        let m = file().metadata().ok()?;
        Some((m.modified().ok()?, m.len()))
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(file()).unwrap_or_default())
    }

    pub fn save(&self) {
        write(file(), serde_json::to_string_pretty(self).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_values_are_replaced() {
        assert_eq!(Look::parse("rotto"), Look::default());
        let l = Look::parse(r##"{"color":"#0346ff","strength":7,"layout":9,"tiles":2,"boh":1}"##);
        assert_eq!((l.color.as_str(), l.strength, l.layout, l.tiles, l.size), ("#0346ff", 1.0, 0, 2, 1));
        assert_eq!(Look::parse(r#"{"color":"red"}"#).color, "");
    }
}
