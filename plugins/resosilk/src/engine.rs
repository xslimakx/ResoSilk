//! The ResoSilk engine: a dynamic resonance suppressor.
//!
//! The signal is cut into overlapping windows (STFT). In every window the spectrum of the
//! detection signal (the input, or the external side chain) is compared with its own smooth
//! envelope: what pokes out of the envelope is a resonance. How far it pokes out, minus the
//! selectivity threshold and plus the band editor's sensitivity, decides how deep a cut it gets
//! (depth); sharpness decides how narrow the cuts are. The cuts move with a frequency-dependent
//! attack and release (faster at the top) and are applied as a smooth, ever-changing EQ curve on
//! the audio, then the windows are overlap-added back. Mix, trim, delta and a soft bypass sit
//! after it, aligned with the latency.

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// number of display points (log spaced 20 Hz .. 20 kHz) handed to the editor
pub const DISP: usize = 320;
pub const DISP_LO: f32 = 20.0;
pub const DISP_HI: f32 = 20000.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Soft,
    Hard,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum StereoMode {
    LeftRight,
    MidSide,
}

/// how often the cuts are recomputed (the hop between windows)
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Resolution {
    Eco,
    High,
    Ultra,
}

impl Resolution {
    pub fn overlap(self) -> usize {
        match self {
            Resolution::Eco => 4,
            Resolution::High => 8,
            Resolution::Ultra => 16,
        }
    }
}

/// window length: short = less latency, long = finer low end
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Window {
    Short,
    Normal,
    Long,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BandKind {
    Peak,
    LowShelf,
    HighShelf,
    BandShelf,
    BandReject,
    Tilt,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Band {
    pub on: bool,
    pub kind: BandKind,
    pub freq: f32,
    /// sensitivity in dB: + = more processing here, - = less
    pub sens: f32,
    pub q: f32,
    /// -1 = only the first channel (L or M) .. +1 = only the second (R or S)
    pub balance: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cut {
    pub on: bool,
    pub freq: f32,
    /// dB / octave: 6, 12, 24 or 48
    pub slope: f32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub mode: Mode,
    /// 0 .. 20
    pub depth: f32,
    /// 0 .. 10
    pub sharpness: f32,
    /// 0 .. 10
    pub selectivity: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub stereo: StereoMode,
    /// 0 .. 1
    pub link: f32,
    /// -1 .. 1
    pub balance: f32,
    /// 0 .. 1
    pub mix: f32,
    pub trim_db: f32,
    pub input_db: f32,
    pub delta: bool,
    pub bypass: bool,
    pub sidechain: bool,
    pub sc_listen: bool,
    /// 0 = low cut, 1..=4 = bands, 5 = high cut
    pub band_listen: Option<usize>,
    /// band listen plays the band's region of the dry signal instead of what it takes away
    pub listen_dry: bool,
    pub resolution: Resolution,
    /// 1, 2 or 4
    pub oversample: usize,
    pub window: Window,
    pub low_cut: Cut,
    pub high_cut: Cut,
    pub bands: [Band; 4],
}

impl Default for Settings {
    fn default() -> Self {
        let b = |kind, freq, q| Band { on: true, kind, freq, sens: 0.0, q, balance: 0.0 };
        Self {
            mode: Mode::Soft,
            depth: 5.0,
            sharpness: 4.0,
            selectivity: 3.5,
            attack_ms: 5.0,
            release_ms: 50.0,
            stereo: StereoMode::LeftRight,
            link: 1.0,
            balance: 0.0,
            mix: 1.0,
            trim_db: 0.0,
            input_db: 0.0,
            delta: false,
            bypass: false,
            sidechain: false,
            sc_listen: false,
            band_listen: None,
            listen_dry: false,
            resolution: Resolution::High,
            oversample: 1,
            window: Window::Normal,
            low_cut: Cut { on: true, freq: 40.0, slope: 12.0 },
            high_cut: Cut { on: false, freq: 20000.0, slope: 12.0 },
            bands: [b(BandKind::LowShelf, 180.0, 0.7), b(BandKind::Peak, 800.0, 1.0), b(BandKind::Peak, 3500.0, 1.0), b(BandKind::HighShelf, 9000.0, 0.7)],
        }
    }
}

// ------------------------------------------------------------------ shapes of the band editor

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

impl Band {
    /// the band's sensitivity curve in dB at `f` (band reject returns 0: it acts on the weight)
    pub fn curve_db(&self, f: f32) -> f32 {
        if !self.on {
            return 0.0;
        }
        self.sens * self.shape(f)
    }
    /// the band's shape at `f`, -1 .. 1 (unit sensitivity)
    pub fn shape(&self, f: f32) -> f32 {
        let u = (f.max(1.0) / self.freq).log2();
        let q = self.q.max(0.1);
        let sig = 0.6 / q; // gaussian width (octaves)
        let edge = 0.3 / q; // shelf transition (octaves)
        match self.kind {
            BandKind::Peak => (-0.5 * (u / sig).powi(2)).exp(),
            BandKind::LowShelf => 1.0 - sigmoid(u / edge),
            BandKind::HighShelf => sigmoid(u / edge),
            BandKind::BandShelf => {
                let h = 0.8 / q;
                sigmoid((u + h) / (0.25 * edge + 0.05)) - sigmoid((u - h) / (0.25 * edge + 0.05))
            }
            BandKind::BandReject => 0.0,
            BandKind::Tilt => (u / (1.2 / q + 0.5)).tanh(),
        }
    }
    /// how strongly this band touches `f`, 0 .. 1 (for band listen, band balance, reject)
    pub fn influence(&self, f: f32) -> f32 {
        let u = (f.max(1.0) / self.freq).log2();
        let q = self.q.max(0.1);
        match self.kind {
            BandKind::BandReject => (-0.5 * (u / (0.45 / q)).powi(2)).exp(),
            BandKind::Tilt => self.shape(f).abs(),
            _ => self.shape(f).abs(),
        }
    }
}

impl Cut {
    /// weight 0 .. 1 of a low cut (`high = false`) or high cut at `f`
    pub fn weight(&self, f: f32, high: bool) -> f32 {
        if !self.on {
            return 1.0;
        }
        let n = (self.slope / 6.0).max(1.0);
        let r = if high { f / self.freq } else { self.freq / f.max(1.0) };
        1.0 / (1.0 + r.powf(2.0 * n)).sqrt()
    }
}

/// the sensitivity curve (dB) and processing weight (0..1) of the whole band editor at `f`
pub fn editor_curve(s: &Settings, f: f32) -> (f32, f32) {
    let mut db = 0.0;
    let mut w = s.low_cut.weight(f, false) * s.high_cut.weight(f, true);
    for b in s.bands.iter().filter(|b| b.on) {
        if b.kind == BandKind::BandReject {
            w *= 1.0 - b.influence(f);
        } else {
            db += b.curve_db(f);
        }
    }
    (db, w)
}

// ------------------------------------------------------------------ helpers

fn sqrt_hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| (std::f64::consts::PI * i as f64 / n as f64).sin() as f32).collect()
}

/// smooth `src` over a band `[k*lo, k*hi]` around every bin (log-frequency smoothing), via prefix sums
fn smooth_log(src: &[f32], dst: &mut [f32], prefix: &mut [f64], width_oct: f32, min_half: f32) {
    let n = src.len();
    prefix[0] = 0.0;
    for k in 0..n {
        prefix[k + 1] = prefix[k] + src[k] as f64;
    }
    let lo = 1.0 - 2f32.powf(-0.5 * width_oct);
    let hi = 2f32.powf(0.5 * width_oct) - 1.0;
    for k in 0..n {
        let kf = k as f32;
        let a = (kf - (kf * lo).max(min_half)).floor().max(0.0) as usize;
        let b = ((kf + (kf * hi).max(min_half)).ceil() as usize + 1).min(n);
        dst[k] = ((prefix[b] - prefix[a]) / (b - a) as f64) as f32;
    }
}

struct Plans {
    m: usize,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
}

/// smoothed 0..1 switch (crossfades of bypass / delta, no clicks)
#[derive(Clone, Copy)]
struct Fade {
    v: f32,
    c: f32,
}
impl Fade {
    fn tick(&mut self, on: bool) -> f32 {
        let t = if on { 1.0 } else { 0.0 };
        self.v += (t - self.v) * self.c;
        if (self.v - t).abs() < 1e-5 {
            self.v = t;
        }
        self.v
    }
}

pub struct Engine {
    fs: f32,
    ch: usize,
    nbase: usize,
    pub s: Settings,
    offline: bool,
    // current configuration
    n: usize,
    m: usize,
    hop: usize,
    plans: Vec<Plans>,
    win: Vec<f32>,
    // time-domain state
    inbuf: [Vec<f32>; 2],
    scbuf: [Vec<f32>; 2],
    acc: [Vec<f32>; 2],
    outq: [Vec<f32>; 2],
    dry: [Vec<f32>; 2],
    scdry: [Vec<f32>; 2],
    dpos: usize,
    hc: usize,
    // spectral state
    frame: Vec<f32>,
    spec: [Vec<Complex32>; 2],
    sc_spec: Vec<Complex32>,
    scratch_f: Vec<Complex32>,
    scratch_i: Vec<Complex32>,
    pow: [Vec<f32>; 2],
    lvl: Vec<f32>,
    fine: Vec<f32>,
    env: Vec<f32>,
    red: Vec<f32>,
    redsm: Vec<f32>,
    prefix: Vec<f64>,
    rs: [Vec<f32>; 2],
    /// last frame's fine spectrum (transient detection of soft mode)
    prev_fine: [Vec<f32>; 2],
    pub m_transient: f32,
    trans_hold: [f32; 2],
    trans_age: [usize; 2],
    gain: Vec<f32>,
    // per-bin tables
    sens: Vec<f32>,
    weight: Vec<f32>,
    bal: Vec<f32>,
    listen: Vec<f32>,
    ca: Vec<f32>,
    cr: Vec<f32>,
    cache_editor: Option<(Settings, usize)>,
    cache_time: (f32, f32, usize, usize),
    // output stage
    f_bypass: Fade,
    f_delta: Fade,
    trim: f32,
    // meters for the editor
    pub d_in: Vec<f32>,
    pub d_out: Vec<f32>,
    pub d_red: Vec<f32>,
    pub m_max_red: f32,
    pub m_frames: u64,
    disp_bins: Vec<(usize, usize, f32)>,
    /// the reduction really applied per bin (after smoothing and mix), max over channels
    appl: Vec<f32>,
    /// display analysis: the audio, 4x zero-padded (the true shape between the bins)
    dspec: Vec<Complex32>,
    dpow_in: Vec<f32>,
    dpow_out: Vec<f32>,
    dcount: usize,
}

impl Engine {
    pub fn new(fs: f64) -> Self {
        let fs = fs as f32;
        let nbase = if fs <= 50_000.0 {
            2048
        } else if fs <= 100_000.0 {
            4096
        } else {
            8192
        };
        let nmax = nbase * 2;
        let mmax = nmax * 4;
        let mut planner = RealFftPlanner::<f32>::new();
        let mut plans = Vec::new();
        let mut m = nbase / 2;
        while m <= mmax {
            plans.push(Plans { m, fwd: planner.plan_fft_forward(m), inv: planner.plan_fft_inverse(m) });
            m *= 2;
        }
        let scratch = plans.iter().map(|p| p.fwd.get_scratch_len().max(p.inv.get_scratch_len())).max().unwrap_or(0);
        let z = |len: usize| vec![0.0f32; len];
        let zc = |len: usize| vec![Complex32::new(0.0, 0.0); len];
        let nb = mmax / 2 + 1;
        let mut e = Self {
            fs,
            ch: 2,
            nbase,
            s: Settings::default(),
            offline: false,
            n: nbase,
            m: nbase,
            hop: nbase / 8,
            plans,
            win: sqrt_hann(nbase),
            inbuf: [z(nmax), z(nmax)],
            scbuf: [z(nmax), z(nmax)],
            acc: [z(nmax), z(nmax)],
            outq: [z(nmax), z(nmax)],
            dry: [z(nmax + 1), z(nmax + 1)],
            scdry: [z(nmax + 1), z(nmax + 1)],
            dpos: 0,
            hc: 0,
            frame: z(mmax),
            spec: [zc(nb), zc(nb)],
            sc_spec: zc(nb),
            scratch_f: zc(scratch),
            scratch_i: zc(scratch),
            pow: [z(nb), z(nb)],
            lvl: z(nb),
            fine: z(nb),
            env: z(nb),
            red: z(nb),
            redsm: z(nb),
            prefix: vec![0.0; nb + 1],
            rs: [z(nb), z(nb)],
            prev_fine: [vec![-200.0; nb], vec![-200.0; nb]],
            m_transient: 0.0,
            trans_hold: [0.0; 2],
            trans_age: [0; 2],
            gain: z(nb),
            sens: z(nb),
            weight: z(nb),
            bal: z(nb),
            listen: z(nb),
            ca: z(nb),
            cr: z(nb),
            cache_editor: None,
            cache_time: (-1.0, -1.0, 0, 0),
            f_bypass: Fade { v: 0.0, c: 1.0 - (-1.0 / (0.01 * fs)).exp() },
            f_delta: Fade { v: 0.0, c: 1.0 - (-1.0 / (0.01 * fs)).exp() },
            trim: 1.0,
            d_in: vec![-150.0; DISP],
            d_out: vec![-150.0; DISP],
            d_red: vec![0.0; DISP],
            m_max_red: 0.0,
            m_frames: 0,
            disp_bins: Vec::new(),
            appl: z(nb),
            dspec: zc(nb),
            dpow_in: z(nb),
            dpow_out: z(nb),
            dcount: 0,
        };
        e.configure();
        e
    }

    pub fn set_channels(&mut self, ch: usize) {
        self.ch = ch.clamp(1, 2);
    }

    /// offline (bounce) rendering: `quality` overrides resolution / oversampling when given
    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    pub fn latency(&self) -> usize {
        self.n
    }

    pub fn fft_size(&self) -> usize {
        self.m
    }

    pub fn sample_rate(&self) -> f32 {
        self.fs
    }

    fn want_n(&self, w: Window) -> usize {
        match w {
            Window::Short => self.nbase / 2,
            Window::Normal => self.nbase,
            Window::Long => self.nbase * 2,
        }
    }

    pub fn set(&mut self, s: &Settings) {
        let n = self.want_n(s.window);
        let m = n * s.oversample.clamp(1, 4).next_power_of_two().min(4);
        let hop = n / s.resolution.overlap();
        let changed = n != self.n || m != self.m || hop != self.hop;
        self.s = s.clone();
        self.trim = 10f32.powf(s.trim_db / 20.0);
        if changed {
            let n_changed = n != self.n;
            self.n = n;
            self.m = m;
            self.hop = hop;
            if n_changed {
                self.reset();
            }
            self.configure();
        }
    }

    fn configure(&mut self) {
        self.win = sqrt_hann(self.n);
        self.cache_editor = None;
        self.cache_time = (-1.0, -1.0, 0, 0);
        let nb = 4 * self.n / 2 + 1;
        let df = self.fs / (4 * self.n) as f32;
        // display: every display point reads the bins of its slice of the log axis
        self.disp_bins.clear();
        let r = (DISP_HI / DISP_LO).ln();
        for i in 0..DISP {
            let f0 = DISP_LO * (r * (i as f32 - 0.5) / (DISP - 1) as f32).exp();
            let f1 = DISP_LO * (r * (i as f32 + 0.5) / (DISP - 1) as f32).exp();
            let fc = DISP_LO * (r * i as f32 / (DISP - 1) as f32).exp();
            let a = ((f0 / df).floor() as usize).clamp(1, nb - 1);
            let b = ((f1 / df).ceil() as usize).clamp(a + 1, nb);
            self.disp_bins.push((a, b, fc / df));
        }
        for c in 0..2 {
            for v in self.rs[c].iter_mut() {
                *v = 0.0;
            }
        }
    }

    pub fn reset(&mut self) {
        for c in 0..2 {
            for b in [&mut self.inbuf[c], &mut self.scbuf[c], &mut self.acc[c], &mut self.outq[c], &mut self.dry[c], &mut self.scdry[c], &mut self.rs[c]] {
                b.iter_mut().for_each(|v| *v = 0.0);
            }
        }
        self.dpos = 0;
        self.hc = 0;
        for c in 0..2 {
            self.prev_fine[c].iter_mut().for_each(|v| *v = -200.0);
        }
        self.f_bypass.v = if self.s.bypass { 1.0 } else { 0.0 };
        self.f_delta.v = if self.s.delta { 1.0 } else { 0.0 };
    }

    fn update_tables(&mut self) {
        let nb = self.m / 2 + 1;
        let df = self.fs / self.m as f32;
        let key = (self.s.clone(), self.m);
        let editor_same = self.cache_editor.as_ref().map(|(s, m)| *m == self.m && s.bands == self.s.bands && s.low_cut == self.s.low_cut && s.high_cut == self.s.high_cut && s.balance == self.s.balance && s.band_listen == self.s.band_listen).unwrap_or(false);
        if !editor_same {
            for k in 0..nb {
                let f = (k as f32 * df).max(df * 0.5);
                let (db, w) = editor_curve(&self.s, f);
                self.sens[k] = db;
                self.weight[k] = w;
                let mut b = self.s.balance;
                for band in self.s.bands.iter().filter(|b| b.on) {
                    b += band.balance * band.influence(f);
                }
                self.bal[k] = b.clamp(-1.0, 1.0);
                self.listen[k] = match self.s.band_listen {
                    Some(0) => 1.0 - self.s.low_cut.weight(f, false),
                    Some(5) => 1.0 - self.s.high_cut.weight(f, true),
                    Some(i) if (1..=4).contains(&i) => self.s.bands[i - 1].influence(f),
                    _ => 1.0,
                };
            }
            self.cache_editor = Some(key);
        }
        let t = (self.s.attack_ms, self.s.release_ms, self.hop, self.m);
        if t != self.cache_time {
            let hop_s = self.hop as f32 / self.fs;
            for k in 0..nb {
                let f = (k as f32 * df).max(20.0);
                // frequency-dependent: slower in the lows, faster in the highs
                let scale = (1000.0 / f).powf(0.5).clamp(0.3, 3.0);
                let ta = (self.s.attack_ms * 0.001 * scale).max(1e-5);
                let tr = (self.s.release_ms * 0.001 * scale).max(1e-5);
                self.ca[k] = (-hop_s / ta).exp();
                self.cr[k] = (-hop_s / tr).exp();
            }
            self.cache_time = t;
        }
    }

    /// one stereo (or mono: `x[1]` ignored) sample in, one out. `sc` is the external side chain.
    #[inline]
    pub fn process(&mut self, x: [f32; 2], sc: [f32; 2]) -> [f32; 2] {
        let gin = if self.s.input_db != 0.0 { 10f32.powf(self.s.input_db / 20.0) } else { 1.0 };
        let x = [x[0] * gin, x[1] * gin];
        let ms = self.ch == 2 && self.s.stereo == StereoMode::MidSide;
        let enc = |v: [f32; 2]| if ms { [0.5 * (v[0] + v[1]), 0.5 * (v[0] - v[1])] } else { v };
        let xe = enc(x);
        let se = enc(sc);
        let n = self.n;
        let hop = self.hop;
        let w = n - hop + self.hc;
        for c in 0..self.ch {
            self.inbuf[c][w] = xe[c];
            self.scbuf[c][w] = se[c];
        }
        // delayed dry (exactly the latency)
        let dl = n + 1;
        let rp = (self.dpos + 1) % dl;
        let mut dry = [0.0f32; 2];
        let mut scd = [0.0f32; 2];
        for c in 0..self.ch {
            self.dry[c][self.dpos] = x[c];
            self.scdry[c][self.dpos] = sc[c];
            dry[c] = self.dry[c][rp];
            scd[c] = self.scdry[c][rp];
        }
        self.dpos = rp;
        // the wet signal leaving the overlap-add
        let mut wet = [0.0f32; 2];
        for c in 0..self.ch {
            wet[c] = self.outq[c][self.hc];
        }
        self.hc += 1;
        if self.hc >= hop {
            self.hc = 0;
            self.frame_process();
        }
        if ms {
            wet = [wet[0] + wet[1], wet[0] - wet[1]];
        }
        if self.ch == 1 {
            dry[1] = dry[0];
            wet[1] = wet[0];
            scd[1] = scd[0];
        }
        if self.s.sc_listen {
            return scd;
        }
        if self.s.band_listen.is_some() {
            if self.s.listen_dry {
                // the band's region of the dry signal
                return wet;
            }
            // only what this band takes away
            return [dry[0] - wet[0], dry[1] - wet[1]];
        }
        let mix = self.s.mix;
        let fb = self.f_bypass.tick(self.s.bypass);
        let fd = self.f_delta.tick(self.s.delta);
        let mut y = [0.0f32; 2];
        for c in 0..2 {
            let proc = mix * wet[c] * self.trim + (1.0 - mix) * dry[c];
            let delta = mix * (dry[c] - wet[c]);
            let v = proc + fd * (delta - proc);
            y[c] = v + fb * (dry[c] - v);
        }
        y
    }

    fn frame_process(&mut self) {
        self.update_tables();
        let n = self.n;
        let m = self.m;
        let hop = self.hop;
        let nb = m / 2 + 1;
        let df = self.fs / m as f32;
        let pi = self.plans.iter().position(|p| p.m == m).unwrap_or(0);
        let fwd = self.plans[pi].fwd.clone();
        let inv = self.plans[pi].inv.clone();
        let use_sc = self.s.sidechain;
        // calibration: a full-scale sine reads 0 dB in its bin (sqrt-Hann sum = 2n/pi)
        let cal = -20.0 * (n as f32 / std::f32::consts::PI).log10();

        // ---- analysis
        for c in 0..self.ch {
            for i in 0..n {
                self.frame[i] = self.inbuf[c][i] * self.win[i];
            }
            self.frame[n..m].iter_mut().for_each(|v| *v = 0.0);
            let _ = fwd.process_with_scratch(&mut self.frame[..m], &mut self.spec[c][..nb], &mut self.scratch_f);
            if use_sc {
                for i in 0..n {
                    self.frame[i] = self.scbuf[c][i] * self.win[i];
                }
                self.frame[n..m].iter_mut().for_each(|v| *v = 0.0);
                let _ = fwd.process_with_scratch(&mut self.frame[..m], &mut self.sc_spec[..nb], &mut self.scratch_f);
                for k in 0..nb {
                    self.pow[c][k] = self.sc_spec[k].norm_sqr();
                }
            } else {
                for k in 0..nb {
                    self.pow[c][k] = self.spec[c][k].norm_sqr();
                }
            }
        }

        // ---- detection and the cuts, per channel
        let s = self.s.clone();
        let sh = s.sharpness.clamp(0.0, 10.0);
        let w_fine = 0.5 * (1.0f32 / 24.0).powf(sh / 10.0); // 1/2 .. 1/48 octave
        let w_env = (4.0 * w_fine).clamp(0.75, 2.0);
        let thr = -4.0 + 1.4 * s.selectivity.clamp(0.0, 10.0);
        let hard = s.mode == Mode::Hard;
        let k_amt = if hard { s.depth.max(0.0) / 10.0 } else { s.depth.max(0.0) / 10.0 * 0.55 };
        let knee = 3.0f32;
        let link = if self.ch == 2 { s.link.clamp(0.0, 1.0) } else { 0.0 };
        let min_half_gain = 1.5 * (self.m / n) as f32;
        let mut max_red = 0.0f32;
        let listen_dry = s.listen_dry && s.band_listen.is_some();
        let frame_rate = self.fs / hop as f32;
        let every = ((frame_rate / 60.0).ceil() as usize).max(1);
        self.dcount += 1;
        let disp_now = self.dcount >= every;
        if disp_now {
            self.dcount = 0;
        }
        let dpi = self.plans.iter().position(|p| p.m == 4 * n).unwrap_or(0);
        let dfwd = self.plans[dpi].fwd.clone();
        for c in 0..self.ch {
            // linked detection: mix of this channel and the sum
            for k in 0..nb {
                let own = self.pow[c][k];
                let sum = if self.ch == 2 { 0.5 * (self.pow[0][k] + self.pow[1][k]) } else { own };
                let p = own + link * (sum - own);
                self.lvl[k] = p;
            }
            // fine spectrum: power-domain smoothing keeps the peaks' height
            smooth_log(&self.lvl[..nb], &mut self.fine[..nb], &mut self.prefix, w_fine, 0.5);
            for k in 0..nb {
                self.fine[k] = 10.0 * (self.fine[k] + 1e-14).log10() + cal;
            }
            // envelope: dB-domain smoothing ignores the peaks
            smooth_log(&self.fine[..nb], &mut self.env[..nb], &mut self.prefix, w_env, 2.0);
            // transient detection: a broadband onset makes many bins jump at once (soft mode
            // then lets it through; a lone resonance appearing is not a transient)
            let (k_lo, k_hi) = (((60.0 / df) as usize).max(1), ((12000.0 / df) as usize).min(nb - 1));
            let step = 2.0 * (hop as f32 / (0.005 * self.fs)).clamp(0.25, 4.0);
            let mut rising = 0usize;
            for k in k_lo..k_hi {
                let f = self.fine[k].max(-100.0);
                if f - self.prev_fine[c][k] > step {
                    rising += 1;
                }
                self.prev_fine[c][k] = f;
            }
            let frac = rising as f32 / (k_hi - k_lo).max(1) as f32;
            let now = if hard { 0.0 } else { ((frac - 0.12) / 0.3).clamp(0.0, 1.0) };
            // hold it for one window: every window that contains the onset must spare it
            // (held at full strength for one window length, then fading over half a window)
            if now >= self.trans_hold[c] {
                self.trans_hold[c] = now;
                self.trans_age[c] = 0;
            } else {
                self.trans_age[c] += hop;
                if self.trans_age[c] > n {
                    self.trans_hold[c] = (self.trans_hold[c] - 2.0 * hop as f32 / n as f32).max(0.0);
                }
            }
            let trans = self.trans_hold[c];
            if c == 0 {
                self.m_transient = trans;
            }
            // second pass: a rounder envelope that does not dip into the notches
            self.red[..nb].copy_from_slice(&self.env[..nb]);
            smooth_log(&self.red[..nb], &mut self.env[..nb], &mut self.prefix, w_env, 2.0);
            for k in 0..nb {
                let f = self.fine[k];
                let mut x = f - self.env[k];
                if hard {
                    // hard: level dependent - loud resonances are hit harder
                    x = 1.25 * x + 0.3 * (f + 45.0).clamp(-25.0, 30.0);
                }
                x += self.sens[k];
                let o = x - thr;
                let o = if o <= -0.5 * knee {
                    0.0
                } else if o < 0.5 * knee {
                    (o + 0.5 * knee).powi(2) / (2.0 * knee)
                } else {
                    o
                };
                // silence is never cut
                let gate = ((f + 110.0) / 10.0).clamp(0.0, 1.0);
                self.red[k] = (o * k_amt * gate).min(60.0);
            }
            // sharpness: the cut shape (narrow and deep .. broad and gentle)
            smooth_log(&self.red[..nb], &mut self.redsm[..nb], &mut self.prefix, 0.5 * w_fine, 0.5);
            // balance and weights
            let ch_sign = if c == 0 { -1.0 } else { 1.0 };
            for k in 0..nb {
                let b = self.bal[k];
                let fac = if self.ch == 2 { (1.0 + ch_sign * b).min(1.0).max(0.0) } else { 1.0 };
                let mut target = self.redsm[k] * self.weight[k] * fac;
                let r = &mut self.rs[c][k];
                if target > *r {
                    // soft: on an onset new cuts hold back, so the transient passes
                    target = *r + (target - *r) * (1.0 - trans);
                }
                let coef = if target > *r { self.ca[k] } else { self.cr[k] };
                *r = target + (*r - target) * coef;
                if *r < 1e-6 {
                    *r = 0.0;
                }
            }
            // the gain curve, smoothed enough in frequency to stay a short filter
            for k in 0..nb {
                let r = self.rs[c][k] * self.listen[k];
                self.red[k] = r;
            }
            // smooth in the dB domain (bounded filter length, no time-aliasing clicks)
            smooth_log(&self.red[..nb], &mut self.redsm[..nb], &mut self.prefix, 0.0, min_half_gain);
            for k in 0..nb {
                self.gain[k] = 10f32.powf(-self.redsm[k] / 20.0);
                if listen_dry {
                    self.spec[c][k] *= self.listen[k];
                } else {
                    self.spec[c][k] *= self.gain[k];
                }
                // what the listener really gets: wet and dry are mixed as amplitudes
                let a = -20.0 * (s.mix * self.gain[k] + (1.0 - s.mix)).max(1e-6).log10();
                self.appl[k] = if c == 0 { a } else { self.appl[k].max(a) };
                let fk = k as f32 * df;
                if fk > 20.0 && fk < 20000.0 {
                    max_red = max_red.max(a);
                }
            }
            self.spec[c][0].im = 0.0;
            self.spec[c][nb - 1].im = 0.0;
            // display (~60 per second): the audio of this channel, 4x zero-padded; the output
            // is the same spectrum through this frame's real gain curve
            if disp_now {
                let md = 4 * n;
                let nbd = md / 2 + 1;
                for i in 0..n {
                    self.frame[i] = self.inbuf[c][i] * self.win[i];
                }
                self.frame[n..md].iter_mut().for_each(|v| *v = 0.0);
                let _ = dfwd.process_with_scratch(&mut self.frame[..md], &mut self.dspec[..nbd], &mut self.scratch_f);
                let ratio = m as f32 / md as f32;
                let w = 1.0 / self.ch as f32;
                for j in 0..nbd {
                    let pw = self.dspec[j].norm_sqr();
                    let kf = j as f32 * ratio;
                    let k0 = (kf as usize).min(nb - 2);
                    let t = kf - k0 as f32;
                    let g = self.gain[k0] + (self.gain[k0 + 1] - self.gain[k0]) * t;
                    let gm = s.mix * g + (1.0 - s.mix);
                    if c == 0 {
                        self.dpow_in[j] = w * pw;
                        self.dpow_out[j] = w * pw * gm * gm;
                    } else {
                        self.dpow_in[j] += w * pw;
                        self.dpow_out[j] += w * pw * gm * gm;
                    }
                }
            }
            // synthesis
            let _ = inv.process_with_scratch(&mut self.spec[c][..nb], &mut self.frame[..m], &mut self.scratch_i);
            // sqrt-Hann x sqrt-Hann over `overlap` windows sums to overlap/2; the inverse FFT scales by m
            let norm = 2.0 / (n / hop) as f32 / m as f32;
            let acc = &mut self.acc[c];
            for i in 0..n {
                acc[i] += self.frame[i] * self.win[i] * norm;
            }
            self.outq[c][..hop].copy_from_slice(&acc[..hop]);
            acc.copy_within(hop..n, 0);
            acc[n - hop..n].iter_mut().for_each(|v| *v = 0.0);
            self.inbuf[c].copy_within(hop..n, 0);
            self.scbuf[c].copy_within(hop..n, 0);
        }
        self.m_max_red = max_red;
        self.m_frames += 1;

        // ---- display data (input, output: real calibrated levels; reduction: really applied)
        if disp_now {
            let nbd = 2 * n + 1;
            let ratio = m as f32 / (4 * n) as f32;
            let cal_d = cal; // same window, zero padding does not change the level
            let dbp = |v: f32| 10.0 * (v + 1e-14).log10() + cal_d;
            for (i, &(a, b, kf)) in self.disp_bins.iter().enumerate() {
                let (vin, vout);
                if b - a <= 2 {
                    let k0 = (kf.floor() as usize).clamp(1, nbd - 2);
                    let t = (kf - k0 as f32).clamp(0.0, 1.0);
                    vin = dbp(self.dpow_in[k0]) * (1.0 - t) + dbp(self.dpow_in[k0 + 1]) * t;
                    vout = dbp(self.dpow_out[k0]) * (1.0 - t) + dbp(self.dpow_out[k0 + 1]) * t;
                } else {
                    let (mut p1, mut p2) = (0.0f32, 0.0f32);
                    for k in a..b.min(nbd) {
                        p1 = p1.max(self.dpow_in[k]);
                        p2 = p2.max(self.dpow_out[k]);
                    }
                    vin = dbp(p1);
                    vout = dbp(p2);
                }
                self.d_in[i] = vin;
                self.d_out[i] = vout;
                // the reduction at the processing resolution: max over the bins this point covers
                let ka = a as f32 * ratio;
                let kb = b as f32 * ratio;
                let k0 = (ka.floor() as usize).clamp(0, nb - 2);
                let k1 = (kb.ceil() as usize).clamp(k0 + 1, nb - 1);
                let red = if k1 - k0 <= 1 {
                    let kc = kf * ratio;
                    let t = (kc - k0 as f32).clamp(0.0, 1.0);
                    self.appl[k0] + (self.appl[k0 + 1] - self.appl[k0]) * t
                } else {
                    self.appl[k0..=k1].iter().fold(0.0f32, |m, v| m.max(*v))
                };
                self.d_red[i] = red;
            }
        }
    }
}
