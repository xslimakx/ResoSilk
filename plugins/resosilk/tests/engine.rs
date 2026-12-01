//! The engine on test signals: transparent at zero depth (exact delay), resonances are cut while
//! the rest of the spectrum stays, hard mode is level dependent, delta is exactly what is taken
//! away, the side chain drives the detection, balance / link / M-S route the processing, band
//! listen and the cuts limit where it acts, and nothing blows up.
use resosilk::engine::{BandKind, Engine, Mode, Resolution, Settings, StereoMode, Window};

const FS: f64 = 48000.0;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 8388608.0 - 1.0
    }
}

/// pinkish noise (one-pole tilted white) plus optional sines (freq, amplitude)
fn signal(len: usize, seed: u32, sines: &[(f32, f32)], noise: f32) -> Vec<f32> {
    let mut r = Rng(seed);
    let mut lp = 0.0f32;
    (0..len)
        .map(|i| {
            let t = i as f32 / FS as f32;
            let w = r.next();
            lp += 0.05 * (w - lp);
            let mut v = noise * (0.6 * lp * 4.0 + 0.4 * w);
            for &(f, a) in sines {
                v += a * (std::f32::consts::TAU * f * t).sin();
            }
            v
        })
        .collect()
}

fn run(s: &Settings, l: &[f32], r: &[f32], sc: Option<(&[f32], &[f32])>) -> (Vec<f32>, Vec<f32>, usize) {
    let mut e = Engine::new(FS);
    e.set(s);
    e.reset();
    let lat = e.latency();
    let mut ol = Vec::with_capacity(l.len());
    let mut or = Vec::with_capacity(l.len());
    for i in 0..l.len() {
        let scv = sc.map(|(a, b)| [a[i], b[i]]).unwrap_or([0.0; 2]);
        let y = e.process([l[i], r[i]], scv);
        ol.push(y[0]);
        or.push(y[1]);
    }
    (ol, or, lat)
}

/// amplitude of a sine at `f` in `x[a..b]` (correlation)
fn tone(x: &[f32], f: f32, a: usize, b: usize) -> f32 {
    let (mut c, mut s) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate().take(b).skip(a) {
        let ph = std::f64::consts::TAU * f as f64 * i as f64 / FS;
        c += *v as f64 * ph.cos();
        s += *v as f64 * ph.sin();
    }
    (2.0 * (c * c + s * s).sqrt() / (b - a) as f64) as f32
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * (x + 1e-12).log10()
}

#[test]
fn zero_depth_is_an_exact_delay() {
    for res in [Resolution::Eco, Resolution::High, Resolution::Ultra] {
        for os in [1, 2, 4] {
            let s = Settings { depth: 0.0, resolution: res, oversample: os, ..Settings::default() };
            let x = signal(30000, 7, &[(440.0, 0.3)], 0.2);
            let (y, _, lat) = run(&s, &x, &x, None);
            let mut err = 0.0f32;
            for i in (lat + 4096)..x.len() {
                err = err.max((y[i] - x[i - lat]).abs());
            }
            assert!(err < 1e-4, "{res:?} {os}x: max error {err}");
        }
    }
}

#[test]
fn latency_follows_the_window() {
    for (w, n) in [(Window::Short, 1024), (Window::Normal, 2048), (Window::Long, 4096)] {
        let mut e = Engine::new(FS);
        e.set(&Settings { window: w, ..Settings::default() });
        assert_eq!(e.latency(), n);
        // and the delay is exact at zero depth
        let x = signal(20000, 3, &[], 0.3);
        let (y, _, lat) = run(&Settings { window: w, depth: 0.0, ..Settings::default() }, &x, &x, None);
        assert_eq!(lat, n);
        let err = (lat + n..x.len()).map(|i| (y[i] - x[i - lat]).abs()).fold(0.0f32, f32::max);
        assert!(err < 1e-4, "{w:?}: {err}");
    }
}

#[test]
fn resonance_is_cut_and_the_rest_stays() {
    let len = 96000;
    let x = signal(len, 11, &[(2500.0, 0.25)], 0.25);
    let s = Settings { depth: 12.0, ..Settings::default() };
    let (y, _, lat) = run(&s, &x, &x, None);
    let a = 48000;
    let tin = tone(&x, 2500.0, a - lat, len - lat);
    let tout = tone(&y, 2500.0, a, len);
    let cut = db(tin) - db(tout);
    assert!(cut > 6.0, "resonance cut only {cut:.2} dB");
    // the noise far from the resonance (a low-passed slice) keeps its level
    let lowpass = |v: &[f32]| {
        let mut lp = 0.0f32;
        let mut lp2 = 0.0f32;
        v.iter()
            .map(|s| {
                lp += 0.03 * (s - lp);
                lp2 += 0.03 * (lp - lp2);
                lp2
            })
            .collect::<Vec<f32>>()
    };
    let li = lowpass(&x[a - lat..len - lat]);
    let lo = lowpass(&y[a..len]);
    let diff = (db(rms(&li)) - db(rms(&lo))).abs();
    assert!(diff < 1.5, "the lows changed by {diff:.2} dB");
}

#[test]
fn more_depth_cuts_more_and_selectivity_cuts_less() {
    let len = 72000;
    let x = signal(len, 5, &[(1800.0, 0.2)], 0.25);
    let cut = |s: Settings| {
        let (y, _, lat) = run(&s, &x, &x, None);
        db(tone(&x, 1800.0, 36000 - lat, len - lat)) - db(tone(&y, 1800.0, 36000, len))
    };
    let d3 = cut(Settings { depth: 3.0, ..Settings::default() });
    let d10 = cut(Settings { depth: 10.0, ..Settings::default() });
    let d20 = cut(Settings { depth: 20.0, ..Settings::default() });
    assert!(d3 < d10 && d10 < d20, "depth: {d3:.1} {d10:.1} {d20:.1}");
    let s_lo = cut(Settings { depth: 10.0, selectivity: 1.0, ..Settings::default() });
    let s_hi = cut(Settings { depth: 10.0, selectivity: 9.5, ..Settings::default() });
    assert!(s_hi < s_lo, "selectivity: {s_lo:.1} vs {s_hi:.1}");
    let hard = cut(Settings { depth: 10.0, mode: Mode::Hard, ..Settings::default() });
    assert!(hard > d10, "hard {hard:.1} should cut more than soft {d10:.1}");
}

#[test]
fn hard_mode_depends_on_level_soft_much_less() {
    let len = 72000;
    let cut_at = |mode: Mode, gain: f32| {
        let x: Vec<f32> = signal(len, 9, &[(3000.0, 0.2)], 0.25).iter().map(|v| v * gain).collect();
        let s = Settings { depth: 8.0, mode, ..Settings::default() };
        let (y, _, lat) = run(&s, &x, &x, None);
        db(tone(&x, 3000.0, 36000 - lat, len - lat)) - db(tone(&y, 3000.0, 36000, len))
    };
    let soft = (cut_at(Mode::Soft, 1.0) - cut_at(Mode::Soft, 0.03)).abs();
    let hard = cut_at(Mode::Hard, 1.0) - cut_at(Mode::Hard, 0.03);
    assert!(soft < 1.0, "soft changes with level by {soft:.2} dB");
    assert!(hard > 3.0, "hard should cut loud material more, got {hard:.2} dB");
}

#[test]
fn delta_is_what_is_taken_away() {
    let x = signal(40000, 21, &[(1000.0, 0.3)], 0.2);
    let s = Settings { depth: 10.0, ..Settings::default() };
    let (wet, _, lat) = run(&s, &x, &x, None);
    let (delta, _, _) = run(&Settings { delta: true, ..s.clone() }, &x, &x, None);
    let err = (lat + 4096..x.len()).map(|i| (wet[i] + delta[i] - x[i - lat]).abs()).fold(0.0f32, f32::max);
    assert!(err < 1e-4, "wet + delta != dry: {err}");
    // mix 0 = the dry signal, bypass = the dry signal
    for s2 in [Settings { mix: 0.0, ..s.clone() }, Settings { bypass: true, ..s.clone() }] {
        let (y, _, _) = run(&s2, &x, &x, None);
        let err = (lat + 4096..x.len()).map(|i| (y[i] - x[i - lat]).abs()).fold(0.0f32, f32::max);
        assert!(err < 1e-5, "{err}");
    }
}

#[test]
fn sidechain_drives_the_detection() {
    let len = 72000;
    let x = signal(len, 31, &[(1500.0, 0.05)], 0.25);
    let key = signal(len, 32, &[(1500.0, 0.5)], 0.05);
    let s = Settings { depth: 12.0, sidechain: true, ..Settings::default() };
    let (y, _, lat) = run(&s, &x, &x, Some((&key, &key)));
    let (y0, _, _) = run(&Settings { sidechain: false, ..s.clone() }, &x, &x, Some((&key, &key)));
    let a = 36000;
    let with_sc = db(tone(&x, 1500.0, a - lat, len - lat)) - db(tone(&y, 1500.0, a, len));
    let without = db(tone(&x, 1500.0, a - lat, len - lat)) - db(tone(&y0, 1500.0, a, len));
    assert!(with_sc > without + 4.0, "side chain cut {with_sc:.1} vs own {without:.1}");
}

#[test]
fn balance_link_and_mid_side() {
    let len = 60000;
    let l = signal(len, 41, &[(2000.0, 0.25)], 0.25);
    let r = signal(len, 42, &[(2000.0, 0.25)], 0.25);
    let a = 30000;
    let cut = |x: &[f32], y: &[f32], lat: usize| db(tone(x, 2000.0, a - lat, len - lat)) - db(tone(y, 2000.0, a, len));
    // balance fully left: the right channel is untouched
    let s = Settings { depth: 12.0, balance: -1.0, ..Settings::default() };
    let (yl, yr, lat) = run(&s, &l, &r, None);
    assert!(cut(&l, &yl, lat) > 5.0);
    let err = (lat + 4096..len).map(|i| (yr[i] - r[i - lat]).abs()).fold(0.0f32, f32::max);
    assert!(err < 1e-4, "right touched: {err}");
    // unlinked: a resonance only on the left is not cut on the right
    let r_clean = signal(len, 42, &[], 0.25);
    let s = Settings { depth: 12.0, link: 0.0, ..Settings::default() };
    let (_, yr, lat) = run(&s, &l, &r_clean, None);
    let lo = (db(rms(&r_clean[a - lat..len - lat])) - db(rms(&yr[a..len]))).abs();
    assert!(lo < 1.0, "unlinked right changed by {lo:.2} dB");
    // M/S with balance to Mid only: the side signal stays
    let s = Settings { depth: 12.0, stereo: StereoMode::MidSide, balance: -1.0, ..Settings::default() };
    let (yl, yr, lat) = run(&s, &l, &r, None);
    let err = (lat + 4096..len).map(|i| ((yl[i] - yr[i]) - (l[i - lat] - r[i - lat])).abs()).fold(0.0f32, f32::max);
    assert!(err < 1e-4, "side changed: {err}");
}

#[test]
fn cuts_and_bands_steer_the_processing() {
    let len = 60000;
    let x = signal(len, 51, &[(2000.0, 0.25)], 0.25);
    let a = 30000;
    let cut = |s: Settings| {
        let (y, _, lat) = run(&s, &x, &x, None);
        db(tone(&x, 2000.0, a - lat, len - lat)) - db(tone(&y, 2000.0, a, len))
    };
    let base = Settings { depth: 10.0, ..Settings::default() };
    let normal = cut(base.clone());
    let mut hc = base.clone();
    hc.high_cut.on = true;
    hc.high_cut.freq = 500.0;
    hc.high_cut.slope = 48.0;
    assert!(cut(hc) < 0.5, "a high cut at 500 Hz must leave 2 kHz alone");
    let mut rej = base.clone();
    rej.bands[2] = resosilk::engine::Band { on: true, kind: BandKind::BandReject, freq: 2000.0, sens: 0.0, q: 1.0, balance: 0.0 };
    assert!(cut(rej) < 1.0, "band reject at 2 kHz must leave it alone");
    let mut more = base.clone();
    more.bands[2] = resosilk::engine::Band { on: true, kind: BandKind::Peak, freq: 2000.0, sens: 10.0, q: 1.0, balance: 0.0 };
    let m = cut(more);
    assert!(m > normal + 2.0, "+10 dB sensitivity: {m:.1} vs {normal:.1}");
    // band listen: only what the band takes away
    let mut bl = base.clone();
    bl.bands[2] = resosilk::engine::Band { on: true, kind: BandKind::Peak, freq: 300.0, sens: 0.0, q: 2.0, balance: 0.0 };
    bl.band_listen = Some(3);
    let (y, _, _) = run(&bl, &x, &x, None);
    assert!(tone(&y, 2000.0, a, len) < 0.01, "band listen at 300 Hz must not contain the 2 kHz cut");
}

#[test]
fn stays_finite() {
    let mut e = Engine::new(FS);
    for s in [Settings { depth: 20.0, sharpness: 10.0, selectivity: 0.0, mode: Mode::Hard, resolution: Resolution::Ultra, oversample: 4, ..Settings::default() }, Settings::default()] {
        e.set(&s);
        for i in 0..40000 {
            let v = if i < 10000 { 0.0 } else if i < 20000 { 8.0 * ((i as f32) * 0.3).sin() } else { 1e-30 };
            let y = e.process([v, -v], [0.0; 2]);
            assert!(y[0].is_finite() && y[1].is_finite());
        }
    }
    // other sample rates
    for fs in [44100.0, 96000.0, 192000.0] {
        let mut e = Engine::new(fs);
        e.set(&Settings::default());
        for i in 0..20000 {
            let y = e.process([((i as f32) * 0.01).sin(); 2], [0.0; 2]);
            assert!(y[0].is_finite());
        }
    }
}

#[test]
#[ignore]
fn bench() {
    for (res, os) in [(Resolution::Eco, 1), (Resolution::High, 1), (Resolution::High, 2), (Resolution::Ultra, 4)] {
        let mut e = Engine::new(FS);
        e.set(&Settings { resolution: res, oversample: os, ..Settings::default() });
        let x = signal(48000, 1, &[(1000.0, 0.2)], 0.3);
        let t = std::time::Instant::now();
        for v in &x {
            std::hint::black_box(e.process([*v, *v], [0.0; 2]));
        }
        eprintln!("BENCH {res:?} {os}x: {:.1}% of one core (1 s stereo)", t.elapsed().as_secs_f64() * 100.0);
    }
}

/// What the graph shows is what happens to the audio: the reduction drawn at a resonance's
/// frequency matches the measured drop of that tone (with mix too), and the "max" readout is
/// not more than the deepest real cut.
#[test]
fn display_shows_the_real_reduction() {
    use resosilk::engine::{DISP, DISP_HI, DISP_LO};
    let len = 96000;
    let f = 2500.0;
    for (mix, sharp) in [(1.0, 4.0), (0.5, 4.0), (1.0, 9.0)] {
        let x = signal(len, 11, &[(f, 0.25)], 0.25);
        let s = Settings { depth: 12.0, mix, sharpness: sharp, ..Settings::default() };
        let mut e = Engine::new(FS);
        e.set(&s);
        e.reset();
        let lat = e.latency();
        let mut y = Vec::with_capacity(len);
        let mut shown = Vec::new();
        let mut maxr = Vec::new();
        let di = ((f / DISP_LO).ln() / (DISP_HI / DISP_LO).ln() * (DISP - 1) as f32).round() as usize;
        let mut last = 0;
        for i in 0..len {
            y.push(e.process([x[i], x[i]], [0.0; 2])[0]);
            if i >= 48000 && e.m_frames != last {
                last = e.m_frames;
                shown.push(e.d_red[di]);
                maxr.push(e.m_max_red);
            }
        }
        let measured = db(tone(&x, f, 48000 - lat, len - lat)) - db(tone(&y, f, 48000, len));
        let avg = shown.iter().sum::<f32>() / shown.len() as f32;
        let avg_max = maxr.iter().sum::<f32>() / maxr.len() as f32;
        eprintln!("DISPLAY mix {mix} sharp {sharp}: measured {measured:.2} dB, graph {avg:.2} dB, max readout {avg_max:.2} dB");
        assert!((avg - measured).abs() < 1.0, "mix {mix} sharp {sharp}: graph {avg:.2} dB vs real {measured:.2} dB");
        assert!(avg_max >= measured - 1.0 && avg_max < measured + 3.0, "max readout {avg_max:.2} vs real {measured:.2}");
    }
}

/// The spectrum is calibrated: a sine reads its own level (dBFS) at its own frequency.
#[test]
fn spectrum_shows_real_level_and_frequency() {
    use resosilk::engine::{DISP, DISP_HI, DISP_LO};
    for (f, amp) in [(60.0f32, 0.5f32), (440.0, 0.25), (1000.0, 1.0), (7000.0, 0.1), (15000.0, 0.05)] {
        let x: Vec<f32> = (0..30000).map(|i| amp * (std::f32::consts::TAU * f * i as f32 / FS as f32).sin()).collect();
        let mut e = Engine::new(FS);
        e.set(&Settings { depth: 0.0, ..Settings::default() });
        for v in &x {
            e.process([*v, *v], [0.0; 2]);
        }
        let (imax, vmax) = e.d_in.iter().enumerate().fold((0, -999.0f32), |m, (i, v)| if *v > m.1 { (i, *v) } else { m });
        let fshown = DISP_LO * ((DISP_HI / DISP_LO).ln() * imax as f32 / (DISP - 1) as f32).exp();
        let cents = 1200.0 * (fshown / f).log2();
        eprintln!("SPECTRUM {f} Hz {:.1} dBFS: shown {fshown:.1} Hz ({cents:+.0} cents), {vmax:.2} dB", 20.0 * amp.log10());
        assert!((vmax - 20.0 * amp.log10()).abs() < 1.0, "{f} Hz level {vmax:.2}");
        assert!(cents.abs() < 40.0, "{f} Hz shown at {fshown:.1}");
    }
}

/// Soft mode lets transients through: the attack of a ringing drum hit (broadband burst plus
/// a resonant ring) is cut less than its ring; hard mode cuts the attack much like the ring.
#[test]
fn soft_mode_keeps_transients() {
    let len = 120000;
    let f = 2500.0f32;
    let bed = signal(len, 61, &[], 0.03);
    let mut r = Rng(5);
    let x: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / FS as f32;
            let th = t % 0.5;
            let hit = if t > 0.5 { (-th / 0.01).exp() * r.next() * 0.9 + (-th / 0.15).exp() * 0.5 * (std::f32::consts::TAU * f * th).sin() } else { 0.0 };
            bed[i] + hit
        })
        .collect();
    // the attack: energy of the first 10 ms of each hit; the ring: the tone 40..100 ms later
    let measure = |mode: Mode| {
        let s = Settings { depth: 10.0, attack_ms: 0.5, release_ms: 80.0, mode, ..Settings::default() };
        let (y, _, lat) = run(&s, &x, &x, None);
        let (mut att, mut ring, mut n) = (0.0f32, 0.0f32, 0);
        let mut start = 24000;
        while start + 4800 < len {
            // (minus what the quiet bed just before is already cut by)
            let bg = db(rms(&x[start - 2400..start - 480])) - db(rms(&y[start - 2400 + lat..start - 480 + lat]));
            att += db(rms(&x[start..start + 480])) - db(rms(&y[start + lat..start + lat + 480])) - bg;
            ring += db(tone(&x, f, start + 1920, start + 4800)) - db(tone(&y, f, start + 1920 + lat, start + 4800 + lat));
            n += 1;
            start += 24000;
        }
        (att / n as f32, ring / n as f32)
    };
    let (sa, sr) = measure(Mode::Soft);
    let (ha, hr) = measure(Mode::Hard);
    eprintln!("TRANSIENT (attack = extra cut over the bed) soft: attack {sa:.2} dB, ring -{sr:.1} dB | hard: attack {ha:.2} dB, ring -{hr:.1} dB");
    assert!(sa < 1.0, "soft must leave the attack: -{sa:.2} dB");
    assert!(sr > 6.0, "soft must still cut the ring: -{sr:.1} dB");
    assert!(ha > sa + 1.0, "hard cuts into the attack more than soft");
}

#[test]
fn band_listen_dry_plays_the_band_region() {
    let len = 48000;
    let x = signal(len, 71, &[(300.0, 0.3), (5000.0, 0.3)], 0.1);
    let mut s = Settings { depth: 0.0, ..Settings::default() };
    s.bands[1] = resosilk::engine::Band { on: true, kind: BandKind::Peak, freq: 300.0, sens: 0.0, q: 2.0, balance: 0.0 };
    s.band_listen = Some(2);
    s.listen_dry = true;
    let (y, _, lat) = run(&s, &x, &x, None);
    let a = 24000;
    let low = db(tone(&y, 300.0, a, len)) - db(tone(&x, 300.0, a - lat, len - lat));
    let high = db(tone(&y, 5000.0, a, len)) - db(tone(&x, 5000.0, a - lat, len - lat));
    assert!(low.abs() < 1.0, "band centre should pass: {low:.1}");
    assert!(high < -30.0, "outside the band should be gone: {high:.1}");
}
