//! Prova del mixer senza dispositivi: legge un microfono (f32 mono, 48 kHz) da un file e scrive
//! ciò che sentirebbero gli altri. Serve a confrontare voci ed effetti tra una versione e l'altra.
//!     confronto voce.f32 uscita.f32 effetti[,separati] intensità blocco [light|full]
//!     confronto suono.mp3 uscita.i16 decodifica
use palmix::{decode, engine, settings::Settings};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&a[0]).unwrap();
    let began = Instant::now();
    if a[2] == "decodifica" {
        let out = decode::decode(data, "mp3", 48000).unwrap_or_else(|_| panic!("non si legge"));
        eprintln!("{} campioni in {:?}", out.len(), began.elapsed());
        return std::fs::write(&a[1], out.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
    }
    let x: Vec<f32> = data.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let model = a.get(5).cloned();
    let s = Settings {
        effects: a[2].split(',').filter(|e| !e.is_empty()).map(Into::into).collect(), intensity: a[3].parse().unwrap(),
        denoise: model.is_some(), denoise_model: model.clone().unwrap_or_default(), ..Default::default()
    };
    let (mut mixer, _) = engine::offline(&s, 48000);
    let block: usize = a[4].parse().unwrap();
    let mut out = Vec::with_capacity(x.len());
    let (mut worst, mut busy) = (0.0f64, 0.0);
    let (zero, mut r, mut ml, mut mr) = (vec![0.0; block], vec![0.0; block], vec![0.0; block], vec![0.0; block]);
    for part in x.chunks(block) {
        let n = part.len();
        let mut l = vec![0.0; n];
        let t = Instant::now();
        mixer.render([part, part], [&zero[..n], &zero[..n]], [&mut l, &mut r[..n], &mut ml[..n], &mut mr[..n]]);
        let spent = t.elapsed().as_secs_f64();
        (worst, busy) = (worst.max(spent), busy + spent);
        out.extend(l);
        if model.as_deref() == Some("full") {
            std::thread::sleep(std::time::Duration::from_secs_f64((n as f64 / 48000.0 - spent).max(0.0)));
        }
    }
    eprintln!("{:.2}% di un core, blocco peggiore {:.3} ms", busy / (x.len() as f64 / 48000.0) * 100.0, worst * 1000.0);
    std::fs::write(&a[1], out.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
}
