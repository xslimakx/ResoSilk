//! ResoSilk: a dynamic resonance suppressor. It finds the resonances of the signal as they happen
//! and cuts them with an ever-moving EQ of many narrow notches: soft / hard mode, depth,
//! sharpness, selectivity, attack / release, a band editor that steers where it works, stereo
//! L/R or M/S with link and balance, external side chain, mix, trim, delta and soft bypass.

use nih_plug::prelude::*;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::Arc;

mod editor;
pub mod engine;
pub mod params;
pub mod presets;

use engine::{Engine, DISP};
use params::SilkParams;

/// what the editor reads from (and hands to) the audio thread
pub struct Shared {
    pub d_in: Vec<AtomicU32>,
    pub d_out: Vec<AtomicU32>,
    pub d_red: Vec<AtomicU32>,
    pub max_red: AtomicU32,
    pub frames: AtomicU32,
    pub fs: AtomicU32,
    pub latency: AtomicU32,
    pub channels: AtomicU32,
    pub has_sc: AtomicBool,
    /// band listen: -1 none, 0 low cut, 1..4 bands, 5 high cut
    pub band_listen: AtomicI32,
    pub sc_listen: AtomicBool,
    pub listen_dry: AtomicBool,
    pub in_peak: AtomicU32,
    pub out_peak: AtomicU32,
}

impl Shared {
    fn new() -> Self {
        let f = |v: f32| AtomicU32::new(v.to_bits());
        Self {
            d_in: (0..DISP).map(|_| f(-150.0)).collect(),
            d_out: (0..DISP).map(|_| f(-150.0)).collect(),
            d_red: (0..DISP).map(|_| f(0.0)).collect(),
            max_red: f(0.0),
            frames: AtomicU32::new(0),
            fs: f(48000.0),
            latency: AtomicU32::new(0),
            channels: AtomicU32::new(2),
            has_sc: AtomicBool::new(false),
            band_listen: AtomicI32::new(-1),
            sc_listen: AtomicBool::new(false),
            listen_dry: AtomicBool::new(false),
            in_peak: f(0.0),
            out_peak: f(0.0),
        }
    }
    pub fn get(a: &AtomicU32) -> f32 {
        f32::from_bits(a.load(Ordering::Relaxed))
    }
    pub fn put(a: &AtomicU32, v: f32) {
        a.store(v.to_bits(), Ordering::Relaxed);
    }
}

pub struct ResoSilk {
    params: Arc<SilkParams>,
    shared: Arc<Shared>,
    engine: Option<Engine>,
    offline: bool,
    latency: u32,
    frames_seen: u64,
}

impl Default for ResoSilk {
    fn default() -> Self {
        Self { params: Arc::new(SilkParams::default()), shared: Arc::new(Shared::new()), engine: None, offline: false, latency: 0, frames_seen: 0 }
    }
}

impl ResoSilk {
    fn settings(&self) -> engine::Settings {
        let mut s = self.params.settings(self.offline);
        let bl = self.shared.band_listen.load(Ordering::Relaxed);
        s.band_listen = if (0..=5).contains(&bl) { Some(bl as usize) } else { None };
        s.sc_listen = self.shared.sc_listen.load(Ordering::Relaxed);
        s.listen_dry = self.shared.listen_dry.load(Ordering::Relaxed);
        s
    }
}

impl Plugin for ResoSilk {
    const NAME: &'static str = "ResoSilk";
    const VENDOR: &'static str = "ResoSilk";
    const URL: &'static str = "https://github.com/xslimakx/ResoSilk";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            aux_input_ports: &[new_nonzero_u32(2)],
            names: PortNames { aux_inputs: &["Sidechain"], ..PortNames::const_default() },
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            aux_input_ports: &[new_nonzero_u32(1)],
            names: PortNames { aux_inputs: &["Sidechain"], ..PortNames::const_default() },
            ..AudioIOLayout::const_default()
        },
    ];
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _e: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.shared.clone())
    }

    fn initialize(&mut self, layout: &AudioIOLayout, config: &BufferConfig, context: &mut impl InitContext<Self>) -> bool {
        self.offline = config.process_mode == ProcessMode::Offline;
        let mut e = Engine::new(config.sample_rate as f64);
        let ch = layout.main_input_channels.map(|c| c.get()).unwrap_or(2) as usize;
        e.set_channels(ch);
        e.set(&self.settings());
        e.reset();
        self.latency = e.latency() as u32;
        context.set_latency_samples(self.latency);
        Shared::put(&self.shared.fs, config.sample_rate);
        self.shared.latency.store(self.latency, Ordering::Relaxed);
        self.shared.channels.store(ch as u32, Ordering::Relaxed);
        self.engine = Some(e);
        true
    }

    fn reset(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.reset();
        }
    }

    fn process(&mut self, buffer: &mut Buffer, aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        nyashk_common::demo::sanitize(buffer);
        #[cfg(feature = "standalone")]
        demo_signal(buffer);
        let s = self.settings();
        let Some(e) = self.engine.as_mut() else { return ProcessStatus::Normal };
        e.set(&s);
        let nch = buffer.channels().min(2);
        let n = buffer.samples();
        let sc = aux.inputs.get_mut(0).map(|b| b.as_slice_immutable());
        let sc_ch = sc.as_ref().map(|b| b.len()).unwrap_or(0);
        let mut has_sc = false;
        let (mut ipk, mut opk) = (0.0f32, 0.0f32);
        let out = buffer.as_slice();
        for k in 0..n {
            let x = [out[0][k], if nch > 1 { out[1][k] } else { out[0][k] }];
            ipk = ipk.max(x[0].abs()).max(x[1].abs());
            let scv = match &sc {
                Some(b) if sc_ch > 0 => {
                    let a = b[0][k];
                    let c = if sc_ch > 1 { b[1][k] } else { a };
                    if a != 0.0 || c != 0.0 {
                        has_sc = true;
                    }
                    [if a.is_finite() { a } else { 0.0 }, if c.is_finite() { c } else { 0.0 }]
                }
                _ => [0.0; 2],
            };
            let y = e.process(x, scv);
            out[0][k] = y[0];
            opk = opk.max(y[0].abs());
            if nch > 1 {
                out[1][k] = y[1];
                opk = opk.max(y[1].abs());
            }
        }
        let sh = &self.shared;
        if e.m_frames != self.frames_seen {
            self.frames_seen = e.m_frames;
            for i in 0..DISP {
                Shared::put(&sh.d_in[i], e.d_in[i]);
                Shared::put(&sh.d_out[i], e.d_out[i]);
                Shared::put(&sh.d_red[i], e.d_red[i]);
            }
            Shared::put(&sh.max_red, e.m_max_red);
            sh.frames.fetch_add(1, Ordering::Relaxed);
        }
        Shared::put(&sh.in_peak, Shared::get(&sh.in_peak).max(ipk));
        Shared::put(&sh.out_peak, Shared::get(&sh.out_peak).max(opk));
        sh.has_sc.store(has_sc, Ordering::Relaxed);
        let lat = e.latency() as u32;
        if lat != self.latency {
            self.latency = lat;
            sh.latency.store(lat, Ordering::Relaxed);
            context.set_latency_samples(lat);
        }
        ProcessStatus::Normal
    }
}

/// Standalone screenshots (`NYASHK_DEMO=1`): a music-like signal with a ringing resonance and a
/// harsh vocal-like formant, so the display shows the cuts.
#[cfg(feature = "standalone")]
fn demo_signal(buffer: &mut Buffer) {
    use std::sync::atomic::AtomicU64;
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static N: AtomicU64 = AtomicU64::new(0);
    if !*ON.get_or_init(|| std::env::var("NYASHK_DEMO").is_ok()) {
        return;
    }
    let fs = 48000.0f32;
    let n0 = N.fetch_add(buffer.samples() as u64, Ordering::Relaxed);
    static LP: std::sync::Mutex<[f32; 3]> = std::sync::Mutex::new([0.0; 3]);
    let Ok(mut lp) = LP.try_lock() else { return };
    for (i, mut frame) in buffer.iter_samples().enumerate() {
        let idx = n0 + i as u64;
        let t = idx as f32 / fs;
        let r = (idx.wrapping_mul(2654435761).wrapping_add(12345) >> 7) as u32;
        let white = (r % 20000) as f32 / 10000.0 - 1.0;
        lp[0] += 0.08 * (white - lp[0]);
        lp[1] += 0.3 * (white - lp[1]);
        let beat = (-(t * 2.0 % 1.0) * 6.0).exp();
        let w = std::f32::consts::TAU * t;
        let f0 = 146.8;
        let mut tone = 0.0;
        for h in 1..24 {
            let f = f0 * h as f32;
            // a harsh formant near 3 kHz and a ringing mode at 900 Hz
            let form = 1.0 + 5.0 * (-((f - 3100.0) / 350.0).powi(2)).exp() + 3.0 * (-((f - 880.0) / 60.0).powi(2)).exp();
            tone += form * (w * f).sin() / h as f32;
        }
        let swell = 0.6 + 0.4 * (t * 0.7).sin();
        let ring = 0.05 * (w * 5200.0).sin() * (0.5 + 0.5 * (t * 3.0).sin());
        let x = 0.08 * tone * swell + 0.35 * beat * (w * 55.0).sin() + 0.25 * lp[0] + 0.03 * lp[1] + ring;
        for s in frame.iter_mut() {
            *s = 0.7 * x;
        }
    }
}

impl Vst3Plugin for ResoSilk {
    const VST3_CLASS_ID: [u8; 16] = *b"ResoSilkSuppress";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Eq, Vst3SubCategory::Dynamics];
}

nih_export_vst3!(ResoSilk);
