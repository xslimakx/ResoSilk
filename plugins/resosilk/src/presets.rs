//! Presets (factory and user), A/B snapshots and undo / redo: all of them are lists of
//! (parameter id, normalized value) taken from and applied to the plugin's parameter map.

use crate::params::{SilkParams, QUALITY_IDS};
use nih_plug::prelude::*;
use std::path::PathBuf;

pub type Snap = Vec<(String, f32)>;

pub fn snapshot(p: &SilkParams) -> Snap {
    p.param_map().into_iter().map(|(id, ptr, _)| (id, unsafe { ptr.unmodulated_normalized_value() })).collect()
}

/// set every parameter of `snap` through the host (one undoable gesture per parameter)
pub fn apply(setter: &ParamSetter, p: &SilkParams, snap: &Snap, keep_quality: bool) {
    let map = p.param_map();
    for (id, v) in snap {
        if keep_quality && QUALITY_IDS.contains(&id.as_str()) {
            continue;
        }
        if let Some((_, ptr, _)) = map.iter().find(|(i, _, _)| i == id) {
            let cur = unsafe { ptr.unmodulated_normalized_value() };
            if (cur - v).abs() > 1e-7 {
                unsafe {
                    setter.raw_context.raw_begin_set_parameter(*ptr);
                    setter.raw_context.raw_set_parameter_normalized(*ptr, *v);
                    setter.raw_context.raw_end_set_parameter(*ptr);
                }
            }
        }
    }
}

pub struct Factory {
    pub name: &'static str,
    pub tag: &'static str,
    /// (id, plain value) over the defaults
    pub values: &'static [(&'static str, f32)],
}

/// enum values are given by index (as plain values)
pub const FACTORY: &[Factory] = &[
    Factory { name: "Default", tag: "general", values: &[] },
    Factory { name: "Vocal - Gentle Smooth", tag: "vocal", values: &[("depth", 6.0), ("sharp", 4.5), ("select", 4.0), ("attack", 3.0), ("release", 60.0), ("sens_1", -6.0), ("freq_1", 220.0), ("sens_3", 3.0), ("freq_3", 3200.0)] },
    Factory { name: "Vocal - Harsh Upper Mids", tag: "vocal", values: &[("depth", 8.0), ("sharp", 5.5), ("select", 4.5), ("attack", 2.0), ("release", 45.0), ("lc_freq", 900.0), ("lc_slope", 2.0), ("sens_3", 5.0), ("freq_3", 3000.0), ("q_3", 0.8)] },
    Factory { name: "Vocal - De-ess", tag: "vocal", values: &[("mode", 1.0), ("depth", 7.0), ("sharp", 6.0), ("select", 5.0), ("attack", 1.0), ("release", 30.0), ("lc_freq", 4000.0), ("lc_slope", 2.0)] },
    Factory { name: "Vocal - Whistle & Lisp", tag: "vocal", values: &[("depth", 8.0), ("sharp", 7.5), ("select", 7.5), ("attack", 0.5), ("release", 25.0), ("lc_freq", 4500.0), ("lc_slope", 3.0)] },
    Factory { name: "Acoustic Guitar - Boom", tag: "guitar", values: &[("depth", 7.0), ("sharp", 3.5), ("select", 3.0), ("attack", 8.0), ("release", 90.0), ("sens_1", 6.0), ("freq_1", 280.0), ("sens_4", -12.0), ("freq_4", 3000.0)] },
    Factory { name: "Electric Guitar - Fizz", tag: "guitar", values: &[("depth", 6.0), ("sharp", 6.0), ("select", 5.0), ("attack", 4.0), ("release", 60.0), ("lc_freq", 2000.0), ("lc_slope", 2.0)] },
    Factory { name: "Drums - Overhead Ring", tag: "drums", values: &[("depth", 8.0), ("sharp", 8.0), ("select", 6.0), ("attack", 8.0), ("release", 120.0), ("lc_freq", 250.0)] },
    Factory { name: "Drums - Snare Ring", tag: "drums", values: &[("mode", 1.0), ("depth", 6.0), ("sharp", 8.5), ("select", 6.5), ("attack", 6.0), ("release", 150.0), ("lc_freq", 150.0), ("hc_on", 1.0), ("hc_freq", 6000.0)] },
    Factory { name: "Bass - Even Notes", tag: "bass", values: &[("depth", 7.0), ("sharp", 3.0), ("select", 3.0), ("attack", 10.0), ("release", 150.0), ("lc_freq", 30.0), ("hc_on", 1.0), ("hc_freq", 1500.0), ("win", 2.0)] },
    Factory { name: "Strings - Bow Edge", tag: "strings", values: &[("depth", 6.0), ("sharp", 5.0), ("select", 4.0), ("attack", 5.0), ("release", 80.0), ("lc_freq", 1200.0), ("lc_slope", 1.0)] },
    Factory { name: "Piano - Hard Notes", tag: "keys", values: &[("depth", 5.0), ("sharp", 5.5), ("select", 5.0), ("attack", 6.0), ("release", 120.0), ("lc_freq", 300.0)] },
    Factory { name: "Mix Bus - Smooth", tag: "mix", values: &[("depth", 3.0), ("sharp", 3.0), ("select", 3.0), ("attack", 10.0), ("release", 100.0), ("lc_freq", 60.0)] },
    Factory { name: "Master - Air Polish", tag: "mix", values: &[("depth", 3.0), ("sharp", 4.0), ("select", 4.0), ("attack", 5.0), ("release", 80.0), ("lc_freq", 2500.0), ("lc_slope", 1.0), ("mix", 0.8)] },
    Factory { name: "Tonal Balancer - Slow", tag: "mix", values: &[("depth", 4.0), ("sharp", 2.0), ("select", 1.5), ("attack", 60.0), ("release", 400.0), ("lc_freq", 30.0)] },
    Factory { name: "M/S - Harsh Sides", tag: "mix", values: &[("stmode", 1.0), ("balance", 1.0), ("depth", 6.0), ("sharp", 5.0), ("select", 4.5), ("lc_freq", 1000.0)] },
    Factory { name: "Hard - Surgical", tag: "fix", values: &[("mode", 1.0), ("depth", 8.0), ("sharp", 9.0), ("select", 6.5), ("attack", 2.0), ("release", 40.0)] },
    Factory { name: "Room - Boxy Recording", tag: "fix", values: &[("depth", 7.0), ("sharp", 6.5), ("select", 5.0), ("attack", 10.0), ("release", 200.0), ("hc_on", 1.0), ("hc_freq", 1200.0), ("lc_freq", 120.0)] },
];

/// the factory preset as a full snapshot (defaults + its values)
pub fn factory_snap(p: &SilkParams, f: &Factory) -> Snap {
    p.param_map()
        .into_iter()
        .map(|(id, ptr, _)| {
            let v = match f.values.iter().find(|(i, _)| *i == id) {
                Some((_, plain)) => unsafe { ptr.preview_normalized(*plain) },
                None => unsafe { ptr.default_normalized_value() },
            };
            (id, v)
        })
        .collect()
}

pub fn user_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join("Documents").join("ResoSilk").join("Presets")
}

pub fn user_list() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(user_dir())
        .map(|d| d.filter_map(|e| e.ok()).filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".json")).map(String::from)).collect())
        .unwrap_or_default();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

pub fn user_save(name: &str, snap: &Snap) -> std::io::Result<()> {
    let clean: String = name.chars().filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        return Err(std::io::Error::other("empty name"));
    }
    std::fs::create_dir_all(user_dir())?;
    let json = serde_json::to_string_pretty(snap).map_err(std::io::Error::other)?;
    std::fs::write(user_dir().join(format!("{clean}.json")), json)
}

pub fn user_load(name: &str) -> Option<Snap> {
    let s = std::fs::read_to_string(user_dir().join(format!("{name}.json"))).ok()?;
    serde_json::from_str(&s).ok()
}

pub fn user_delete(name: &str) {
    let _ = std::fs::remove_file(user_dir().join(format!("{name}.json")));
}
