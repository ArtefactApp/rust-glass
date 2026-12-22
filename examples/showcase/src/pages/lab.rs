//! A lens to drag over the wallpaper, with a slider for every parameter of
//! its material.

use rust_glass::prelude::*;

use super::{PHONE_MARGIN, value_label};

/// Height of the parameter panel.
const PANEL_HEIGHT: f32 = 374.0;

pub struct State {
    pub material: Material,
    /// Center of the lens.
    /// Center of the lens, relative to the top left of the page.
    pub position: Vec2,
    /// Height of the lens. It is 1.7 times as wide.
    pub size: f32,
    /// The material preset last picked, into [`MATERIALS`].
    pub preset: usize,
}

/// The materials to start from.
const MATERIALS: [(&str, Material); 4] =
    [("Regular", Material::REGULAR), ("Clear", Material::CLEAR), ("Thick", Material::THICK), ("Lens", Material::LENS)];

impl Default for State {
    fn default() -> Self {
        Self { material: Material::CLEAR, position: vec2(360.0, 190.0), size: 170.0, preset: 1 }
    }
}

pub fn show(state: &mut State, ctx: &mut Context, info: &FrameInfo, area: Rect) {
    // On a phone the sliders stack in one column and scroll in a taller panel.
    let narrow = area.width() < 600.0;
    let height = if narrow { (area.height() * 0.56).max(PANEL_HEIGHT) } else { PANEL_HEIGHT };
    let panel = Rect::from_min_size(
        vec2(area.min.x + if narrow { PHONE_MARGIN } else { 0.0 }, area.max.y - 14.0 - height),
        vec2(area.width() - if narrow { 2.0 * PHONE_MARGIN } else { 14.0 }, height),
    );
    // The lens lives in the space above the panel; it starts in its middle
    // when it would be outside, as on a screen smaller than the desktop.
    let free = Rect { min: area.min, max: vec2(area.max.x, panel.min.y) };
    // The position is relative to the page, so it moves with it when the
    // page slides in.
    let room = free.size();
    if state.position.x > room.x || state.position.y > room.y {
        state.position = room * 0.5;
        // Placed there at once, not sprung in from the old place.
        ctx.set(Id::new("lens position"), rust_glass::animation::Spring2d::new(free.min + state.position));
    }
    lens(state, ctx, free);
    Panel::new("lab panel", panel).padding(16.0).show(ctx, |ui| {
        ui.spacing = 6.0;
        let width = ui.available_width();
        // The two pickers side by side on a desktop, one above the other on
        // a phone, each under a small caption.
        let picker = if narrow { width } else { ((width - 24.0) * 0.5).min(380.0) };
        let mut pickers = |ui: &mut Ui| {
            ui.vertical(picker, |ui| {
                ui.spacing = 4.0;
                ui.caption("Material of the lens");
                let names = MATERIALS.map(|m| m.0);
                if ui.add(Segmented::new(&mut state.preset, &names).width(picker)).changed() {
                    state.material = MATERIALS[state.preset].1;
                }
            });
            ui.vertical(picker, |ui| {
                ui.spacing = 4.0;
                ui.caption("Glass style of every glass");
                let names = GlassStyle::PRESETS.map(|p| p.0);
                // A style tuned by hand keeps the last one picked lit.
                let key = Id::new("lab glass style");
                let mut picked = GlassStyle::PRESETS
                    .iter()
                    .position(|p| p.1 == ui.ctx.theme.glass_style)
                    .unwrap_or_else(|| ui.ctx.get::<usize>(key));
                if ui.add(Segmented::new(&mut picked, &names).width(picker)).changed() {
                    ui.ctx.theme.glass_style = GlassStyle::PRESETS[picked].1;
                }
                ui.ctx.set(key, picked);
            });
        };
        if narrow {
            pickers(ui);
        } else {
            ui.horizontal(|ui| {
                ui.spacing = 24.0;
                pickers(ui);
            });
        }
        ui.space(4.0);
        // The parameters scroll, in groups: the material's, then the style's.
        let h = (ui.available_height() - 26.0).max(60.0);
        ScrollArea::new().id("parameters").height(h).fade(10.0, 14.0).show(ui, |ui| parameters(state, ui));
        let gpu = info.gpu.gpu_ms.map_or("GPU not measured".to_string(), |ms| format!("GPU {ms:.1} ms"));
        let quality = match info.gpu.quality {
            Quality::Reduced => " · reduced",
            Quality::Low => " · low",
            _ => "",
        };
        let stats = format!(
            "UI {:.2} ms · {gpu} · {} passes · {} glass{quality}",
            info.ui_ms, info.gpu.passes, info.gpu.glasses
        );
        ui.caption(&stats);
    });
}

/// The lens follows the pointer on springs and stretches with its speed.
fn lens(state: &mut State, ctx: &mut Context, area: Rect) {
    let layer = ctx.layer(Id::new("lab"), Order::Content);
    // Never wider than the space it moves in.
    let height = state.size.min((area.width() - 24.0) / 1.7).min(area.height() - 24.0).max(40.0);
    let size = vec2(height * 1.7, height);
    let center = area.min + state.position;
    let rect = Rect::from_center_size(center, size);
    let response = ctx.interact(Id::new("lens"), rect, Rect::EVERYTHING, layer, Sense::Drag);
    if response.held {
        state.position = (state.position + response.delta).max(Vec2::ZERO).min(area.size());
        ctx.request_repaint();
    }
    // Liquid glass trails the pointer on a looser spring and stretches more
    // with its speed. At 0 it follows like a rigid piece.
    let liquidity = state.material.liquidity.clamp(0.0, 1.0);
    let mix = |a: f32, b: f32| a + (b - a) * liquidity;
    let damping = mix(1.0, 0.38);
    let response = mix(0.14, 0.30);
    let motion =
        ctx.animate_vec2(Id::new("lens position"), area.min + state.position, Tuning::new(response, damping));
    let velocity = motion.velocity();
    let give = 2.0 * liquidity;
    let limit = 0.1 + 0.2 * liquidity;
    let stretch =
        vec2((velocity.x.abs() / 5000.0 * give).min(limit), (velocity.y.abs() / 5000.0 * give).min(limit));
    let body = Rect::from_center_size(
        motion.value(),
        vec2(size.x * (1.0 + stretch.x - stretch.y * 0.6), size.y * (1.0 + stretch.y - stretch.x * 0.6)),
    );
    let mut glass = Glass::new(body, Corner::Radius(height * 0.36), state.material);
    glass.light_bend = (velocity.x / 2500.0).clamp(-0.5, 0.5);
    let backdrop = ctx.prepare_glass(Id::new("lens"), &mut glass, true);
    let label = ctx.text.layout("Drag me", &TextStyle::new(17.0).weight(Weight::Semibold));
    let mut painter = ctx.painter(layer, Rect::EVERYTHING);
    painter.glass(&glass);
    painter.text_centered(body, &label, backdrop.surface().text_color(), 1.0);
}

/// A slider: its name, the value, and its range.
type Param<'a> = (&'a str, &'a mut f32, f32, f32);

/// A slider for every parameter, in groups: the material's, then the glass
/// style's.
fn parameters(state: &mut State, ui: &mut Ui) {
    ui.spacing = 4.0;
    let m = &mut state.material;
    let groups: Vec<(&str, Vec<Param>)> = vec![
        (
            "Bend",
            vec![
                ("Refraction", &mut m.refraction, 0.0, 80.0),
                ("Depth", &mut m.depth, 1.0, 60.0),
                ("Outer ring", &mut m.outer_refraction, 0.0, 20.0),
                ("Dispersion", &mut m.dispersion, 0.0, 0.5),
                ("Magnify", &mut m.magnify, 0.6, 2.0),
            ],
        ),
        (
            "Frost",
            vec![
                ("Blur", &mut m.blur, 0.0, 24.0),
                ("Saturation", &mut m.saturation, 0.0, 2.5),
                ("Light floor", &mut m.light_range.0, 0.0, 0.95),
            ],
        ),
        (
            "Light",
            vec![
                ("Rim", &mut m.rim, 0.0, 1.0),
                ("Rim width", &mut m.rim_width, 0.3, 4.0),
                ("Dark edge", &mut m.dark_edge, 0.0, 1.0),
                ("Light spill", &mut m.light_spill, 0.0, 1.0),
                ("Inner glow", &mut m.inner_glow, 0.0, 1.0),
                ("Inner shade", &mut m.inner_shadow, 0.0, 0.5),
            ],
        ),
        (
            "Shadow",
            vec![
                ("Shadow", &mut m.shadow, 0.0, 0.6),
                ("Color", &mut m.shadow_tint, 0.0, 1.0),
                ("Size", &mut m.shadow_radius, 2.0, 60.0),
            ],
        ),
        ("Feel", vec![("Liquidity", &mut m.liquidity, 0.0, 1.0), ("Lens size", &mut state.size, 60.0, 260.0)]),
    ];
    for (title, mut sliders) in groups {
        group(ui, title, &mut sliders);
    }

    // The style every glass wears: the same settings as Artefact's.
    let mut style = ui.ctx.theme.glass_style;
    let mut sliders: Vec<(&str, &mut f32, f32, f32)> = vec![
        ("Blur", &mut style.blur, 0.0, 3.0),
        ("Bend width", &mut style.refraction_height, 0.0, 2.0),
        ("Bend", &mut style.refraction_amount, 0.0, 2.0),
        ("Color", &mut style.saturation, 0.0, 2.0),
        ("Brightness", &mut style.brightness, -0.5, 0.5),
        ("Milkiness", &mut style.tint, 0.0, 3.0),
        ("Highlight", &mut style.highlight, 0.0, 2.0),
    ];
    group(ui, "Glass style, every glass", &mut sliders);
    // A switch per row, in line with the sliders' names.
    for (name, on) in [("Dome", &mut style.depth_effect), ("Prism edge", &mut style.chromatic_aberration)] {
        ui.horizontal(|ui| {
            ui.spacing = 8.0;
            ui.vertical(84.0, |ui| ui.caption(name));
            ui.add(Toggle::new(on));
        });
    }
    ui.ctx.theme.glass_style = style;
}

/// A group of sliders under its name: each with its value at the end, in
/// three columns on a desktop and one on a phone.
fn group(ui: &mut Ui, title: &str, sliders: &mut [(&str, &mut f32, f32, f32)]) {
    ui.space(6.0);
    ui.strong(title);
    let columns = if ui.available_width() < 600.0 { 1 } else { 3 };
    let rows = sliders.len().div_ceil(columns);
    ui.grid(columns, 26.0, |ui, column| {
        ui.spacing = 2.0;
        for (name, value, min, max) in sliders.iter_mut().skip(column * rows).take(rows) {
            ui.horizontal(|ui| {
                ui.spacing = 8.0;
                let width = ui.max_rect.width();
                ui.vertical(84.0, |ui| ui.caption(name));
                ui.add(Slider::new(value, *min..=*max).width((width - 84.0 - 46.0 - 16.0).max(60.0)));
                // Fine ranges show two decimals, wide ones a whole number.
                let shown = if *max > 10.0 { format!("{:.0}", **value) } else { format!("{:.2}", **value) };
                let size = ui.ctx.theme.caption_size;
                value_label(ui, 46.0, &shown, size);
            });
        }
    });
}
