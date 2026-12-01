use crate::engine::{self, Band, BandKind, Cut, Mode, Resolution, Settings, StereoMode, Window};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock};

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum PMode {
    #[name = "Soft"]
    Soft,
    #[name = "Hard"]
    Hard,
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum PStereo {
    #[name = "L/R"]
    LeftRight,
    #[name = "M/S"]
    MidSide,
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum PRes {
    #[name = "Eco"]
    Eco,
    #[name = "High"]
    High,
    #[name = "Ultra"]
    Ultra,
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum POs {
    #[name = "1x"]
    X1,
    #[name = "2x"]
    X2,
    #[name = "4x"]
    X4,
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum PWin {
    #[name = "Short"]
    Short,
    #[name = "Normal"]
    Normal,
    #[name = "Long"]
    Long,
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum POffline {
    #[name = "Same as real-time"]
    Same,
    #[name = "Eco 1x"]
    Eco,
    #[name = "High 2x"]
    High,
    #[name = "Ultra 4x"]
    Ultra,
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum PSlope {
    #[name = "6 dB/oct"]
    S6,
    #[name = "12 dB/oct"]
    S12,
    #[name = "24 dB/oct"]
    S24,
    #[name = "48 dB/oct"]
    S48,
}

impl PSlope {
    pub fn db(self) -> f32 {
        match self {
            PSlope::S6 => 6.0,
            PSlope::S12 => 12.0,
            PSlope::S24 => 24.0,
            PSlope::S48 => 48.0,
        }
    }
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum PKind {
    #[name = "Peak"]
    Peak,
    #[name = "Low Shelf"]
    LowShelf,
    #[name = "High Shelf"]
    HighShelf,
    #[name = "Band Shelf"]
    BandShelf,
    #[name = "Band Reject"]
    BandReject,
    #[name = "Tilt"]
    Tilt,
}

impl PKind {
    pub const ALL: [PKind; 6] = [PKind::Peak, PKind::LowShelf, PKind::HighShelf, PKind::BandShelf, PKind::BandReject, PKind::Tilt];
    pub fn engine(self) -> BandKind {
        match self {
            PKind::Peak => BandKind::Peak,
            PKind::LowShelf => BandKind::LowShelf,
            PKind::HighShelf => BandKind::HighShelf,
            PKind::BandShelf => BandKind::BandShelf,
            PKind::BandReject => BandKind::BandReject,
            PKind::Tilt => BandKind::Tilt,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            PKind::Peak => "Peak",
            PKind::LowShelf => "Low shelf",
            PKind::HighShelf => "High shelf",
            PKind::BandShelf => "Band shelf",
            PKind::BandReject => "Band reject",
            PKind::Tilt => "Tilt",
        }
    }
}

pub fn hz_fmt() -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(|v| if v >= 1000.0 { format!("{:.2} kHz", v / 1000.0) } else { format!("{v:.0} Hz") })
}
/// accepts "6300", "6k3", "6,3k", "6.3 kHz", "120 Hz"
pub fn hz_parse() -> Arc<dyn Fn(&str) -> Option<f32> + Send + Sync> {
    Arc::new(|s| parse_hz(s))
}
pub fn parse_hz(s: &str) -> Option<f32> {
    let t = s.trim().to_lowercase().replace(',', ".").replace(' ', "");
    let t = t.trim_end_matches("hz");
    if let Some(i) = t.find('k') {
        let (a, b) = t.split_at(i);
        let b = &b[1..];
        let whole: f32 = if a.is_empty() { 0.0 } else { a.parse().ok()? };
        if b.is_empty() {
            return Some(whole * 1000.0);
        }
        // "6k3" = 6.3 kHz
        let frac: f32 = format!("0.{b}").parse().ok()?;
        return Some((whole + frac) * 1000.0);
    }
    t.parse().ok()
}
fn db_fmt() -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(|v| format!("{:+.1} dB", if v.abs() < 0.05 { 0.0 } else { v }))
}
fn db_parse() -> Arc<dyn Fn(&str) -> Option<f32> + Send + Sync> {
    Arc::new(|s| s.trim().trim_end_matches("dB").trim().parse().ok())
}
fn num_fmt() -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(|v| format!("{v:.1}"))
}
fn ms_fmt() -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(|v| if v < 10.0 { format!("{v:.1} ms") } else { format!("{v:.0} ms") })
}
fn ms_parse() -> Arc<dyn Fn(&str) -> Option<f32> + Send + Sync> {
    Arc::new(|s| s.trim().trim_end_matches("ms").trim().parse().ok())
}
fn pct_fmt() -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(|v| format!("{:.0}%", v * 100.0))
}
fn pct_parse() -> Arc<dyn Fn(&str) -> Option<f32> + Send + Sync> {
    Arc::new(|s| s.trim().trim_end_matches('%').trim().parse::<f32>().ok().map(|v| v / 100.0))
}
/// balance -1 .. 1 shown as "L 100 / R 0", "C"
fn bal_fmt() -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(|v| {
        if v.abs() < 0.005 {
            "Center".into()
        } else {
            let a = ((1.0 - v).min(1.0) * 100.0).round();
            let b = ((1.0 + v).min(1.0) * 100.0).round();
            format!("{a:.0} / {b:.0}")
        }
    })
}

#[derive(Params)]
pub struct BandParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "type"]
    pub kind: EnumParam<PKind>,
    #[id = "freq"]
    pub freq: FloatParam,
    #[id = "sens"]
    pub sens: FloatParam,
    #[id = "q"]
    pub q: FloatParam,
    #[id = "bal"]
    pub balance: FloatParam,
}

impl BandParams {
    fn new(i: usize, kind: PKind, freq: f32, q: f32) -> Self {
        let n = i + 1;
        Self {
            on: BoolParam::new(format!("Band {n} On"), true),
            kind: EnumParam::new(format!("Band {n} Type"), kind),
            freq: FloatParam::new(format!("Band {n} Freq"), freq, FloatRange::Skewed { min: 20.0, max: 20000.0, factor: FloatRange::skew_factor(-2.2) }).with_value_to_string(hz_fmt()).with_string_to_value(hz_parse()),
            sens: FloatParam::new(format!("Band {n} Sens"), 0.0, FloatRange::Linear { min: -18.0, max: 18.0 }).with_step_size(0.1).with_value_to_string(db_fmt()).with_string_to_value(db_parse()),
            q: FloatParam::new(format!("Band {n} Q"), q, FloatRange::Skewed { min: 0.1, max: 10.0, factor: FloatRange::skew_factor(-1.8) }).with_step_size(0.01).with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
            balance: FloatParam::new(format!("Band {n} Balance"), 0.0, FloatRange::Linear { min: -1.0, max: 1.0 }).with_step_size(0.01).with_value_to_string(bal_fmt()),
        }
    }
    pub fn engine(&self) -> Band {
        Band { on: self.on.value(), kind: self.kind.value().engine(), freq: self.freq.value(), sens: self.sens.value(), q: self.q.value(), balance: self.balance.value() }
    }
}

#[derive(Params)]
pub struct CutParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "freq"]
    pub freq: FloatParam,
    #[id = "slope"]
    pub slope: EnumParam<PSlope>,
}

impl CutParams {
    fn new(name: &str, on: bool, freq: f32) -> Self {
        Self {
            on: BoolParam::new(format!("{name} On"), on),
            freq: FloatParam::new(format!("{name} Freq"), freq, FloatRange::Skewed { min: 20.0, max: 20000.0, factor: FloatRange::skew_factor(-2.2) }).with_value_to_string(hz_fmt()).with_string_to_value(hz_parse()),
            slope: EnumParam::new(format!("{name} Slope"), PSlope::S12),
        }
    }
    pub fn engine(&self) -> Cut {
        Cut { on: self.on.value(), freq: self.freq.value(), slope: self.slope.value().db() }
    }
}

/// per-instance editor state saved with the project
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct UiState {
    /// reduction graph range: 0 = 6 dB, 1 = 12 dB, 2 = 30 dB
    pub range: u8,
    /// 0 = A, 1 = B
    pub ab: u8,
    /// the other slot's parameters (id -> normalized)
    pub other: Option<Vec<(String, f32)>>,
    pub quality_lock: bool,
    pub preset: String,
    /// editor size 0..3
    pub size: u8,
    /// draw the spectrum tilted 4.5 dB/oct (off = true dBFS levels)
    #[serde(default)]
    pub tilt: bool,
    #[serde(default)]
    pub delta_lock: bool,
    #[serde(default)]
    pub hide_bands: bool,
    /// the user default has been applied (or a saved state was loaded)
    #[serde(default)]
    pub initialized: bool,
    /// listen to a band automatically while dragging its node
    #[serde(default)]
    pub auto_listen: bool,
    /// band listen plays the dry signal of the band's region instead of what it removes
    #[serde(default)]
    pub listen_dry: bool,
    #[serde(default)]
    pub no_tooltips: bool,
}

#[derive(Params)]
pub struct SilkParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[persist = "ui"]
    pub ui: Arc<RwLock<UiState>>,

    #[id = "mode"]
    pub mode: EnumParam<PMode>,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "sharp"]
    pub sharpness: FloatParam,
    #[id = "select"]
    pub selectivity: FloatParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "release"]
    pub release: FloatParam,

    #[id = "stmode"]
    pub stereo: EnumParam<PStereo>,
    #[id = "link"]
    pub link: FloatParam,
    #[id = "balance"]
    pub balance: FloatParam,

    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "trim"]
    pub trim: FloatParam,
    /// hidden: only reachable through host automation
    #[id = "intrim"]
    pub input_trim: FloatParam,
    #[id = "delta"]
    pub delta: BoolParam,
    #[id = "bypass"]
    pub bypass: BoolParam,
    #[id = "sc"]
    pub sidechain: BoolParam,

    #[id = "res"]
    pub resolution: EnumParam<PRes>,
    #[id = "os"]
    pub oversample: EnumParam<POs>,
    #[id = "win"]
    pub window: EnumParam<PWin>,
    #[id = "offq"]
    pub offline: EnumParam<POffline>,

    #[nested(id_prefix = "lc", group = "Low Cut")]
    pub low_cut: CutParams,
    #[nested(id_prefix = "hc", group = "High Cut")]
    pub high_cut: CutParams,
    #[nested(array, group = "Band")]
    pub bands: [BandParams; 4],
}

/// bounce quality shared by all instances (-1 = each instance uses its own)
pub static GLOBAL_OFFLINE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

pub const W: u32 = 1060;
pub const H: u32 = 640;
pub const SIZES: [f32; 4] = [0.8, 1.0, 1.25, 1.5];

/// ids of the quality settings (kept on preset load when Quality lock is on)
pub const QUALITY_IDS: [&str; 4] = ["res", "os", "win", "offq"];

impl Default for SilkParams {
    fn default() -> Self {
        let pct = |name: &str, v: f32| FloatParam::new(name, v, FloatRange::Linear { min: 0.0, max: 1.0 }).with_step_size(0.01).with_value_to_string(pct_fmt()).with_string_to_value(pct_parse());
        Self {
            editor_state: EguiState::from_size(W, H),
            ui: Arc::new(RwLock::new(UiState { size: 1, range: 1, ..UiState::default() })),
            mode: EnumParam::new("Mode", PMode::Soft),
            depth: FloatParam::new("Depth", 5.0, FloatRange::Linear { min: 0.0, max: 20.0 }).with_step_size(0.1).with_value_to_string(num_fmt()),
            sharpness: FloatParam::new("Sharpness", 4.0, FloatRange::Linear { min: 0.0, max: 10.0 }).with_step_size(0.1).with_value_to_string(num_fmt()),
            selectivity: FloatParam::new("Selectivity", 3.5, FloatRange::Linear { min: 0.0, max: 10.0 }).with_step_size(0.1).with_value_to_string(num_fmt()),
            attack: FloatParam::new("Attack", 5.0, FloatRange::Skewed { min: 0.5, max: 100.0, factor: FloatRange::skew_factor(-1.8) }).with_step_size(0.1).with_value_to_string(ms_fmt()).with_string_to_value(ms_parse()),
            release: FloatParam::new("Release", 50.0, FloatRange::Skewed { min: 5.0, max: 500.0, factor: FloatRange::skew_factor(-1.6) }).with_step_size(0.1).with_value_to_string(ms_fmt()).with_string_to_value(ms_parse()),
            stereo: EnumParam::new("Stereo Mode", PStereo::LeftRight),
            link: pct("Link", 1.0),
            balance: FloatParam::new("Balance", 0.0, FloatRange::Linear { min: -1.0, max: 1.0 }).with_step_size(0.01).with_value_to_string(bal_fmt()),
            mix: pct("Mix", 1.0),
            trim: FloatParam::new("Trim", 0.0, FloatRange::Linear { min: -12.0, max: 12.0 }).with_step_size(0.1).with_value_to_string(db_fmt()).with_string_to_value(db_parse()),
            input_trim: FloatParam::new("Input Trim", 0.0, FloatRange::Linear { min: -24.0, max: 24.0 }).with_step_size(0.1).with_value_to_string(db_fmt()).with_string_to_value(db_parse()),
            delta: BoolParam::new("Delta", false),
            bypass: BoolParam::new("Bypass", false).make_bypass(),
            sidechain: BoolParam::new("Sidechain", false),
            resolution: EnumParam::new("Resolution", PRes::High),
            oversample: EnumParam::new("Oversample", POs::X1),
            window: EnumParam::new("Window", PWin::Normal),
            offline: EnumParam::new("Offline Quality", POffline::Same),
            low_cut: CutParams::new("Low Cut", true, 40.0),
            high_cut: CutParams::new("High Cut", false, 20000.0),
            bands: [
                BandParams::new(0, PKind::LowShelf, 180.0, 0.7),
                BandParams::new(1, PKind::Peak, 800.0, 1.0),
                BandParams::new(2, PKind::Peak, 3500.0, 1.0),
                BandParams::new(3, PKind::HighShelf, 9000.0, 0.7),
            ],
        }
    }
}

impl SilkParams {
    /// the engine settings; `offline` = host bounce (Offline quality may override)
    pub fn settings(&self, offline: bool) -> Settings {
        let (mut res, mut os) = (
            match self.resolution.value() {
                PRes::Eco => Resolution::Eco,
                PRes::High => Resolution::High,
                PRes::Ultra => Resolution::Ultra,
            },
            match self.oversample.value() {
                POs::X1 => 1,
                POs::X2 => 2,
                POs::X4 => 4,
            },
        );
        if offline {
            // "copy to all instances" sets one bounce quality for every ResoSilk in the session
            let g = GLOBAL_OFFLINE.load(std::sync::atomic::Ordering::Relaxed);
            let q = match g {
                0 => POffline::Same,
                1 => POffline::Eco,
                2 => POffline::High,
                3 => POffline::Ultra,
                _ => self.offline.value(),
            };
            match q {
                POffline::Same => {}
                POffline::Eco => (res, os) = (Resolution::Eco, 1),
                POffline::High => (res, os) = (Resolution::High, 2),
                POffline::Ultra => (res, os) = (Resolution::Ultra, 4),
            }
        }
        Settings {
            mode: if self.mode.value() == PMode::Hard { Mode::Hard } else { Mode::Soft },
            depth: self.depth.value(),
            sharpness: self.sharpness.value(),
            selectivity: self.selectivity.value(),
            attack_ms: self.attack.value(),
            release_ms: self.release.value(),
            stereo: if self.stereo.value() == PStereo::MidSide { StereoMode::MidSide } else { StereoMode::LeftRight },
            link: self.link.value(),
            balance: self.balance.value(),
            mix: self.mix.value(),
            trim_db: self.trim.value(),
            input_db: self.input_trim.value(),
            delta: self.delta.value(),
            bypass: self.bypass.value(),
            sidechain: self.sidechain.value(),
            sc_listen: false,
            band_listen: None,
            listen_dry: false,
            resolution: res,
            oversample: os,
            window: match self.window.value() {
                PWin::Short => Window::Short,
                PWin::Normal => Window::Normal,
                PWin::Long => Window::Long,
            },
            low_cut: self.low_cut.engine(),
            high_cut: self.high_cut.engine(),
            bands: [self.bands[0].engine(), self.bands[1].engine(), self.bands[2].engine(), self.bands[3].engine()],
        }
    }
}

pub use engine::DISP;
