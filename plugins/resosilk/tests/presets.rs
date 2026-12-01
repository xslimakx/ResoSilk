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

#[test]
fn user_presets_with_folders_tags_and_default() {
    use resosilk::presets::*;
    let dir = std::env::temp_dir().join(format!("resosilk-test-{}", std::process::id()));
    std::env::set_var("HOME", &dir);
    std::env::set_var("USERPROFILE", &dir);
    let p = SilkParams::default();
    let snap = factory_snap(&p, &FACTORY[3]);
    assert_eq!(user_save("Vocals/Bright", "vocal, air", &snap).unwrap(), "Vocals/Bright");
    assert_eq!(user_save("Plain", "", &snap).unwrap(), "Plain");
    assert!(user_save("../../evil", "", &snap).is_ok_and(|n| n == "evil"), "no escaping the folder");
    let list = user_list();
    let names: Vec<&str> = list.iter().map(|u| u.name.as_str()).collect();
    assert!(names.contains(&"Vocals/Bright") && names.contains(&"Plain"), "{names:?}");
    assert_eq!(list.iter().find(|u| u.name == "Vocals/Bright").unwrap().tags, vec!["vocal", "air"]);
    assert_eq!(user_load("Vocals/Bright").unwrap(), snap);
    user_delete("Plain");
    assert!(user_load("Plain").is_none());
    save_default(&snap).unwrap();
    assert_eq!(load_default().unwrap(), snap);
    clear_default();
    assert!(load_default().is_none());
    let _ = std::fs::remove_dir_all(dir);
}
