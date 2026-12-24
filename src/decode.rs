//! Lettura di MP3 e WAV: il suono esce già alla frequenza del mixer, stereo a 16 bit.
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::{probe::Hint, TrackType};
use symphonia::core::io::MediaSourceStream;

pub const MAX_SECONDS: usize = 600;

pub enum DecodeError {
    TooLong,
    Unreadable(String),
}

/// Ricampiona al volo con un filtro sinc: in memoria resta solo il risultato.
struct Resampler {
    step: f64,
    pos: f64, // posizione di lettura dentro `buf`
    buf: Vec<[f32; 2]>,
    table: Vec<f32>, // PHASES + 1 filtri da TAPS coefficienti
}

const TAPS: usize = 32;
const PHASES: usize = 256;

impl Resampler {
    fn new(from: u32, to: u32) -> Self {
        let cutoff = (to as f64 / from as f64).min(1.0) * 0.95;
        let mut table = Vec::with_capacity((PHASES + 1) * TAPS);
        for phase in 0..=PHASES {
            let start = table.len();
            for i in 0..TAPS {
                let x = i as f64 - (TAPS / 2 - 1) as f64 - phase as f64 / PHASES as f64;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x * cutoff).sin() / (std::f64::consts::PI * x * cutoff) };
                let w = (x / (TAPS / 2) as f64).clamp(-1.0, 1.0) * std::f64::consts::PI;
                table.push((sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())) as f32);
            }
            let sum: f32 = table[start..].iter().sum();
            table[start..].iter_mut().for_each(|v| *v /= sum);
        }
        Resampler { step: from as f64 / to as f64, pos: 0.0, buf: vec![[0.0; 2]; TAPS / 2 - 1], table }
    }

    fn push(&mut self, input: &[[f32; 2]], out: &mut Vec<[i16; 2]>) {
        self.buf.extend_from_slice(input);
        while self.pos as usize + TAPS <= self.buf.len() {
            let at = self.pos as usize;
            let phase = (self.pos - at as f64) * PHASES as f64;
            let (k, frac) = (phase as usize, phase.fract() as f32);
            let (a, b) = (&self.table[k * TAPS..(k + 1) * TAPS], &self.table[(k + 1) * TAPS..(k + 2) * TAPS]);
            let mut sum = [0f32; 2];
            for (i, s) in self.buf[at..at + TAPS].iter().enumerate() {
                let c = a[i] + (b[i] - a[i]) * frac;
                sum[0] += s[0] * c;
                sum[1] += s[1] * c;
            }
            out.push(sum.map(to_i16));
            self.pos += self.step;
        }
        let used = (self.pos as usize).min(self.buf.len());
        self.buf.drain(..used);
        self.pos -= used as f64;
    }
}

fn to_i16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

pub fn decode(data: Vec<u8>, extension: &str, rate: u32) -> Result<Vec<[i16; 2]>, DecodeError> {
    let (mut out, mut resampler) = (Vec::new(), None::<(u32, Resampler)>);
    let complete = stream(data, extension, |from, frames| {
        if from == rate {
            out.extend(frames.iter().map(|f| f.map(to_i16)));
        } else {
            if resampler.as_ref().is_none_or(|(r, _)| *r != from) {
                resampler = Some((from, Resampler::new(from, rate)));
            }
            resampler.as_mut().unwrap().1.push(frames, &mut out);
        }
        out.len() <= MAX_SECONDS * rate as usize
    })?;
    if !complete {
        return Err(DecodeError::TooLong);
    }
    if let Some((_, r)) = &mut resampler {
        r.push(&[[0.0; 2]; TAPS / 2], &mut out);
    }
    if out.is_empty() {
        return Err(DecodeError::Unreadable("empty".into()));
    }
    out.shrink_to_fit();
    Ok(out)
}

/// Legge un pezzo alla volta, alla frequenza del file, finché `sink` risponde vero.
/// Ritorna falso se è stato `sink` a fermarsi.
pub fn stream(data: Vec<u8>, extension: &str, mut sink: impl FnMut(u32, &[[f32; 2]]) -> bool) -> Result<bool, DecodeError> {
    let bad = |e: &dyn std::fmt::Display| DecodeError::Unreadable(e.to_string());
    let source = MediaSourceStream::new(Box::new(std::io::Cursor::new(data)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let mut format = symphonia::default::get_probe()
        .probe(&hint, source, Default::default(), Default::default())
        .map_err(|e| bad(&e))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| bad(&"no audio"))?;
    let id = track.id;
    let params = track.codec_params.as_ref().and_then(|c| c.audio()).ok_or_else(|| bad(&"no audio"))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| bad(&e))?;

    let mut started = false;
    let (mut samples, mut frames) = (Vec::<f32>::new(), Vec::<[f32; 2]>::new());
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(e) if !started => return Err(bad(&e)),
            Err(_) => break, // file tagliato: si tiene quello che c'è
        };
        if packet.track_id != id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(a) => a,
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(e) => return Err(bad(&e)),
        };
        let (channels, from) = (audio.spec().channels().count(), audio.spec().rate());
        if channels == 0 || from == 0 {
            continue;
        }
        audio.copy_to_vec_interleaved(&mut samples);
        frames.clear();
        frames.extend(samples.chunks_exact(channels).map(|f| [f[0], f[channels.min(2) - 1]]));
        started = true;
        if !sink(from, &frames) {
            return Ok(false);
        }
    }
    Ok(true)
}
