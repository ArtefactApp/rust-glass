//! Renders the morph menu at the scale of the iOS reference recordings and
//! plays the same taps, frame by frame, for side by side comparison: a
//! button at the top right of a page of dense text, opened, held open and
//! dismissed with a tap outside.
//!
//! cargo run --release -p showcase --bin morph -- DIR [fps] [ppp]
//!
//! Writes `DIR/open/NNNN.png` and `DIR/close/NNNN.png`, one per frame, and
//! `DIR/times.txt` with each frame's time from the release (open) or the tap
//! outside (close).

use rust_glass::headless::Headless;
use rust_glass::input::Event;
use rust_glass::prelude::*;
use rust_glass::widgets::menu::{MenuActions, menu_divider};

/// The reference phone: 393 x 852 points.
const W: f32 = 393.0;
const H: f32 = 852.0;

struct Page {
    /// Picked rows, for the log.
    picked: Vec<String>,
    /// Which menu to show: the reference's (`false`) or the context menu of
    /// `tempoo1.png` (`true`).
    context: bool,
    /// A long labelled pill that opens a list (a combo box), as the curve
    /// picker of the showcase, instead of the round button.
    combo: Option<usize>,
}

/// Where the combo box goes in the `combo` scene.
const COMBO: Rect = Rect { min: vec2(60.0, 110.0), max: vec2(290.0, 152.0) };

const LOREM: &str = "Diffusion Transformers (DiTs) have demonstrated impressive performance and scalability in \
image and video generation across diverse visual tasks. However, as demand for higher resolutions and longer video \
durations grows, the sequence length of input tokens increases dramatically. Consequently, the quadratic complexity \
of self attention becomes a significant bottleneck to efficient inference in large scale DiTs. To address the \
efficiency problem, techniques such as sparse attention, caching and distillation have been studied widely.";

impl Page {
    fn background(&self, ctx: &mut Context) {
        ctx.clear_color = Color::gray(0.992);
        let body = TextStyle::new(7.4);
        let bold = TextStyle::new(10.5).weight(Weight::Bold);
        let mut lines: Vec<(f32, f32, String, bool)> = Vec::new();
        // Title block, as on the first page of a paper.
        lines.push((150.0, 132.0, "PISA: Piecewise Sparse Attention Is Wiser for Efficient".into(), true));
        lines.push((150.0, 145.0, "Diffusion Transformers".into(), true));
        // Dense body text everywhere else.
        let words: Vec<&str> = LOREM.split(' ').collect();
        let mut y = 162.0;
        let mut k = 0;
        while y < H - 20.0 {
            if (244.0..318.0).contains(&y) {
                y += 9.6;
                continue;
            }
            let mut s = String::new();
            while s.len() < 92 {
                s.push_str(words[k % words.len()]);
                s.push(' ');
                k += 1;
            }
            lines.push((24.0, y, s, false));
            y += 9.6;
        }
        let mut p = ctx.background();
        p.fill(Rect::from_min_size(vec2(0.0, 0.0), vec2(W, 92.0)), 0.0, Color::gray(0.995));
        p.fill(Rect::from_min_size(vec2(0.0, 92.0), vec2(W, 1.0)), 0.0, Color::gray(0.93));
        // A row of photos, like the figure on the page.
        let tones = [0x7A5230, 0x9C6B45, 0x3E2A1E, 0xB88A5A, 0x5C3B26];
        for i in 0..5 {
            let r = Rect::from_min_size(vec2(24.0 + i as f32 * 69.0, 250.0), vec2(66.0, 28.0));
            p.fill(r, 0.0, Color::hex(tones[i]));
            let r2 = Rect::from_min_size(vec2(24.0 + i as f32 * 69.0, 282.0), vec2(66.0, 28.0));
            p.fill(r2, 0.0, Color::hex(tones[(i + 2) % 5]));
        }
        for i in 0..3 {
            let r = Rect::from_min_size(vec2(214.0 + i as f32 * 58.0, 318.0), vec2(54.0, 40.0));
            p.fill(r, 0.0, Color::hex(0x2E9A86));
        }
        for (x, y, s, b) in lines {
            let l = ctx.text.layout(&s, if b { &bold } else { &body });
            let mut p = ctx.background();
            p.text(vec2(x, y), &l, Color::gray(0.05));
        }
        let title = ctx.text.layout("2026_li_pisa", &TextStyle::new(17.0).weight(Weight::Semibold));
        let mut p = ctx.background();
        p.text(vec2(118.0, 52.0), &title, Color::gray(0.02));
    }
}

impl App for Page {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        ctx.theme.body_size = 17.0;
        ctx.theme.control_height = 42.0;
        self.background(ctx);
        if let Some(sel) = self.combo.as_mut() {
            let names = ["Drawer", "Standard", "Emphasized", "Ease in and out", "Linear"];
            region(ctx, "combo", COMBO, |ui| {
                ComboBox::new(sel, &names).width(COMBO.width()).show(ui);
            });
            return;
        }
        let button = Rect::from_center_size(vec2(356.0, 63.0), vec2(42.0, 42.0));
        let mut picked = None;
        let context = self.context;
        region(ctx, "nav", button, |ui| {
            let r = MenuButton::new("").icon(Icon::Ellipsis).menu_width(232.0).show(ui, |ui| {
                if context {
                    let acts = [(Icon::Copy, "Copy"), (Icon::Layers, "Duplicate"), (Icon::Eye, "Hide")];
                    if let Some(i) = MenuActions::new(&acts).show(ui) {
                        picked = Some(acts[i].1.to_string());
                    }
                    menu_divider(ui);
                    for (icon, name) in [(Icon::Share, "Share"), (Icon::Heart, "Favorite")] {
                        if ui.add(MenuItem::new(name).icon(icon)).clicked() {
                            picked = Some(name.into());
                        }
                    }
                    menu_divider(ui);
                    for (icon, name) in [(Icon::Photo, "Add To"), (Icon::Info, "Adjust Info")] {
                        if ui.add(MenuItem::new(name).icon(icon).chevron()).clicked() {
                            picked = Some(name.into());
                        }
                    }
                    menu_divider(ui);
                    if ui.add(MenuItem::new("Delete").icon(Icon::Trash).destructive()).clicked() {
                        picked = Some("Delete".into());
                    }
                } else {
                    if ui.add(MenuItem::new("Rotate Left").icon(Icon::Window)).clicked() {
                        picked = Some("Rotate Left".into());
                    }
                    menu_divider(ui);
                    ui.add(MenuItem::new("Undo").icon(Icon::ChevronLeft).disabled(true));
                    ui.add(MenuItem::new("Redo").icon(Icon::ChevronRight).disabled(true));
                    menu_divider(ui);
                    ui.add(MenuItem::new("Adjust Size").icon(Icon::Sliders).disabled(true));
                    if ui.add(MenuItem::new("Rotate Right").icon(Icon::Window)).clicked() {
                        picked = Some("Rotate Right".into());
                    }
                    ui.add(MenuItem::new("Remove Background").icon(Icon::Photo).disabled(true));
                    if ui.add(MenuItem::new("Go to Page...").icon(Icon::Forward)).clicked() {
                        picked = Some("Go to Page".into());
                    }
                }
            });
            if picked.is_some() {
                ui.ctx.set_popup(r.id, false);
            }
        });
        if let Some(p) = picked {
            self.picked.push(p);
        }
    }
}

fn save(h: &Headless, w: u32, hh: u32, path: &str) {
    if std::env::var_os("MORPH_ATLAS").is_some() {
        let (size, glyphs, resets) = h.ctx.text.atlas_stats();
        println!("{path}: atlas {size} glyphs {glyphs} resets {resets} partial {}", h.last_frame_partial());
    }
    let px = h.pixels();
    image::save_buffer(path, &px, w, hh, image::ColorType::Rgba8).expect("write png");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).cloned().unwrap_or_else(|| "captures/morph".into());
    let fps: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let ppp: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3.0);
    let context = args.iter().any(|a| a == "context");
    let (w, hh) = ((W * ppp).round() as u32, (H * ppp).round() as u32);
    let mut h = Headless::new(w, hh, ppp).expect("gpu");
    println!("{}", h.describe());
    h.ctx.theme.adaptive = false;
    h.ctx.input.touch = true;
    // `full` draws every frame in full, the reference for partial redraws;
    // `half` turns off the half resolution inside of large blurred glass.
    if args.iter().any(|a| a == "full") {
        h.set_full_redraw(true);
    }
    if args.iter().any(|a| a == "nohalf") {
        h.set_half_resolution(false);
    }
    // Tuning the menu's glass without rebuilding: MORPH_MAT="blur=11,shadow=0.1".
    if let Ok(spec) = std::env::var("MORPH_MAT") {
        let m = &mut h.ctx.theme.menu;
        for kv in spec.split(',').filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').expect("key=value");
            let v: f32 = v.parse().expect("number");
            match k {
                "blur" => m.blur = v,
                "lo" => m.light_range.0 = v,
                "hi" => m.light_range.1 = v,
                "dlo" => m.dark_range.0 = v,
                "dhi" => m.dark_range.1 = v,
                "sat" => m.saturation = v,
                "shadow" => m.shadow = v,
                "sr" => m.shadow_radius = v,
                "sy" => m.shadow_y = v,
                "st" => m.shadow_tint = v,
                "edge" => m.dark_edge = v,
                "rim" => m.rim = v,
                "rimw" => m.rim_width = v,
                "rimb" => m.rim_base = v,
                "refr" => m.refraction = v,
                "depth" => m.depth = v,
                "orefr" => m.outer_refraction = v,
                "odepth" => m.outer_depth = v,
                "ishadow" => m.inner_shadow = v,
                "glow" => m.inner_glow = v,
                "spill" => m.light_spill = v,
                "disp" => m.dispersion = v,
                _ => panic!("unknown material key {k}"),
            }
        }
    }
    if args.iter().any(|a| a == "crystal") {
        h.ctx.theme.glass_style = GlassStyle::CRYSTAL;
    }
    if args.iter().any(|a| a == "reduced") {
        h.ctx.quality = Quality::Reduced;
    }
    if args.iter().any(|a| a == "low") {
        h.ctx.quality = Quality::Low;
    }
    let combo = args.iter().any(|a| a == "combo").then_some(0);
    let mut app = Page { picked: Vec::new(), context, combo };
    let dt = 1.0 / fps;
    std::fs::create_dir_all(&dir).expect("create output directory");
    for sub in ["open", "close"] {
        std::fs::create_dir_all(format!("{dir}/{sub}")).expect("create output directory");
    }
    if args.iter().any(|a| a == "menuonly") {
        h.settle(&mut app, 1.5);
        save(&h, w, hh, &format!("{dir}/rest.png"));
        let button = vec2(356.0, 63.0);
        h.step(&mut app, dt, &[Event::PointerMoved(button)]);
        h.step(&mut app, dt, &[Event::PointerDown]);
        h.step(&mut app, dt, &[Event::PointerUp]);
        h.step(&mut app, dt, &[Event::PointerMoved(vec2(-40.0, -40.0))]);
        h.settle(&mut app, 1.5);
        save(&h, w, hh, &format!("{dir}/menu.png"));
        return;
    }
    h.settle(&mut app, 1.5);
    save(&h, w, hh, &format!("{dir}/rest.png"));
    let mut times = String::new();
    let button = if combo.is_some() { COMBO.center() } else { vec2(356.0, 63.0) };
    // Press, hold as long as in the reference (165 ms), release: the menu opens.
    let hold: f64 = std::env::var("MORPH_HOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(0.165);
    h.step(&mut app, dt, &[Event::PointerMoved(button)]);
    h.step(&mut app, dt, &[Event::PointerDown]);
    let mut t = -hold;
    let mut n = 0;
    while t < -1e-6 {
        h.step(&mut app, dt, &[]);
        save(&h, w, hh, &format!("{dir}/open/{n:04}.png"));
        times += &format!("open {n:04} {t:.4}\n");
        n += 1;
        t += dt;
    }
    h.step(&mut app, dt, &[Event::PointerUp]);
    t = 0.0;
    save(&h, w, hh, &format!("{dir}/open/{n:04}.png"));
    times += &format!("open {n:04} {t:.4}\n");
    n += 1;
    h.step(&mut app, dt, &[Event::PointerMoved(vec2(-40.0, -40.0))]);
    t += dt;
    while t < 0.9 {
        save(&h, w, hh, &format!("{dir}/open/{n:04}.png"));
        times += &format!("open {n:04} {t:.4}\n");
        n += 1;
        h.step(&mut app, dt, &[]);
        t += dt;
    }
    h.settle(&mut app, 1.0);
    save(&h, w, hh, &format!("{dir}/menu.png"));
    // A tap outside the menu dismisses it.
    let outside = vec2(70.0, 620.0);
    h.step(&mut app, dt, &[Event::PointerMoved(outside)]);
    h.step(&mut app, dt, &[Event::PointerDown]);
    t = 0.0;
    n = 0;
    save(&h, w, hh, &format!("{dir}/close/{n:04}.png"));
    times += &format!("close {n:04} {t:.4}\n");
    n += 1;
    h.step(&mut app, dt, &[Event::PointerUp]);
    t += dt;
    while t < 0.8 {
        save(&h, w, hh, &format!("{dir}/close/{n:04}.png"));
        times += &format!("close {n:04} {t:.4}\n");
        n += 1;
        h.step(&mut app, dt, &[]);
        t += dt;
    }
    std::fs::write(format!("{dir}/times.txt"), times).expect("write times");
    println!("picked {:?}", app.picked);
}
