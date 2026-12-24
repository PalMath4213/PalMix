//! Rimozione del rumore di fondo, tutta sul PC, in due versioni.
//!
//! *Leggero*: RNNoise, una rete piccolissima che gira direttamente nel mixer.
//! *Completo*: DeepFilterNet (il plugin LADSPA ufficiale). Pulisce meglio ma pesa molto di più,
//! quindi si carica solo se lo si sceglie. La sua `run` può aspettare il calcolo della rete:
//! lavora in un thread a parte e il mixer scambia campioni con lui senza attendere.
use crate::i18n::{t, tf};
use nnnoiseless::DenoiseState;
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

pub const RATE: u32 = 48000;
const HOP: usize = 480;

// --- leggero ---------------------------------------------------------------------

pub struct Light {
    state: Box<DenoiseState<'static>>,
    input: Vec<f32>,
    ready: VecDeque<f32>,
    active: bool,
}

impl Light {
    pub fn new() -> Self {
        Light { state: DenoiseState::new(), input: Vec::with_capacity(HOP), ready: VecDeque::with_capacity(16384), active: false }
    }

    pub fn process(&mut self, x: &mut [f32], on: bool) {
        if !on {
            self.active = false;
            return;
        }
        if !self.active {
            self.active = true;
            self.state = DenoiseState::new();
            self.input.clear();
            self.ready.clear();
            self.ready.extend([0.0; HOP - 1]); // basta perché non manchino mai campioni
        }
        for v in x {
            self.input.push(*v * 32767.0); // RNNoise lavora sulla scala dei 16 bit
            if self.input.len() == HOP {
                let mut out = [0f32; HOP];
                self.state.process_frame(&mut out, &self.input);
                self.input.clear();
                self.ready.extend(out.iter().map(|o| o / 32767.0));
            }
            *v = self.ready.pop_front().unwrap_or(0.0);
        }
    }
}

// --- completo ----------------------------------------------------------------------

/// Nome della porta -> valore.
const CONTROLS: [(&str, f32); 6] = [
    ("Attenuation Limit (dB)", 100.0),
    ("Min processing threshold (dB)", -10.0),
    ("Max ERB processing threshold (dB)", 30.0),
    ("Max DF processing threshold (dB)", 20.0),
    ("Min Processing Buffer (frames)", 1.0),
    ("Post Filter Beta", 0.02),
];

type Handle = *mut c_void;

#[repr(C)]
struct Descriptor {
    unique_id: c_ulong,
    label: *const c_char,
    properties: c_int,
    name: *const c_char,
    maker: *const c_char,
    copyright: *const c_char,
    port_count: c_ulong,
    port_descriptors: *const c_int,
    port_names: *const *const c_char,
    port_range_hints: *const c_void,
    implementation_data: *mut c_void,
    instantiate: unsafe extern "C" fn(*const Descriptor, c_ulong) -> Handle,
    connect_port: unsafe extern "C" fn(Handle, c_ulong, *mut f32),
    activate: *const c_void,
    run: unsafe extern "C" fn(Handle, c_ulong),
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<f32>,
    ready: VecDeque<f32>,
    cushion: usize, // margine per i tempi di calcolo
    flush: u32,     // blocchi di silenzio per svuotare la rete dalla voce precedente
    active: bool,
}

/// Una sola istanza per processo: il plugin non libera mai il suo thread.
pub struct Full {
    queue: Mutex<Queue>,
    wake: Condvar,
    pub late: AtomicU32, // volte in cui il risultato non era pronto
}

impl Full {
    pub fn load(path: &Path) -> Result<Arc<Self>, String> {
        let full = Arc::new(Full { queue: Mutex::default(), wake: Condvar::new(), late: AtomicU32::new(0) });
        let worker = full.clone();
        let path = path.to_owned();
        let (told, answer) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("antirumore".into())
            .spawn(move || unsafe {
                let mut input = vec![0f32; HOP];
                let mut output = vec![0f32; HOP];
                let mut controls = vec![0f32; 16];
                match Self::open(&path, &mut input, &mut output, &mut controls) {
                    Ok((handle, run)) => {
                        let _ = told.send(Ok(()));
                        worker.work(handle, run, &mut input, &output);
                    }
                    Err(e) => drop(told.send(Err(e))),
                }
            })
            .map_err(|e| e.to_string())?;
        answer.recv().map_err(|e| e.to_string())??;
        Ok(full)
    }

    #[allow(clippy::type_complexity)]
    unsafe fn open(path: &Path, input: &mut [f32], output: &mut [f32], controls: &mut [f32])
        -> Result<(Handle, unsafe extern "C" fn(Handle, c_ulong)), String> {
        let lib = libloading::Library::new(path).map_err(|e| e.to_string())?;
        let find: libloading::Symbol<unsafe extern "C" fn(c_ulong) -> *const Descriptor> =
            lib.get(b"ladspa_descriptor\0").map_err(|e| e.to_string())?;
        let descriptor = find(0); // mono
        let fail = || t("DeepFilterNet non si avvia");
        let plugin = descriptor.as_ref().ok_or_else(fail)?;
        let handle = (plugin.instantiate)(descriptor, RATE as c_ulong);
        if handle.is_null() || plugin.port_count as usize > controls.len() {
            return Err(fail());
        }
        for i in 0..plugin.port_count as usize {
            let data = match i {
                0 => input.as_mut_ptr(),
                1 => output.as_mut_ptr(),
                _ => {
                    let name = CStr::from_ptr(*plugin.port_names.add(i)).to_string_lossy();
                    controls[i] = CONTROLS.iter().find(|(k, _)| *k == name).ok_or_else(fail)?.1;
                    &mut controls[i]
                }
            };
            (plugin.connect_port)(handle, i as c_ulong, data);
        }
        std::mem::forget(lib);
        Ok((handle, plugin.run))
    }

    unsafe fn work(&self, handle: Handle, run: unsafe extern "C" fn(Handle, c_ulong), input: &mut [f32], output: &[f32]) {
        loop {
            let flushing;
            {
                let mut q = self.queue.lock().unwrap();
                while q.flush == 0 && q.waiting.len() < HOP {
                    q = self.wake.wait(q).unwrap();
                }
                flushing = q.flush > 0;
                if flushing {
                    q.flush -= 1;
                    input.fill(0.0);
                } else {
                    for (i, v) in input.iter_mut().zip(q.waiting.drain(..HOP)) {
                        *i = v;
                    }
                }
            }
            run(handle, HOP as c_ulong);
            if !flushing {
                // letture "volatili" non servono: `run` è una chiamata esterna, il compilatore rilegge
                let done = std::slice::from_raw_parts(std::hint::black_box(output.as_ptr()), HOP);
                self.queue.lock().unwrap().ready.extend(done);
            }
        }
    }

    /// Dal mixer: non aspetta mai il calcolo.
    pub fn process(&self, x: &mut [f32], on: bool) {
        let mut q = self.queue.lock().unwrap();
        if !on {
            q.active = false;
            return;
        }
        let n = x.len();
        if !q.active {
            q.active = true;
            q.waiting.clear();
            q.ready.clear();
            q.cushion = HOP + n;
            q.flush = 6;
            let silence = q.cushion;
            q.ready.extend(std::iter::repeat_n(0.0, silence));
        }
        q.waiting.extend(x.iter());
        if q.ready.len() > q.cushion + 4 * HOP {
            // smaltito un ingorgo: non accumulare ritardo
            let extra = q.ready.len() - q.cushion;
            q.ready.drain(..extra);
        }
        if q.ready.len() < n {
            self.late.fetch_add(1, Ordering::Relaxed);
        }
        for v in x {
            *v = q.ready.pop_front().unwrap_or(0.0);
        }
        drop(q);
        self.wake.notify_one();
    }
}

pub fn load_full() -> Result<Arc<Full>, String> {
    let name = if cfg!(windows) { "deep_filter.dll" } else { "libdeep_filter.so" };
    Full::load(&crate::paths::base().join("lib").join(name)).map_err(|e| tf("Antirumore non disponibile: {e}", &[("e", &e)]))
}
