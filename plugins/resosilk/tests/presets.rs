//! Every factory preset names real parameters, every parameter id is unique, and "6k3"-style
//! frequencies parse.
use nih_plug::prelude::Params;
use resosilk::params::{parse_hz, SilkParams};
use resosilk::presets::{factory_snap, FACTORY};

#[test]
fn factory_presets_use_real_ids() {
    let p = SilkParams::default();
    let ids: Vec<String> = p.param_map().into_iter().map(|(id, _, _)| id).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len(), "duplicate ids");
    for f in FACTORY {
        for (id, _) in f.values {
            assert!(ids.iter().any(|i| i == id), "{}: unknown id {id} (have {ids:?})", f.name);
        }
        assert_eq!(factory_snap(&p, f).len(), ids.len());
    }
}

#[test]
fn hz_text() {
    assert_eq!(parse_hz("6300"), Some(6300.0));
    assert!((parse_hz("6k3").unwrap() - 6300.0).abs() < 0.01);
    assert!((parse_hz("6,3k").unwrap() - 6300.0).abs() < 0.01);
    assert!((parse_hz("2.5 kHz").unwrap() - 2500.0).abs() < 0.01);
    assert_eq!(parse_hz("120 Hz"), Some(120.0));
}
