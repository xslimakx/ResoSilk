//! The ResoSilk window: the main controls (mode, depth, sharpness, selectivity) and the speed
//! (attack, release) on the left; the live graph in the middle - the incoming spectrum, the
//! outgoing one and the cuts hanging from the top, with the band editor's sensitivity curve and
//! its nodes on top - and the selected band's controls under it; stereo, output and quality on
//! the right. Presets, A/B, undo / redo and the settings menu sit in the header.
//! An own, dark "silk" face: deep ink, lavender and rose.

use crate::engine::{self, DISP, DISP_HI, DISP_LO};
use crate::params::{PKind, PMode, POffline, POs, PRes, PSlope, PStereo, PWin, SilkParams, H, SIZES, W};
use crate::presets::{self, Snap, FACTORY};
use crate::Shared;
use nih_plug::prelude::*;
use nih_plug_egui::create_egui_editor;
use nih_plug_egui::egui::{self, epaint::PathStroke, Align2, Color32, CornerRadius, FontFamily, FontId, Mesh, Order, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const BG: Color32 = Color32::from_rgb(16, 14, 21);
const PANEL: Color32 = Color32::from_rgb(25, 22, 32);
const PANEL_HI: Color32 = Color32::from_rgb(36, 32, 46);
const EDGE: Color32 = Color32::from_rgb(48, 43, 60);
const TRACK: Color32 = Color32::from_rgb(11, 10, 15);
const TXT: Color32 = Color32::from_rgb(238, 234, 244);
const DIM: Color32 = Color32::from_rgb(140, 132, 158);
const FAINT: Color32 = Color32::from_rgb(78, 72, 94);
/// silk: lavender (controls, sensitivity curve)
const ACC: Color32 = Color32::from_rgb(190, 160, 255);
/// the cuts: rose
const ROSE: Color32 = Color32::from_rgb(255, 122, 172);
const HARD: Color32 = Color32::from_rgb(255, 150, 92);
const MINT: Color32 = Color32::from_rgb(110, 228, 196);
const BAND_COL: [Color32; 6] = [
    Color32::from_rgb(200, 196, 214),
    Color32::from_rgb(255, 138, 120),
    Color32::from_rgb(255, 204, 102),
    Color32::from_rgb(110, 228, 196),
    Color32::from_rgb(112, 182, 255),
    Color32::from_rgb(200, 196, 214),
];
const BAND_NAME: [&str; 6] = ["LOW CUT", "1", "2", "3", "4", "HIGH CUT"];

#[derive(Clone, Copy, PartialEq)]
enum Popup {
    Preset,
    Selection,
    Offline,
    Settings,
    BandType(usize),
    Slope(usize),
    Save,
}

struct Gui {
    sel: usize,
    multi: [bool; 6],
    box_start: Option<Pos2>,
    drag_from: Option<(Pos2, [(f32, f32); 6], Vec<f32>)>,
    browse_orig: Option<(Snap, String)>,
    save_tags: String,
    node_drag: Option<(usize, bool)>,
    alt_listen: bool,
    latched_listen: bool,
    d_in: Vec<f32>,
    d_out: Vec<f32>,
    d_red: Vec<f32>,
    frames: u32,
    undo: [Vec<Snap>; 2],
    redo: [Vec<Snap>; 2],
    last: Option<Snap>,
    popup: Option<(Popup, Pos2)>,
    search: String,
    save_name: String,
    user: Vec<(String, Vec<String>)>,
    edit: Option<(String, String)>,
    peak_red: f32,
    peak_t: f64,
    toast: Option<(String, f64)>,
}

fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

fn theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/Inter-Medium.ttf"))));
    fonts.font_data.insert("semi".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/Inter-SemiBold.ttf"))));
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(fam).or_default().insert(0, "inter".into());
    }
    fonts.families.insert(FontFamily::Name("semi".into()), vec!["semi".into()]);
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = TRACK;
    v.override_text_color = Some(TXT);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_stroke = Stroke::new(1.0_f32, EDGE);
    v.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(18);
    v.widgets.inactive.weak_bg_fill = PANEL_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, EDGE);
    v.selection.bg_fill = ACC.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0_f32, ACC);
    ctx.set_visuals(v);
}

fn begin(setter: &ParamSetter, p: &impl Param) {
    setter.begin_set_parameter(p);
}
fn set_once<P: Param>(setter: &ParamSetter, p: &P, v: P::Plain) {
    setter.begin_set_parameter(p);
    setter.set_parameter(p, v);
    setter.end_set_parameter(p);
}

fn panel(ui: &Ui, r: Rect, title: &str) {
    ui.painter().rect_filled(r, CornerRadius::same(12), PANEL);
    ui.painter().rect_stroke(r, CornerRadius::same(12), Stroke::new(1.0_f32, EDGE), StrokeKind::Inside);
    if !title.is_empty() {
        ui.painter().text(Pos2::new(r.left() + 16.0, r.top() + 18.0), Align2::LEFT_CENTER, title, bold(10.5), DIM);
    }
}

fn caption(ui: &Ui, pos: Pos2, text: &str) {
    ui.painter().text(pos, Align2::CENTER_CENTER, text, bold(10.0), DIM);
}

/// an arc knob: drag up / down (Shift fine), wheel, double-click resets, right-click types a value
#[allow(clippy::too_many_arguments)]
fn knob(ui: &mut Ui, setter: &ParamSetter, p: &FloatParam, c: Pos2, r: f32, id: &str, accent: Color32, bipolar: bool, label: &str, edit: &mut Option<(String, String)>) {
    let rect = Rect::from_center_size(c, Vec2::splat(r * 2.0 + 8.0));
    let resp = ui.interact(rect, egui::Id::new(id), Sense::click_and_drag());
    if resp.drag_started() {
        setter.begin_set_parameter(p);
    }
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.12 } else { 1.0 };
        let d = -resp.drag_delta().y / 240.0 * fine;
        setter.set_parameter_normalized(p, (p.unmodulated_normalized_value() + d).clamp(0.0, 1.0));
    }
    if resp.drag_stopped() {
        setter.end_set_parameter(p);
    }
    if resp.double_clicked() {
        set_norm(setter, p, p.default_normalized_value());
    }
    if resp.secondary_clicked() {
        *edit = Some((id.to_string(), p.normalized_value_to_string(p.unmodulated_normalized_value(), false)));
    }
    if resp.hovered() {
        let sc = ui.input(|i| i.smooth_scroll_delta.y);
        if sc != 0.0 {
            let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
            set_norm(setter, p, (p.unmodulated_normalized_value() + sc / 1500.0 * fine).clamp(0.0, 1.0));
        }
    }
    let norm = p.unmodulated_normalized_value();
    let pa = ui.painter();
    let a0 = std::f32::consts::PI * 0.75;
    let sweep = std::f32::consts::PI * 1.5;
    let arc = |t0: f32, t1: f32, rad: f32| -> Vec<Pos2> {
        let n = (((t1 - t0).abs() * 80.0).ceil() as usize).max(2);
        (0..=n).map(|k| c + Vec2::angled(a0 + (t0 + (t1 - t0) * k as f32 / n as f32) * sweep) * rad).collect()
    };
    let hov = resp.hovered() || resp.dragged();
    let inner = r - (r * 0.16).max(5.0);
    if hov {
        pa.circle_filled(c, r + 4.0, accent.gamma_multiply(0.06));
    }
    pa.circle_filled(c, inner, if hov { PANEL_HI } else { Color32::from_rgb(31, 28, 40) });
    pa.circle_stroke(c, inner, Stroke::new(1.0_f32, EDGE));
    let tw = (r * 0.09).clamp(3.0, 5.0);
    pa.add(Shape::line(arc(0.0, 1.0, r), PathStroke::new(tw, TRACK)));
    let from = if bipolar { 0.5 } else { 0.0 };
    if (norm - from).abs() > 0.002 {
        pa.add(Shape::line(arc(from.min(norm), from.max(norm), r), PathStroke::new(tw, accent)));
    }
    let a = a0 + norm * sweep;
    pa.line_segment([c + Vec2::angled(a) * (inner * 0.35), c + Vec2::angled(a) * (inner - 3.0)], Stroke::new(2.4_f32, TXT));
    if !label.is_empty() {
        pa.text(c - Vec2::new(0.0, r + 12.0), Align2::CENTER_CENTER, label, bold(10.0), DIM);
    }
    let vpos = c + Vec2::new(0.0, r + 13.0);
    let editing = edit.as_ref().map(|(i, _)| i == id).unwrap_or(false);
    if editing {
        let er = Rect::from_center_size(vpos, Vec2::new(78.0, 20.0));
        let (_, text) = edit.as_mut().unwrap();
        let te = ui.put(er, egui::TextEdit::singleline(text).font(font(12.0)).horizontal_align(egui::Align::Center));
        te.request_focus();
        if te.lost_focus() {
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(v) = p.string_to_normalized_value(text) {
                    set_norm(setter, p, v);
                }
            }
            *edit = None;
        }
    } else {
        pa.text(vpos, Align2::CENTER_CENTER, p.normalized_value_to_string(norm, true), font(11.5), TXT);
    }
    resp.on_hover_text("Drag or scroll · Shift = fine · double-click = default · right-click = type a value");
}

fn set_raw(setter: &ParamSetter, p: &impl Param, v: f32) {
    setter.set_parameter_normalized(p, v);
}

fn set_norm(setter: &ParamSetter, p: &impl Param, v: f32) {
    setter.begin_set_parameter(p);
    setter.set_parameter_normalized(p, v);
    setter.end_set_parameter(p);
}

/// segmented switch; returns the clicked index
fn segments(ui: &mut Ui, r: Rect, items: &[&str], cur: usize, id: &str, col: Color32) -> Option<usize> {
    let pa = ui.painter().clone();
    pa.rect_filled(r, CornerRadius::same(8), TRACK);
    let w = r.width() / items.len() as f32;
    let mut hit = None;
    for (i, t) in items.iter().enumerate() {
        let cell = Rect::from_min_size(Pos2::new(r.left() + w * i as f32, r.top()), Vec2::new(w, r.height())).shrink(2.5);
        let resp = ui.interact(cell, egui::Id::new((id, i)), Sense::click());
        let on = i == cur;
        if on {
            pa.rect_filled(cell, CornerRadius::same(6), PANEL_HI);
            pa.rect_stroke(cell, CornerRadius::same(6), Stroke::new(1.0_f32, col.gamma_multiply(0.75)), StrokeKind::Inside);
        } else if resp.hovered() {
            pa.rect_filled(cell, CornerRadius::same(6), Color32::from_white_alpha(8));
        }
        pa.text(cell.center(), Align2::CENTER_CENTER, *t, bold(10.5), if on { col } else { DIM });
        if resp.clicked() {
            hit = Some(i);
        }
    }
    hit
}

fn pill(ui: &mut Ui, r: Rect, text: &str, on: bool, id: &str, col: Color32, tip: &str) -> egui::Response {
    let resp = ui.interact(r, egui::Id::new(id), Sense::click()).on_hover_text(tip);
    let pa = ui.painter();
    pa.rect_filled(r, CornerRadius::same(8), if on { PANEL_HI } else if resp.hovered() { Color32::from_white_alpha(10) } else { TRACK });
    pa.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0_f32, if on { col.gamma_multiply(0.8) } else { EDGE }), StrokeKind::Inside);
    if !text.is_empty() {
        pa.text(r.center(), Align2::CENTER_CENTER, text, bold(10.5), if on { col } else { DIM });
    }
    resp
}

fn icon_btn(ui: &mut Ui, r: Rect, id: &str, tip: &str, enabled: bool) -> egui::Response {
    let resp = ui.interact(r, egui::Id::new(id), if enabled { Sense::click() } else { Sense::hover() }).on_hover_text(tip);
    let pa = ui.painter();
    pa.rect_filled(r, CornerRadius::same(7), if resp.hovered() && enabled { Color32::from_white_alpha(12) } else { TRACK });
    pa.rect_stroke(r, CornerRadius::same(7), Stroke::new(1.0_f32, EDGE), StrokeKind::Inside);
    resp
}

fn arrow(ui: &Ui, c: Pos2, left: bool, col: Color32) {
    let s = if left { -1.0 } else { 1.0 };
    ui.painter().add(Shape::line(vec![c + Vec2::new(-2.5 * s, -5.0), c + Vec2::new(2.5 * s, 0.0), c + Vec2::new(-2.5 * s, 5.0)], PathStroke::new(1.8_f32, col)));
}

/// undo / redo curved arrow
fn curl(ui: &Ui, c: Pos2, redo: bool, col: Color32) {
    let s = if redo { -1.0 } else { 1.0 };
    let pts: Vec<Pos2> = (0..=14).map(|k| {
        let a = std::f32::consts::PI * (0.15 + 0.9 * k as f32 / 14.0);
        c + Vec2::new(-s * a.cos() * 6.0, -a.sin() * 5.0 + 2.5)
    }).collect();
    let tip = pts[0];
    ui.painter().add(Shape::line(pts, PathStroke::new(1.7_f32, col)));
    ui.painter().add(Shape::line(vec![tip + Vec2::new(s * 0.5, -4.0), tip, tip + Vec2::new(-s * 4.0, -0.5)], PathStroke::new(1.7_f32, col)));
}

fn headphones(ui: &Ui, c: Pos2, col: Color32) {
    let pts: Vec<Pos2> = (0..=16).map(|k| c + Vec2::angled(std::f32::consts::PI * (1.0 + k as f32 / 16.0)) * 6.0).collect();
    ui.painter().add(Shape::line(pts, PathStroke::new(1.6_f32, col)));
    ui.painter().rect_filled(Rect::from_center_size(c + Vec2::new(-5.5, 2.5), Vec2::new(3.0, 6.0)), CornerRadius::same(1), col);
    ui.painter().rect_filled(Rect::from_center_size(c + Vec2::new(5.5, 2.5), Vec2::new(3.0, 6.0)), CornerRadius::same(1), col);
}

/// a small picture of each band type
fn type_icon(ui: &Ui, r: Rect, k: PKind, col: Color32) {
    let n = 24;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = (t - 0.5) * 6.0;
            let y = match k {
                PKind::Peak => (-u * u / 1.2).exp(),
                PKind::LowShelf => 1.0 - 1.0 / (1.0 + (-u * 1.8).exp()),
                PKind::HighShelf => 1.0 / (1.0 + (-u * 1.8).exp()),
                PKind::BandShelf => 1.0 / (1.0 + (-(u + 1.3) * 4.0).exp()) - 1.0 / (1.0 + (-(u - 1.3) * 4.0).exp()),
                PKind::BandReject => -(-u * u / 0.5).exp(),
                PKind::Tilt => (u / 2.0).tanh() * 0.5 + 0.5,
            };
            let y = if k == PKind::BandReject { 0.9 + 0.9 * y } else { y };
            Pos2::new(r.left() + t * r.width(), r.bottom() - 2.0 - y * (r.height() - 4.0))
        })
        .collect();
    ui.painter().add(Shape::line(pts, PathStroke::new(1.6_f32, col)));
}

/// filled area hanging from `top` down to the points
fn hang(painter: &egui::Painter, top: f32, pts: &[Pos2], fill: Color32, line: Color32) {
    if pts.len() < 2 {
        return;
    }
    let mut mesh = Mesh::default();
    for (i, q) in pts.iter().enumerate() {
        mesh.colored_vertex(Pos2::new(q.x, top), fill);
        mesh.colored_vertex(*q, fill.gamma_multiply(0.45));
        if i > 0 {
            let k = (2 * i) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::line(pts.to_vec(), PathStroke::new(1.5_f32, line)));
}

pub fn create(params: Arc<SilkParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let state = params.editor_state.clone();
    let gui = Gui {
        sel: 1,
        multi: [false, true, false, false, false, false],
        box_start: None,
        drag_from: None,
        browse_orig: None,
        save_tags: String::new(),
        node_drag: None,
        alt_listen: false,
        latched_listen: false,
        d_in: vec![-150.0; DISP],
        d_out: vec![-150.0; DISP],
        d_red: vec![0.0; DISP],
        frames: 0,
        undo: [Vec::new(), Vec::new()],
        redo: [Vec::new(), Vec::new()],
        last: None,
        popup: None,
        search: String::new(),
        save_name: String::new(),
        user: Vec::new(),
        edit: None,
        peak_red: 0.0,
        peak_t: 0.0,
        toast: None,
    };
    create_egui_editor(state, gui, |ctx, _| theme(ctx), move |ctx, setter, st| {
        ctx.request_repaint_after(Duration::from_millis(16));
        let p = &*params;
        let sh = &*shared;
        let now = ctx.input(|i| i.time);
        let stereo = sh.channels.load(Ordering::Relaxed) > 1;

        // ---- display data: peaks show at once (true value), then fall smoothly
        let frames = sh.frames.load(Ordering::Relaxed);
        let fresh = frames != st.frames;
        st.frames = frames;
        for i in 0..DISP {
            let (vi, vo, vr) = (Shared::get(&sh.d_in[i]), Shared::get(&sh.d_out[i]), Shared::get(&sh.d_red[i]));
            let fall = |cur: &mut f32, v: f32, rate: f32| *cur = if v > *cur { v } else { *cur + rate * (v - *cur) };
            if fresh {
                fall(&mut st.d_in[i], vi, 0.18);
                fall(&mut st.d_out[i], vo, 0.18);
                fall(&mut st.d_red[i], vr, 0.25);
            }
        }
        let mr = Shared::get(&sh.max_red);
        if mr >= st.peak_red || now - st.peak_t > 1.2 {
            st.peak_red = if mr >= st.peak_red { mr } else { st.peak_red + 0.08 * (mr - st.peak_red) };
            if mr >= st.peak_red {
                st.peak_t = now;
            }
        }

        // ---- undo / redo: a change becomes one step once the mouse is released
        let ab = p.ui.read().map(|u| u.ab as usize).unwrap_or(0).min(1);
        let snap = presets::snapshot(p);
        let mouse_down = ctx.input(|i| i.pointer.any_down());
        match &st.last {
            None => st.last = Some(snap.clone()),
            Some(l) if *l != snap && !mouse_down => {
                st.undo[ab].push(l.clone());
                if st.undo[ab].len() > 100 {
                    st.undo[ab].remove(0);
                }
                st.redo[ab].clear();
                st.last = Some(snap.clone());
            }
            _ => {}
        }
        let keep_q = p.ui.read().map(|u| u.quality_lock).unwrap_or(false);
        let keep_d = p.ui.read().map(|u| u.delta_lock).unwrap_or(false);

        let popup_at_start = st.popup;
        // arrow keys step through the preset list while it is open (taken before any widget sees them)
        let browsing = matches!(st.popup, Some((Popup::Preset, _)));
        let (key_up, key_down) = if browsing {
            ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)))
        } else {
            (false, false)
        };
        // band listen with the dry signal, tooltips on / off
        sh.listen_dry.store(p.ui.read().map(|u| u.listen_dry).unwrap_or(false), Ordering::Relaxed);
        let tips = !p.ui.read().map(|u| u.no_tooltips).unwrap_or(false);
        ctx.style_mut(|s| s.interaction.tooltip_delay = if tips { 0.5 } else { 1.0e9 });
        // a new, untouched instance starts with the user's default
        let first = !p.ui.read().map(|u| u.initialized).unwrap_or(true);
        if first {
            if let Some(d) = presets::load_default() {
                let fresh = presets::factory_snap(p, &FACTORY[0]);
                if presets::snapshot(p).iter().zip(fresh.iter()).all(|(a, b)| (a.1 - b.1).abs() < 1e-6) {
                    presets::apply(setter, p, &d, false);
                    if let Ok(mut u) = p.ui.write() {
                        u.preset = "Default (user)".into();
                    }
                }
            }
            if let Ok(mut u) = p.ui.write() {
                u.initialized = true;
            }
            st.last = None;
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BG)).show(ctx, |ui| {
            let o = ui.max_rect().min;
            let at = |x: f32, y: f32| Pos2::new(o.x + x, o.y + y);
            let rect = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(at(x, y), Vec2::new(w, h));
            let pa = ui.painter().clone();
            let pointer = ui.input(|i| i.pointer.interact_pos());

            // =========================================================== header
            pa.text(at(20.0, 28.0), Align2::LEFT_CENTER, "Reso", bold(22.0), TXT);
            let wv = ui.fonts(|f| f.layout_no_wrap("Reso".into(), bold(22.0), TXT).size().x);
            pa.text(at(20.0 + wv, 28.0), Align2::LEFT_CENTER, "Silk", bold(22.0), ACC);
            pa.text(at(20.0 + wv + 48.0, 30.0), Align2::LEFT_CENTER, "resonance suppressor", font(11.0), DIM);

            // preset browser: ‹ name › + save
            let pr = rect(300.0, 13.0, 280.0, 30.0);
            let pname = p.ui.read().map(|u| if u.preset.is_empty() { "Default".to_string() } else { u.preset.clone() }).unwrap_or_default();
            let all = || -> Vec<String> { FACTORY.iter().map(|f| f.name.to_string()).chain(presets::user_list().into_iter().map(|n| format!("User: {}", n.name))).collect() };
            let load = |name: &str| -> Option<Snap> {
                if let Some(n) = name.strip_prefix("User: ") {
                    presets::user_load(n)
                } else {
                    FACTORY.iter().find(|f| f.name == name).map(|f| presets::factory_snap(p, f))
                }
            };
            let mut load_name: Option<String> = None;
            if icon_btn(ui, rect(300.0, 13.0, 28.0, 30.0), "pprev", "Previous preset", true).clicked() {
                let all = all();
                let i = all.iter().position(|n| *n == pname).unwrap_or(0);
                load_name = Some(all[(i + all.len() - 1) % all.len()].clone());
            }
            arrow(ui, at(314.0, 28.0), true, DIM);
            let nr = rect(332.0, 13.0, 216.0, 30.0);
            let nresp = ui.interact(nr, egui::Id::new("pname"), Sense::click()).on_hover_text("Presets");
            pa.rect_filled(nr, CornerRadius::same(7), if nresp.hovered() { PANEL_HI } else { TRACK });
            pa.rect_stroke(nr, CornerRadius::same(7), Stroke::new(1.0_f32, EDGE), StrokeKind::Inside);
            pa.text(nr.center(), Align2::CENTER_CENTER, &pname, bold(11.5), TXT);
            if nresp.clicked() {
                st.user = presets::user_list().into_iter().map(|u| (u.name, u.tags)).collect();
                st.search.clear();
                st.browse_orig = Some((presets::snapshot(p), pname.clone()));
                st.popup = if matches!(st.popup, Some((Popup::Preset, _))) { None } else { Some((Popup::Preset, nr.left_bottom() + Vec2::new(0.0, 4.0))) };
            }
            if icon_btn(ui, rect(552.0, 13.0, 28.0, 30.0), "pnext", "Next preset", true).clicked() {
                let all = all();
                let i = all.iter().position(|n| *n == pname).unwrap_or(0);
                load_name = Some(all[(i + 1) % all.len()].clone());
            }
            arrow(ui, at(566.0, 28.0), false, DIM);
            let _ = pr;
            if pill(ui, rect(586.0, 13.0, 52.0, 30.0), "SAVE", false, "psave", ACC, "Save the current settings as a user preset").clicked() {
                st.save_name = if pname.starts_with("User: ") { pname[6..].to_string() } else { String::new() };
                st.popup = Some((Popup::Save, at(586.0, 47.0)));
            }

            // A / B
            let other_exists = true;
            let _ = other_exists;
            let ab_r = rect(654.0, 13.0, 70.0, 30.0);
            if let Some(i) = segments(ui, ab_r, &["A", "B"], ab, "ab", ACC) {
                if i != ab {
                    let cur = presets::snapshot(p);
                    let other = p.ui.read().ok().and_then(|u| u.other.clone());
                    if let Some(o) = other {
                        presets::apply(setter, p, &o, false);
                    }
                    if let Ok(mut u) = p.ui.write() {
                        u.other = Some(cur);
                        u.ab = i as u8;
                    }
                    st.last = None;
                }
            }
            if icon_btn(ui, rect(728.0, 13.0, 40.0, 30.0), "abcopy", if ab == 0 { "Copy A to B" } else { "Copy B to A" }, true).clicked() {
                if let Ok(mut u) = p.ui.write() {
                    u.other = Some(presets::snapshot(p));
                }
                st.toast = Some((if ab == 0 { "A copied to B".into() } else { "B copied to A".into() }, now));
            }
            pa.text(at(748.0, 28.0), Align2::CENTER_CENTER, if ab == 0 { "A›B" } else { "B›A" }, bold(10.0), DIM);
            // undo / redo
            let can_undo = !st.undo[ab].is_empty();
            let can_redo = !st.redo[ab].is_empty();
            if icon_btn(ui, rect(780.0, 13.0, 32.0, 30.0), "undo", "Undo", can_undo).clicked() {
                if let Some(s) = st.undo[ab].pop() {
                    st.redo[ab].push(presets::snapshot(p));
                    presets::apply(setter, p, &s, false);
                    st.last = Some(s);
                }
            }
            curl(ui, at(796.0, 28.0), false, if can_undo { TXT } else { FAINT });
            if icon_btn(ui, rect(816.0, 13.0, 32.0, 30.0), "redo", "Redo", can_redo).clicked() {
                if let Some(s) = st.redo[ab].pop() {
                    st.undo[ab].push(presets::snapshot(p));
                    presets::apply(setter, p, &s, false);
                    st.last = Some(s);
                }
            }
            curl(ui, at(832.0, 28.0), true, if can_redo { TXT } else { FAINT });
            // settings
            let gr = rect(860.0, 13.0, 32.0, 30.0);
            if icon_btn(ui, gr, "gear", "Settings: graph range, quality lock, window size", true).clicked() {
                st.popup = if matches!(st.popup, Some((Popup::Settings, _))) { None } else { Some((Popup::Settings, at(700.0, 47.0))) };
            }
            for k in 0..3 {
                let y = gr.center().y - 6.0 + 6.0 * k as f32;
                pa.line_segment([Pos2::new(gr.left() + 9.0, y), Pos2::new(gr.right() - 9.0, y)], Stroke::new(1.6_f32, DIM));
            }
            // bypass
            let byp = p.bypass.value();
            let br = rect(904.0, 13.0, 40.0, 30.0);
            if pill(ui, br, "", !byp, "byp", ACC, if byp { "Bypassed - click to switch on" } else { "On - click to bypass" }).clicked() {
                set_once(setter, &p.bypass, !byp);
            }
            {
                let c = br.center();
                let col = if !byp { ACC } else { DIM };
                let a0 = -std::f32::consts::FRAC_PI_2 + 0.75;
                let pts: Vec<Pos2> = (0..=24).map(|k| c + Vec2::angled(a0 + (std::f32::consts::TAU - 1.5) * k as f32 / 24.0) * 7.0).collect();
                pa.add(Shape::line(pts, PathStroke::new(1.8_f32, col)));
                pa.line_segment([c + Vec2::new(0.0, -9.0), c + Vec2::new(0.0, -2.0)], Stroke::new(1.8_f32, col));
            }

            // =========================================================== left: main + speed
            let hard = p.mode.value() == PMode::Hard;
            let mcol = if hard { HARD } else { ACC };
            let lp = rect(16.0, 58.0, 220.0, 356.0);
            panel(ui, lp, "MAIN");
            if let Some(i) = segments(ui, rect(32.0, 82.0, 188.0, 30.0), &["SOFT", "HARD"], hard as usize, "mode", mcol) {
                set_once(setter, &p.mode, if i == 1 { PMode::Hard } else { PMode::Soft });
            }
            knob(ui, setter, &p.depth, at(126.0, 196.0), 54.0, "depth", mcol, false, "DEPTH", &mut st.edit);
            knob(ui, setter, &p.sharpness, at(74.0, 340.0), 30.0, "sharp", ACC, false, "SHARPNESS", &mut st.edit);
            knob(ui, setter, &p.selectivity, at(178.0, 340.0), 30.0, "select", ACC, false, "SELECTIVITY", &mut st.edit);
            let sp = rect(16.0, 424.0, 220.0, 200.0);
            panel(ui, sp, "SPEED");
            knob(ui, setter, &p.attack, at(74.0, 512.0), 30.0, "attack", ACC, false, "ATTACK", &mut st.edit);
            knob(ui, setter, &p.release, at(178.0, 512.0), 30.0, "release", ACC, false, "RELEASE", &mut st.edit);
            pa.text(at(126.0, 588.0), Align2::CENTER_CENTER, "faster in the highs, slower in the lows", font(9.5), FAINT);

            // =========================================================== graph
            let g = rect(248.0, 58.0, 564.0, 412.0);
            pa.rect_filled(g, CornerRadius::same(12), TRACK);
            pa.rect_stroke(g, CornerRadius::same(12), Stroke::new(1.0_f32, EDGE), StrokeKind::Inside);
            let gi = g.shrink2(Vec2::new(10.0, 10.0));
            let gp = pa.with_clip_rect(gi);
            let lnr = (DISP_HI / DISP_LO).ln();
            let fx = |f: f32| gi.left() + (f.max(DISP_LO) / DISP_LO).ln() / lnr * gi.width();
            let xf = |x: f32| DISP_LO * ((x - gi.left()) / gi.width() * lnr).exp();
            let (lo_db, hi_db) = (-96.0f32, 0.0f32);
            let ydb = |v: f32| gi.bottom() - (v.clamp(lo_db - 10.0, hi_db) - lo_db) / (hi_db - lo_db) * gi.height();
            let zero = gi.top() + 0.6 * gi.height();
            let sens_span = 0.3 * gi.height();
            let ys = |db: f32| zero - db.clamp(-20.0, 20.0) / 18.0 * sens_span;
            let sy = |y: f32| (zero - y) / sens_span * 18.0;
            let range = [6.0f32, 12.0, 30.0][p.ui.read().map(|u| u.range as usize).unwrap_or(1).min(2)];
            let red_span = 0.45 * gi.height();
            let yr = |r: f32| gi.top() + (r / range).clamp(0.0, 1.05) * red_span;
            // grid
            for f in [50.0f32, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0] {
                let x = fx(f);
                gp.line_segment([Pos2::new(x, gi.top()), Pos2::new(x, gi.bottom())], Stroke::new(1.0_f32, Color32::from_rgb(26, 23, 33)));
                let lab = if f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") };
                gp.text(Pos2::new(x + 3.0, gi.bottom() - 8.0), Align2::LEFT_CENTER, lab, font(9.5), FAINT);
            }
            gp.line_segment([Pos2::new(gi.left(), zero), Pos2::new(gi.right(), zero)], Stroke::new(1.0_f32, Color32::from_rgb(40, 36, 50)));
            for k in 1..=3 {
                let r = range * k as f32 / 3.0;
                let y = yr(r);
                gp.line_segment([Pos2::new(gi.left(), y), Pos2::new(gi.right(), y)], Stroke::new(1.0_f32, Color32::from_rgb(30, 26, 38)));
                gp.text(Pos2::new(gi.right() - 4.0, y - 7.0), Align2::RIGHT_CENTER, format!("-{r:.0}"), font(9.0), ROSE.gamma_multiply(0.55));
            }
            let xs: Vec<f32> = (0..DISP).map(|i| gi.left() + gi.width() * i as f32 / (DISP - 1) as f32).collect();
            // processing weight (cuts / band reject) as a shade
            let s_now = p.settings(false);
            {
                let n = 140;
                for i in 0..n {
                    let x0 = gi.left() + gi.width() * i as f32 / n as f32;
                    let x1 = gi.left() + gi.width() * (i + 1) as f32 / n as f32;
                    let (_, w) = engine::editor_curve(&s_now, xf(0.5 * (x0 + x1)));
                    if w < 0.98 {
                        gp.rect_filled(Rect::from_min_max(Pos2::new(x0, gi.top()), Pos2::new(x1 + 0.5, gi.bottom())), CornerRadius::ZERO, Color32::from_black_alpha(((1.0 - w) * 120.0) as u8));
                    }
                }
            }
            // spectra: input (filled), output (line); tilted 4.5 dB/oct around 1 kHz so music reads flat
            let tilted = p.ui.read().map(|u| u.tilt).unwrap_or(false);
            let tilt = |i: usize| if tilted { 4.5 * (i as f32 / (DISP - 1) as f32 * lnr / std::f32::consts::LN_2 - (1000.0f32 / DISP_LO).log2()) } else { 0.0 };
            // dBFS scale of the spectrum (a sine reads its own level)
            for d in [-24, -48, -72] {
                let y = ydb(d as f32);
                gp.text(Pos2::new(gi.left() + 4.0, y), Align2::LEFT_CENTER, format!("{d}"), font(9.0), FAINT);
            }
            if tilted {
                gp.text(Pos2::new(gi.left() + 4.0, gi.bottom() - 22.0), Align2::LEFT_CENTER, "tilt 4.5 dB/oct", font(9.0), FAINT);
            }
            let pin: Vec<Pos2> = (0..DISP).map(|i| Pos2::new(xs[i], ydb(st.d_in[i] + tilt(i)))).collect();
            nyashk_common::analyzer::draw_spectrum(&gp, gi, &pin, Color32::from_rgba_unmultiplied(150, 130, 210, 34), Color32::from_rgba_unmultiplied(170, 150, 230, 90));
            let pout: Vec<Pos2> = (0..DISP).map(|i| Pos2::new(xs[i], ydb(st.d_out[i] + tilt(i)))).collect();
            gp.add(Shape::line(nyashk_common::analyzer::smooth_line(&pout, 3), PathStroke::new(1.3_f32, Color32::from_rgba_unmultiplied(235, 230, 250, 150))));
            // the cuts hanging from the top
            let pred: Vec<Pos2> = (0..DISP).map(|i| Pos2::new(xs[i], yr(st.d_red[i]))).collect();
            hang(&gp, gi.top(), &nyashk_common::analyzer::smooth_line(&pred, 2), Color32::from_rgba_unmultiplied(255, 122, 172, 70), ROSE);
            // band editor curve (hidden with the square button, lower left)
            let hide = p.ui.read().map(|u| u.hide_bands).unwrap_or(false);
            let curve: Vec<Pos2> = (0..=200)
                .map(|i| {
                    let x = gi.left() + gi.width() * i as f32 / 200.0;
                    let (db, _) = engine::editor_curve(&s_now, xf(x));
                    Pos2::new(x, ys(db))
                })
                .collect();
            if !hide {
                gp.add(Shape::line(curve, PathStroke::new(2.0_f32, ACC.gamma_multiply(0.9))));
            }
            // selected band's own shape, tinted
            if (1..=4).contains(&st.sel) && !hide {
                let b = s_now.bands[st.sel - 1];
                if b.on && b.kind != engine::BandKind::BandReject {
                    let col = BAND_COL[st.sel];
                    let mut mesh = Mesh::default();
                    for i in 0..=160 {
                        let x = gi.left() + gi.width() * i as f32 / 160.0;
                        let y = ys(b.curve_db(xf(x)));
                        mesh.colored_vertex(Pos2::new(x, zero), col.gamma_multiply(0.0));
                        mesh.colored_vertex(Pos2::new(x, y), col.gamma_multiply(0.22));
                        if i > 0 {
                            let k = (2 * i) as u32;
                            mesh.add_triangle(k - 2, k - 1, k);
                            mesh.add_triangle(k - 1, k + 1, k);
                        }
                    }
                    gp.add(Shape::mesh(mesh));
                }
            }

            // nodes
            let listen_now = sh.band_listen.load(Ordering::Relaxed);
            let alt = ui.input(|i| i.modifiers.alt);
            let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
            let node_pos = |i: usize| -> Pos2 {
                match i {
                    0 => Pos2::new(fx(p.low_cut.freq.value()), zero),
                    5 => Pos2::new(fx(p.high_cut.freq.value()), zero),
                    _ => {
                        let b = &p.bands[i - 1];
                        let y = if b.kind.value() == PKind::BandReject { zero } else { ys(b.sens.value()) };
                        Pos2::new(fx(b.freq.value()), y)
                    }
                }
            };
            let freq_p = |i: usize| -> &FloatParam {
                match i {
                    0 => &p.low_cut.freq,
                    5 => &p.high_cut.freq,
                    _ => &p.bands[i - 1].freq,
                }
            };
            let on_p = |i: usize| -> &BoolParam {
                match i {
                    0 => &p.low_cut.on,
                    5 => &p.high_cut.on,
                    _ => &p.bands[i - 1].on,
                }
            };
            // draw the selected node last (on top)
            // background of the graph: drag a box to select several nodes, click to clear
            let shift = ui.input(|i| i.modifiers.shift);
            let auto_listen = p.ui.read().map(|u| u.auto_listen).unwrap_or(false);
            if !hide {
                let bgr = ui.interact(gi, egui::Id::new("graph-bg"), Sense::click_and_drag());
                if bgr.drag_started() {
                    st.box_start = pointer;
                }
                if let (Some(a), Some(b)) = (st.box_start, pointer) {
                    let r = Rect::from_two_pos(a, b);
                    gp.rect_filled(r, CornerRadius::same(3), ACC.gamma_multiply(0.08));
                    gp.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0_f32, ACC.gamma_multiply(0.6)), StrokeKind::Inside);
                    if bgr.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                        if !shift {
                            st.multi = [false; 6];
                        }
                        let mut first = None;
                        for i in 0..6 {
                            if r.contains(node_pos(i)) {
                                st.multi[i] = true;
                                first.get_or_insert(i);
                            }
                        }
                        if let Some(f) = first {
                            st.sel = f;
                        }
                        st.box_start = None;
                    }
                }
                if bgr.clicked() && !shift {
                    st.multi = [false; 6];
                    st.multi[st.sel] = true;
                }
            }
            let order: Vec<usize> = if hide { Vec::new() } else { (0..6).filter(|i| *i != st.sel).chain(std::iter::once(st.sel)).collect() };
            for &i in &order {
                let c = node_pos(i);
                let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(20.0)), egui::Id::new(("node", i)), Sense::click_and_drag());
                let is_band = (1..=4).contains(&i);
                if resp.clicked() {
                    if shift {
                        st.multi[i] = !st.multi[i];
                    } else {
                        st.multi = [false; 6];
                        st.multi[i] = true;
                    }
                    st.sel = i;
                }
                if resp.drag_started() {
                    if !st.multi[i] {
                        st.multi = [false; 6];
                        st.multi[i] = true;
                    }
                    st.sel = i;
                    let q_mode = ctrl && is_band;
                    st.node_drag = Some((i, q_mode));
                    // remember where every selected node started: they all move together
                    let mut start = [(0.0f32, 0.0f32); 6];
                    for j in 0..6 {
                        start[j] = (freq_p(j).value(), if (1..=4).contains(&j) { p.bands[j - 1].sens.value() } else { 0.0 });
                    }
                    st.drag_from = pointer.map(|q| (q, start, p.bands.iter().map(|b| b.q.unmodulated_normalized_value()).collect::<Vec<_>>()));
                    for j in (0..6).filter(|j| st.multi[*j]) {
                        if q_mode {
                            if (1..=4).contains(&j) {
                                begin(setter, &p.bands[j - 1].q);
                            }
                        } else {
                            begin(setter, freq_p(j));
                            if (1..=4).contains(&j) {
                                begin(setter, &p.bands[j - 1].sens);
                            }
                        }
                    }
                    if alt || auto_listen {
                        st.alt_listen = true;
                        sh.band_listen.store(i as i32, Ordering::Relaxed);
                    }
                }
                if resp.dragged() {
                    if let (Some((di, q_mode)), Some(q), Some((q0, start, qs))) = (st.node_drag, pointer, st.drag_from.as_ref()) {
                        if di == i {
                            let fine = if shift { 0.2 } else { 1.0 };
                            let d = (q - *q0) * fine;
                            for j in (0..6).filter(|j| st.multi[*j]) {
                                let jb = (1..=4).contains(&j);
                                if q_mode {
                                    if jb {
                                        set_raw(setter, &p.bands[j - 1].q, (qs[j - 1] - d.y / 300.0).clamp(0.0, 1.0));
                                    }
                                    continue;
                                }
                                let oct = d.x / gi.width() * (DISP_HI / DISP_LO).log2();
                                setter.set_parameter(freq_p(j), (start[j].0 * 2f32.powf(oct)).clamp(20.0, 20000.0));
                                if jb && p.bands[j - 1].kind.value() != PKind::BandReject {
                                    let v = (start[j].1 - d.y / sens_span * 18.0).clamp(-18.0, 18.0);
                                    setter.set_parameter(&p.bands[j - 1].sens, (v * 10.0).round() / 10.0);
                                }
                            }
                        }
                    }
                }
                if resp.drag_stopped() {
                    if let Some((di, q_mode)) = st.node_drag {
                        if di == i {
                            for j in (0..6).filter(|j| st.multi[*j]) {
                                if q_mode {
                                    if (1..=4).contains(&j) {
                                        setter.end_set_parameter(&p.bands[j - 1].q);
                                    }
                                } else {
                                    setter.end_set_parameter(freq_p(j));
                                    if (1..=4).contains(&j) {
                                        setter.end_set_parameter(&p.bands[j - 1].sens);
                                    }
                                }
                            }
                        }
                    }
                    st.node_drag = None;
                    st.drag_from = None;
                }
                if resp.double_clicked() {
                    let op = on_p(i);
                    set_once(setter, op, !op.value());
                }
                if resp.secondary_clicked() {
                    if !st.multi[i] {
                        st.multi = [false; 6];
                        st.multi[i] = true;
                    }
                    st.sel = i;
                    let many = st.multi.iter().filter(|m| **m).count() > 1;
                    st.popup = Some((if many { Popup::Selection } else if is_band { Popup::BandType(i) } else { Popup::Slope(i) }, c + Vec2::new(10.0, 10.0)));
                }
                if resp.hovered() {
                    let sc = ui.input(|x| x.smooth_scroll_delta.y);
                    if sc != 0.0 && is_band {
                        let b = &p.bands[i - 1];
                        if ctrl {
                            set_norm(setter, &b.balance, (b.balance.unmodulated_normalized_value() + sc / 1500.0).clamp(0.0, 1.0));
                        } else {
                            set_norm(setter, &b.q, (b.q.unmodulated_normalized_value() + sc / 1500.0).clamp(0.0, 1.0));
                        }
                    }
                }
                // looks
                let col = BAND_COL[i];
                let on = on_p(i).value();
                let selected = st.sel == i || st.multi[i];
                let hot = resp.hovered() || resp.dragged();
                if selected || hot {
                    gp.circle_filled(c, 15.0, col.gamma_multiply(0.14));
                }
                if listen_now == i as i32 {
                    gp.circle_stroke(c, 17.0, Stroke::new(1.5_f32, MINT));
                }
                if on {
                    gp.circle_filled(c, 8.0, col);
                    gp.circle_stroke(c, 8.0, Stroke::new(1.5_f32, if selected { TXT } else { col.gamma_multiply(0.6) }));
                } else {
                    gp.circle_filled(c, 8.0, TRACK);
                    gp.circle_stroke(c, 8.0, Stroke::new(1.8_f32, col.gamma_multiply(0.8)));
                }
                let lab = match i {
                    0 => "L",
                    5 => "H",
                    _ => BAND_NAME[i],
                };
                gp.text(c, Align2::CENTER_CENTER, lab, bold(9.5), if on { TRACK } else { col });
                if hot {
                    let fp = freq_p(i);
                    let txt = if is_band { format!("{}  {}", fp.to_string(), p.bands[i - 1].sens.to_string()) } else { fp.to_string() };
                    gp.text(c + Vec2::new(0.0, -20.0), Align2::CENTER_CENTER, txt, font(10.5), TXT);
                }
            }
            if st.alt_listen && !ui.input(|i| i.pointer.primary_down()) {
                st.alt_listen = false;
                if !st.latched_listen {
                    sh.band_listen.store(-1, Ordering::Relaxed);
                } else {
                    sh.band_listen.store(st.sel as i32, Ordering::Relaxed);
                }
            }
            // cursor frequency + max reduction readout
            if let Some(q) = pointer {
                if gi.contains(q) && st.node_drag.is_none() {
                    let f = xf(q.x);
                    let di = (((f / DISP_LO).ln() / lnr * (DISP - 1) as f32).round() as usize).min(DISP - 1);
                    let lvl = Shared::get(&sh.d_in[di]);
                    let cut = Shared::get(&sh.d_red[di]);
                    let fs_txt = if f >= 1000.0 { format!("{:.2} kHz", f / 1000.0) } else { format!("{f:.0} Hz") };
                    let t = if lvl > -140.0 { format!("{fs_txt} · {lvl:.1} dBFS · cut -{cut:.1} dB") } else { fs_txt };
                    gp.line_segment([Pos2::new(q.x, gi.top()), Pos2::new(q.x, gi.bottom())], Stroke::new(1.0_f32, Color32::from_white_alpha(14)));
                    let right = q.x > gi.center().x;
                    let tp = Pos2::new(if right { q.x - 6.0 } else { q.x + 6.0 }, gi.bottom() - 24.0);
                    let al = if right { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
                    let tr = gp.text(tp, al, &t, font(10.5), TXT);
                    gp.rect_filled(tr.expand2(Vec2::new(5.0, 3.0)), CornerRadius::same(5), Color32::from_rgba_unmultiplied(16, 14, 21, 220));
                    gp.text(tp, al, t, font(10.5), TXT);
                }
            }
            {
                let hb = Rect::from_min_size(Pos2::new(gi.left() + 4.0, gi.bottom() - 40.0), Vec2::new(18.0, 18.0));
                let hr = ui.interact(hb, egui::Id::new("hidebands"), Sense::click()).on_hover_text(if hide { "Show the band controls" } else { "Hide the band controls" });
                let col = if hr.hovered() { TXT } else { DIM };
                if hide {
                    gp.rect_stroke(hb.shrink(3.0), CornerRadius::same(2), Stroke::new(1.4_f32, col), StrokeKind::Inside);
                } else {
                    gp.rect_filled(hb.shrink(3.0), CornerRadius::same(2), col);
                }
                if hr.clicked() {
                    if let Ok(mut u) = p.ui.write() {
                        u.hide_bands = !hide;
                    }
                }
            }
            let mrt = format!("max -{:.1} dB", st.peak_red);
            gp.text(Pos2::new(gi.left() + 8.0, gi.top() + 10.0), Align2::LEFT_CENTER, mrt, bold(10.5), ROSE);
            if listen_now >= 0 {
                gp.text(Pos2::new(gi.center().x, gi.top() + 10.0), Align2::CENTER_CENTER, format!("LISTENING: {}", if listen_now == 0 { "LOW CUT".into() } else if listen_now == 5 { "HIGH CUT".into() } else { format!("BAND {listen_now}") }), bold(10.5), MINT);
            } else if sh.sc_listen.load(Ordering::Relaxed) {
                gp.text(Pos2::new(gi.center().x, gi.top() + 10.0), Align2::CENTER_CENTER, "LISTENING: SIDECHAIN", bold(10.5), MINT);
            } else if p.delta.value() {
                gp.text(Pos2::new(gi.center().x, gi.top() + 10.0), Align2::CENTER_CENTER, "DELTA", bold(10.5), MINT);
            }

            // =========================================================== band strip
            let bs = rect(248.0, 480.0, 564.0, 144.0);
            panel(ui, bs, "");
            // tabs
            let tw = 548.0 / 6.0;
            for i in 0..6 {
                let tr = Rect::from_min_size(at(256.0 + tw * i as f32, 488.0), Vec2::new(tw - 4.0, 26.0));
                let resp = ui.interact(tr, egui::Id::new(("tab", i)), Sense::click());
                let selected = st.sel == i;
                let col = BAND_COL[i];
                pa.rect_filled(tr, CornerRadius::same(7), if selected { PANEL_HI } else if resp.hovered() { Color32::from_white_alpha(8) } else { TRACK });
                if selected {
                    pa.rect_stroke(tr, CornerRadius::same(7), Stroke::new(1.0_f32, col.gamma_multiply(0.7)), StrokeKind::Inside);
                }
                let on = on_p(i).value();
                pa.circle_filled(tr.left_center() + Vec2::new(12.0, 0.0), 4.0, if on { col } else { FAINT });
                let name = if (1..=4).contains(&i) { format!("BAND {i}") } else { BAND_NAME[i].to_string() };
                pa.text(tr.center() + Vec2::new(5.0, 0.0), Align2::CENTER_CENTER, name, bold(10.0), if selected { TXT } else { DIM });
                if resp.clicked() {
                    st.sel = i;
                    if st.latched_listen {
                        sh.band_listen.store(i as i32, Ordering::Relaxed);
                    }
                }
                if resp.double_clicked() {
                    let op = on_p(i);
                    set_once(setter, op, !op.value());
                }
            }
            let i = st.sel;
            let col = BAND_COL[i];
            let on = on_p(i).value();
            if pill(ui, rect(262.0, 528.0, 52.0, 26.0), if on { "ON" } else { "OFF" }, on, "bon", col, "Band on / off (or double-click its node)").clicked() {
                set_once(setter, on_p(i), !on);
            }
            let lr = rect(262.0, 562.0, 52.0, 26.0);
            let listening = sh.band_listen.load(Ordering::Relaxed) == i as i32;
            if pill(ui, lr, "", listening, "blisten", MINT, "Band listen: hear only what this band takes away (Alt-drag a node to listen while dragging)").clicked() {
                if listening {
                    st.latched_listen = false;
                    sh.band_listen.store(-1, Ordering::Relaxed);
                } else {
                    st.latched_listen = true;
                    sh.band_listen.store(i as i32, Ordering::Relaxed);
                }
            }
            headphones(ui, lr.center() + Vec2::new(0.0, 1.0), if listening { MINT } else { DIM });
            if (1..=4).contains(&i) {
                let b = &p.bands[i - 1];
                // type picker
                let cur = b.kind.value();
                for (k, kind) in PKind::ALL.iter().enumerate() {
                    let r = Rect::from_min_size(at(326.0 + (k % 3) as f32 * 36.0, 528.0 + (k / 3) as f32 * 34.0), Vec2::new(32.0, 28.0));
                    let resp = ui.interact(r, egui::Id::new(("type", k)), Sense::click()).on_hover_text(kind.label());
                    let selk = *kind == cur;
                    pa.rect_filled(r, CornerRadius::same(6), if selk { PANEL_HI } else if resp.hovered() { Color32::from_white_alpha(8) } else { TRACK });
                    if selk {
                        pa.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0_f32, col.gamma_multiply(0.7)), StrokeKind::Inside);
                    }
                    type_icon(ui, r.shrink2(Vec2::new(5.0, 6.0)), *kind, if selk { col } else { DIM });
                    if resp.clicked() {
                        set_once(setter, &b.kind, *kind);
                    }
                }
                knob(ui, setter, &b.freq, at(486.0, 566.0), 20.0, &format!("bf{i}"), col, false, "FREQ", &mut st.edit);
                knob(ui, setter, &b.sens, at(566.0, 566.0), 20.0, &format!("bs{i}"), col, true, "SENS", &mut st.edit);
                knob(ui, setter, &b.q, at(646.0, 566.0), 20.0, &format!("bq{i}"), col, false, "Q", &mut st.edit);
                if stereo {
                    knob(ui, setter, &b.balance, at(740.0, 566.0), 20.0, &format!("bb{i}"), col, true, "BALANCE", &mut st.edit);
                } else {
                    pa.text(at(740.0, 566.0), Align2::CENTER_CENTER, "BALANCE\n(stereo)", font(9.5), FAINT);
                }
            } else {
                let c = if i == 0 { &p.low_cut } else { &p.high_cut };
                knob(ui, setter, &c.freq, at(372.0, 566.0), 20.0, &format!("cf{i}"), col, false, "FREQ", &mut st.edit);
                caption(ui, at(570.0, 540.0), "SLOPE");
                let sl = c.slope.value() as usize;
                if let Some(k) = segments(ui, rect(440.0, 552.0, 260.0, 28.0), &["6", "12", "24", "48 dB"], sl, &format!("slope{i}"), col) {
                    set_once(setter, &c.slope, [PSlope::S6, PSlope::S12, PSlope::S24, PSlope::S48][k]);
                }
                pa.text(at(724.0, 566.0), Align2::LEFT_CENTER, if i == 0 { "no processing\nbelow" } else { "no processing\nabove" }, font(9.5), FAINT);
            }

            // =========================================================== right: stereo, output, quality
            let rp = rect(824.0, 58.0, 220.0, 176.0);
            panel(ui, rp, "STEREO");
            let ms = p.stereo.value() == PStereo::MidSide;
            if stereo {
                if let Some(k) = segments(ui, rect(840.0, 82.0, 188.0, 28.0), &["L / R", "M / S"], ms as usize, "stmode", ACC) {
                    set_once(setter, &p.stereo, if k == 1 { PStereo::MidSide } else { PStereo::LeftRight });
                }
                knob(ui, setter, &p.link, at(884.0, 176.0), 24.0, "link", ACC, false, "LINK", &mut st.edit);
                knob(ui, setter, &p.balance, at(984.0, 176.0), 24.0, "balance", ACC, true, "BALANCE", &mut st.edit);
                let (a, b) = if ms { ("M", "S") } else { ("L", "R") };
                pa.text(at(956.0, 206.0), Align2::CENTER_CENTER, a, bold(9.0), FAINT);
                pa.text(at(1012.0, 206.0), Align2::CENTER_CENTER, b, bold(9.0), FAINT);
            } else {
                pa.text(rp.center(), Align2::CENTER_CENTER, "mono instance", font(11.0), FAINT);
            }

            let op = rect(824.0, 244.0, 220.0, 226.0);
            panel(ui, op, "OUTPUT");
            knob(ui, setter, &p.mix, at(884.0, 318.0), 26.0, "mix", ACC, false, "MIX", &mut st.edit);
            if ui.ctx().dragged_id() == Some(egui::Id::new("mix")) {
                // while mixing: the deepest cut you really get at this mix
                let r = Rect::from_center_size(at(884.0, 262.0), Vec2::new(96.0, 20.0));
                pa.rect_filled(r, CornerRadius::same(6), PANEL_HI);
                pa.text(r.center(), Align2::CENTER_CENTER, format!("max -{:.1} dB", Shared::get(&sh.max_red)), bold(10.5), ROSE);
            }
            knob(ui, setter, &p.trim, at(984.0, 318.0), 26.0, "trim", ACC, true, "TRIM", &mut st.edit);
            let dl = p.delta.value();
            let dresp = pill(ui, rect(840.0, 378.0, 90.0, 28.0), "DELTA", dl, "delta", MINT, "Delta: hear what is taken away · right-click = lock it across presets");
            if dresp.clicked() {
                set_once(setter, &p.delta, !dl);
            }
            if dresp.secondary_clicked() {
                if let Ok(mut u) = p.ui.write() {
                    u.delta_lock = !u.delta_lock;
                }
            }
            if keep_d {
                // a small padlock
                let c = Pos2::new(dresp.rect.right() - 11.0, dresp.rect.center().y + 1.0);
                pa.rect_filled(Rect::from_center_size(c + Vec2::new(0.0, 2.0), Vec2::new(8.0, 6.0)), CornerRadius::same(1), MINT);
                let arc: Vec<Pos2> = (0..=10).map(|k| c + Vec2::new(0.0, -1.0) + Vec2::angled(std::f32::consts::PI * (1.0 + k as f32 / 10.0)) * 2.8).collect();
                pa.add(Shape::line(arc, PathStroke::new(1.4_f32, MINT)));
            }
            let sc = p.sidechain.value();
            let has_sc = sh.has_sc.load(Ordering::Relaxed);
            if pill(ui, rect(938.0, 378.0, 90.0, 28.0), "SIDECHAIN", sc, "sc", ACC, "Detect from the external side-chain input instead of the signal itself").clicked() {
                set_once(setter, &p.sidechain, !sc);
            }
            let scl = sh.sc_listen.load(Ordering::Relaxed);
            let slr = rect(938.0, 414.0, 90.0, 26.0);
            if pill(ui, slr, "", scl, "sclisten", MINT, "Listen to the side-chain input").clicked() {
                sh.sc_listen.store(!scl, Ordering::Relaxed);
            }
            headphones(ui, slr.center() + Vec2::new(-14.0, 1.0), if scl { MINT } else { DIM });
            pa.text(slr.center() + Vec2::new(12.0, 0.0), Align2::CENTER_CENTER, if has_sc { "SC" } else { "no SC" }, bold(9.5), if has_sc { MINT } else { FAINT });
            // reduction meter
            let rm = rect(840.0, 420.0, 90.0, 8.0);
            pa.rect_filled(rm, CornerRadius::same(4), TRACK);
            let fr = (st.peak_red / 24.0).clamp(0.0, 1.0);
            pa.rect_filled(Rect::from_min_size(rm.min, Vec2::new(rm.width() * fr, rm.height())), CornerRadius::same(4), ROSE);
            pa.text(at(840.0, 442.0), Align2::LEFT_CENTER, format!("-{:.1} dB", st.peak_red), font(10.0), DIM);

            let qp = rect(824.0, 480.0, 220.0, 144.0);
            panel(ui, qp, "QUALITY");
            let lat = sh.latency.load(Ordering::Relaxed) as f32 / Shared::get(&sh.fs).max(1.0) * 1000.0;
            pa.text(at(1030.0, 498.0), Align2::RIGHT_CENTER, if keep_q { format!("LOCKED · {lat:.1} ms") } else { format!("latency {lat:.1} ms") }, bold(9.0), if keep_q { ACC } else { FAINT });
            pa.text(at(840.0, 524.0), Align2::LEFT_CENTER, "RES", bold(9.5), FAINT);
            if let Some(k) = segments(ui, rect(880.0, 512.0, 150.0, 24.0), &["ECO", "HIGH", "ULTRA"], p.resolution.value() as usize, "res", ACC) {
                set_once(setter, &p.resolution, [PRes::Eco, PRes::High, PRes::Ultra][k]);
            }
            pa.text(at(840.0, 552.0), Align2::LEFT_CENTER, "OVER", bold(9.5), FAINT);
            if let Some(k) = segments(ui, rect(880.0, 540.0, 150.0, 24.0), &["1x", "2x", "4x"], p.oversample.value() as usize, "os", ACC) {
                set_once(setter, &p.oversample, [POs::X1, POs::X2, POs::X4][k]);
            }
            pa.text(at(840.0, 580.0), Align2::LEFT_CENTER, "WIN", bold(9.5), FAINT);
            if let Some(k) = segments(ui, rect(880.0, 568.0, 150.0, 24.0), &["SHORT", "NORM", "LONG"], p.window.value() as usize, "win", ACC) {
                set_once(setter, &p.window, [PWin::Short, PWin::Normal, PWin::Long][k]);
            }
            pa.text(at(840.0, 608.0), Align2::LEFT_CENTER, "BOUNCE", bold(9.5), FAINT);
            let offr = rect(892.0, 597.0, 138.0, 22.0);
            let offresp = ui.interact(offr, egui::Id::new("offq"), Sense::click()).on_hover_text("Offline (bounce) quality: overrides the real-time quality when the host renders offline");
            pa.rect_filled(offr, CornerRadius::same(6), if offresp.hovered() { PANEL_HI } else { TRACK });
            let g_off = crate::params::GLOBAL_OFFLINE.load(Ordering::Relaxed);
            let off_txt = if g_off >= 0 { format!("{} (all)", ["Same as real-time", "Eco 1x", "High 2x", "Ultra 4x"][g_off as usize]) } else { p.offline.to_string() };
            pa.text(offr.center(), Align2::CENTER_CENTER, off_txt, font(10.0), TXT);
            if offresp.clicked() {
                st.popup = Some((Popup::Offline, offr.left_top() - Vec2::new(60.0, 160.0)));
            }

            // toast
            if let Some((t, t0)) = &st.toast {
                if now - t0 < 1.8 {
                    let r = Rect::from_center_size(Pos2::new(g.center().x, g.bottom() - 30.0), Vec2::new(200.0, 28.0));
                    pa.rect_filled(r, CornerRadius::same(8), PANEL_HI);
                    pa.text(r.center(), Align2::CENTER_CENTER, t, bold(11.0), TXT);
                }
            }

            // load from the arrows
            if let Some(n) = load_name {
                if let Some(s) = load(&n) {
                    presets::apply_keep(setter, p, &s, keep_q, keep_d);
                    if let Ok(mut u) = p.ui.write() {
                        u.preset = n;
                    }
                }
            }

            // =========================================================== popups
            if let Some((kind, pos)) = st.popup {
                let mut close = false;
                let area = egui::Area::new(egui::Id::new("popup")).order(Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
                    egui::Frame::NONE.fill(PANEL).stroke(Stroke::new(1.0_f32, EDGE)).corner_radius(CornerRadius::same(10)).inner_margin(10.0).show(ui, |ui| {
                        ui.style_mut().spacing.item_spacing = Vec2::new(6.0, 4.0);
                        match kind {
                            Popup::Preset => {
                                ui.set_width(290.0);
                                ui.add(egui::TextEdit::singleline(&mut st.search).hint_text("Search name, tag or folder").font(font(12.0)));
                                let q = st.search.to_lowercase();
                                // the list as shown (for the arrow keys)
                                let mut shown: Vec<(String, String)> = Vec::new(); // (full id, label)
                                for f in FACTORY {
                                    if q.is_empty() || f.name.to_lowercase().contains(&q) || f.tag.contains(&q) {
                                        shown.push((f.name.to_string(), f.name.to_string()));
                                    }
                                }
                                for (n, tags) in &st.user {
                                    if q.is_empty() || n.to_lowercase().contains(&q) || tags.iter().any(|t| t.contains(&q)) {
                                        shown.push((format!("User: {n}"), n.clone()));
                                    }
                                }
                                let mut pick: Option<String> = None;
                                let (up, down) = (key_up, key_down);
                                if (up || down) && !shown.is_empty() {
                                    let cur = shown.iter().position(|(id, _)| *id == pname);
                                    let next = match (cur, down) {
                                        (Some(c), true) => (c + 1).min(shown.len() - 1),
                                        (Some(c), false) => c.saturating_sub(1),
                                        (None, _) => 0,
                                    };
                                    pick = Some(shown[next].0.clone());
                                }
                                let mut del = None;
                                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                    let mut header_user = false;
                                    ui.label(egui::RichText::new("FACTORY").font(bold(9.5)).color(FAINT));
                                    for (id, label) in &shown {
                                        let user = id.starts_with("User: ");
                                        if user && !header_user {
                                            header_user = true;
                                            ui.add_space(4.0);
                                            ui.label(egui::RichText::new("USER").font(bold(9.5)).color(FAINT));
                                        }
                                        ui.horizontal(|ui| {
                                            let r = ui.selectable_label(pname == *id, egui::RichText::new(label).font(font(12.0)));
                                            if pname == *id && (up || down) {
                                                r.scroll_to_me(None);
                                            }
                                            if r.clicked() {
                                                pick = Some(id.clone());
                                            }
                                            if user {
                                                if let Some((_, tags)) = st.user.iter().find(|(n, _)| *n == *label) {
                                                    if !tags.is_empty() {
                                                        ui.label(egui::RichText::new(tags.join(", ")).font(font(9.5)).color(FAINT));
                                                    }
                                                }
                                                if ui.small_button("✕").on_hover_text("Delete").clicked() {
                                                    del = Some(label.clone());
                                                }
                                            }
                                        });
                                    }
                                    if !header_user && st.user.is_empty() {
                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new("USER").font(bold(9.5)).color(FAINT));
                                        ui.label(egui::RichText::new("(none yet - press SAVE)").font(font(11.0)).color(FAINT));
                                    }
                                });
                                if let Some(n) = del {
                                    presets::user_delete(&n);
                                    st.user = presets::user_list().into_iter().map(|u| (u.name, u.tags)).collect();
                                }
                                if let Some(id) = pick {
                                    if let Some(s) = load(&id) {
                                        presets::apply_keep(setter, p, &s, keep_q, keep_d);
                                        if let Ok(mut u) = p.ui.write() {
                                            u.preset = id;
                                        }
                                    }
                                }
                                ui.separator();
                                ui.horizontal(|ui| {
                                    if ui.button("OK").clicked() {
                                        st.browse_orig = None;
                                        close = true;
                                    }
                                    if ui.button("Cancel").on_hover_text("Back to the settings you had before browsing").clicked() {
                                        if let Some((s, n)) = st.browse_orig.take() {
                                            presets::apply(setter, p, &s, false);
                                            if let Ok(mut u) = p.ui.write() {
                                                u.preset = n;
                                            }
                                        }
                                        close = true;
                                    }
                                    if ui.button("Set as default").on_hover_text("New ResoSilk instances start with the current settings").clicked() {
                                        st.toast = Some(match presets::save_default(&presets::snapshot(p)) {
                                            Ok(()) => ("Saved as default".into(), now),
                                            Err(e) => (format!("Not saved: {e}"), now),
                                        });
                                    }
                                });
                                ui.horizontal(|ui| {
                                    if ui.button("Open folder").on_hover_text("Import, back up or organise presets: drop .json files (or folders of them) here").clicked() {
                                        presets::open_folder();
                                    }
                                    if presets::default_path().exists() && ui.button("Reset default").on_hover_text("New instances start with the factory default again").clicked() {
                                        presets::clear_default();
                                        st.toast = Some(("Default reset".into(), now));
                                    }
                                });
                                ui.label(egui::RichText::new("↑ ↓ step through · Esc / OK closes").font(font(9.5)).color(FAINT));
                            }
                            Popup::Save => {
                                ui.set_width(260.0);
                                ui.label(egui::RichText::new("Save preset as  (Folder/Name for a folder)").font(bold(11.0)));
                                let te = ui.add(egui::TextEdit::singleline(&mut st.save_name).hint_text("Name").font(font(12.0)));
                                if !st.save_name.is_empty() || ui.memory(|m| m.focused().is_none()) {
                                    // keep focus on the name until the user moves on
                                }
                                ui.add(egui::TextEdit::singleline(&mut st.save_tags).hint_text("Tags, comma separated").font(font(12.0)));
                                ui.horizontal(|ui| {
                                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    if ui.button("Save").clicked() || enter {
                                        match presets::user_save(&st.save_name, &st.save_tags, &presets::snapshot(p)) {
                                            Ok(name) => {
                                                if let Ok(mut u) = p.ui.write() {
                                                    u.preset = format!("User: {name}");
                                                }
                                                st.toast = Some(("Preset saved".into(), now));
                                            }
                                            Err(e) => st.toast = Some((format!("Not saved: {e}"), now)),
                                        }
                                        close = true;
                                    }
                                    if ui.button("Cancel").clicked() {
                                        close = true;
                                    }
                                });
                            }
                            Popup::Settings => {
                                ui.set_width(230.0);
                                ui.label(egui::RichText::new("REDUCTION GRAPH RANGE").font(bold(9.5)).color(FAINT));
                                let cur = p.ui.read().map(|u| u.range).unwrap_or(1);
                                ui.horizontal(|ui| {
                                    for (k, t) in ["6 dB", "12 dB", "30 dB"].iter().enumerate() {
                                        if ui.selectable_label(cur == k as u8, *t).clicked() {
                                            if let Ok(mut u) = p.ui.write() {
                                                u.range = k as u8;
                                            }
                                        }
                                    }
                                });
                                ui.add_space(6.0);
                                let mut tl = p.ui.read().map(|u| u.tilt).unwrap_or(false);
                                if ui.checkbox(&mut tl, "Spectrum tilt 4.5 dB/oct (off = true dBFS)").changed() {
                                    if let Ok(mut u) = p.ui.write() {
                                        u.tilt = tl;
                                    }
                                }
                                let mut lock = keep_q;
                                if ui.checkbox(&mut lock, "Quality lock (keep quality on preset load)").changed() {
                                    if let Ok(mut u) = p.ui.write() {
                                        u.quality_lock = lock;
                                    }
                                }
                                ui.add_space(6.0);
                                ui.label(egui::RichText::new("WINDOW SIZE").font(bold(9.5)).color(FAINT));
                                let cs = p.ui.read().map(|u| u.size).unwrap_or(1);
                                ui.horizontal(|ui| {
                                    for (k, f) in SIZES.iter().enumerate() {
                                        if ui.selectable_label(cs == k as u8, format!("{:.0}%", f * 100.0)).clicked() {
                                            if let Ok(mut u) = p.ui.write() {
                                                u.size = k as u8;
                                            }
                                            p.editor_state.set_requested_size(((W as f32 * f) as u32, (H as f32 * f) as u32));
                                        }
                                    }
                                });
                                ui.add_space(6.0);
                                ui.label(egui::RichText::new("BAND LISTEN").font(bold(9.5)).color(FAINT));
                                let (mut al, mut ld, mut tt) = p.ui.read().map(|u| (u.auto_listen, u.listen_dry, !u.no_tooltips)).unwrap_or((false, false, true));
                                if ui.checkbox(&mut al, "Auto band listen while dragging a node").changed() {
                                    if let Ok(mut u) = p.ui.write() {
                                        u.auto_listen = al;
                                    }
                                }
                                if ui.checkbox(&mut ld, "Use the dry signal for band listen").changed() {
                                    if let Ok(mut u) = p.ui.write() {
                                        u.listen_dry = ld;
                                    }
                                }
                                ui.add_space(6.0);
                                if ui.checkbox(&mut tt, "Tooltips").changed() {
                                    if let Ok(mut u) = p.ui.write() {
                                        u.no_tooltips = !tt;
                                    }
                                }
                                ui.add_space(6.0);
                                ui.collapsing(egui::RichText::new("Shortcuts").font(bold(10.0)), |ui| {
                                    for l in [
                                        "Node: drag = freq + sens · Ctrl/Cmd-drag = Q",
                                        "Wheel = Q · Ctrl/Cmd-wheel = band balance",
                                        "Shift = fine · double-click = on / off",
                                        "Alt-drag = listen · right-click = menu",
                                        "Shift-click / drag a box = select several",
                                        "Knob: double-click = default, right-click = type",
                                        "Right-click DELTA = lock it across presets",
                                    ] {
                                        ui.label(egui::RichText::new(l).font(font(10.5)));
                                    }
                                });
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new("Input trim is a hidden parameter: automate it from the host.").font(font(10.0)).color(FAINT));
                            }
                            Popup::Selection => {
                                let sel: Vec<usize> = (0..6).filter(|j| st.multi[*j]).collect();
                                ui.label(egui::RichText::new(format!("{} SELECTED", sel.len())).font(bold(9.5)).color(FAINT));
                                if ui.selectable_label(false, "Enable all").clicked() {
                                    for &j in &sel {
                                        set_once(setter, on_p(j), true);
                                    }
                                    close = true;
                                }
                                if ui.selectable_label(false, "Disable all").clicked() {
                                    for &j in &sel {
                                        set_once(setter, on_p(j), false);
                                    }
                                    close = true;
                                }
                                if ui.selectable_label(false, "Reset sensitivity").clicked() {
                                    for &j in sel.iter().filter(|j| (1..=4).contains(*j)) {
                                        set_once(setter, &p.bands[j - 1].sens, 0.0);
                                    }
                                    close = true;
                                }
                                ui.separator();
                                for kind in PKind::ALL {
                                    if ui.selectable_label(false, format!("Make bands {}", kind.label().to_lowercase())).clicked() {
                                        for &j in sel.iter().filter(|j| (1..=4).contains(*j)) {
                                            set_once(setter, &p.bands[j - 1].kind, kind);
                                        }
                                        close = true;
                                    }
                                }
                            }
                            Popup::Offline => {
                                ui.label(egui::RichText::new("OFFLINE (BOUNCE) QUALITY").font(bold(9.5)).color(FAINT));
                                let g = crate::params::GLOBAL_OFFLINE.load(Ordering::Relaxed);
                                for (k, q) in [POffline::Same, POffline::Eco, POffline::High, POffline::Ultra].iter().enumerate() {
                                    let cur = if g >= 0 { g as usize == k } else { p.offline.value() == *q };
                                    let label = ["Same as real-time", "Eco · 1x", "High · 2x", "Ultra · 4x"][k];
                                    if ui.selectable_label(cur, label).clicked() {
                                        set_once(setter, &p.offline, *q);
                                        if g >= 0 {
                                            crate::params::GLOBAL_OFFLINE.store(k as i32, Ordering::Relaxed);
                                        }
                                        close = true;
                                    }
                                }
                                ui.separator();
                                let mut all = g >= 0;
                                if ui.checkbox(&mut all, "Copy to all instances").on_hover_text("Every ResoSilk in this session bounces with this quality").changed() {
                                    crate::params::GLOBAL_OFFLINE.store(if all { p.offline.value() as i32 } else { -1 }, Ordering::Relaxed);
                                }
                            }
                            Popup::BandType(i) => {
                                let b = &p.bands[i - 1];
                                for kind in PKind::ALL {
                                    if ui.selectable_label(b.kind.value() == kind, kind.label()).clicked() {
                                        set_once(setter, &b.kind, kind);
                                        close = true;
                                    }
                                }
                                ui.separator();
                                let on = b.on.value();
                                if ui.selectable_label(false, if on { "Disable band" } else { "Enable band" }).clicked() {
                                    set_once(setter, &b.on, !on);
                                    close = true;
                                }
                            }
                            Popup::Slope(i) => {
                                let c = if i == 0 { &p.low_cut } else { &p.high_cut };
                                for (k, sl) in [PSlope::S6, PSlope::S12, PSlope::S24, PSlope::S48].iter().enumerate() {
                                    let _ = k;
                                    if ui.selectable_label(c.slope.value() == *sl, format!("{} dB / oct", sl.db())).clicked() {
                                        set_once(setter, &c.slope, *sl);
                                        close = true;
                                    }
                                }
                                ui.separator();
                                let on = c.on.value();
                                if ui.selectable_label(false, if on { "Disable" } else { "Enable" }).clicked() {
                                    set_once(setter, &c.on, !on);
                                    close = true;
                                }
                            }
                        }
                    });
                });
                // click outside closes
                let clicked_out = ctx.input(|i| i.pointer.any_pressed()) && pointer.map(|q| !area.response.rect.contains(q)).unwrap_or(false);
                let just_opened = popup_at_start != st.popup;
                if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) || (clicked_out && !just_opened) {
                    st.popup = None;
                    st.browse_orig = None;
                }
            }
        });
    })
}
