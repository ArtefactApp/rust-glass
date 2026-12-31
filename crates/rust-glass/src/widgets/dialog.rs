//! Alerts, modal panels and sheets.

use crate::animation::{Spring, Tuning};
use crate::color::Color;
use crate::context::{Context, Id, Order, Sense};
use crate::geometry::{Rect, Vec2, lerp, smoothstep, vec2};
use crate::input::Key;
use crate::material::{Corner, Glass};
use crate::text::{TextStyle, Weight};
use crate::ui::Ui;
use crate::widgets::button::{Button, ButtonKind};
use crate::widgets::popup::{BLUR_WHILE_FORMING, forming_blur};
use crate::widgets::press::rubber_band;

/// Alert in the middle of the window. Returns the index of the clicked button.
/// The last button is the primary one.
pub fn alert(
    ctx: &mut Context,
    id: Id,
    open: &mut bool,
    title: &str,
    message: &str,
    buttons: &[&str],
) -> Option<usize> {
    let mut out = None;
    let w = 300.0;
    modal(ctx, id, open, w, |ui| {
        ui.align = crate::ui::Align::Center;
        // A title that wraps is centered, like the message.
        let title_style = TextStyle::new(17.0).weight(Weight::Semibold).align(crate::text::TextAlign::Center);
        let tc = ui.surface.text_color();
        ui.styled_text(title, title_style, tc);
        let c = ui.surface.secondary_color();
        let st = TextStyle::new(ui.ctx.theme.body_size).align(crate::text::TextAlign::Center);
        ui.styled_text(message, st, c);
        ui.space(8.0);
        let n = buttons.len().max(1);
        let gap = 10.0;
        let bw = (ui.available_width() - gap * (n as f32 - 1.0)) / n as f32;
        // Side by side while every label fits its button (a label and its
        // padding, as a button sets them); else full width one above the
        // other, the main action first and the first button last, as on iOS.
        let fits = buttons.iter().all(|b| ui.ctx.measure(b, 14.0, Weight::Semibold).x + 30.0 <= bw);
        ui.spacing = gap;
        if fits {
            ui.horizontal(|ui| {
                for (i, b) in buttons.iter().enumerate() {
                    let kind = if i + 1 == n { ButtonKind::Prominent } else { ButtonKind::Glass };
                    if ui.add(Button::new(b).kind(kind).width(bw)).clicked {
                        out = Some(i);
                    }
                }
            });
        } else {
            let full = ui.available_width();
            for (i, b) in buttons.iter().enumerate().rev() {
                let kind = if i + 1 == n { ButtonKind::Prominent } else { ButtonKind::Glass };
                if ui.add(Button::new(b).kind(kind).width(full)).clicked {
                    out = Some(i);
                }
            }
        }
    });
    if out.is_some() {
        *open = false;
    }
    out
}

/// Centered glass panel over a dimmed window.
pub fn modal(ctx: &mut Context, id: Id, open: &mut bool, width: f32, f: impl FnOnce(&mut Ui)) {
    #[derive(Clone, Copy, Default)]
    struct St {
        t: Spring,
        h: f32,
        init: bool,
    }
    let mut s: St = ctx.get(id);
    if !s.init {
        s.t = Spring::new(0.0);
        s.init = true;
    }
    let tune = if *open { Tuning::new(0.42, 0.72) } else { Tuning::new(0.28, 1.0) };
    if s.t.step(*open as u32 as f32, ctx.tuning(tune), ctx.dt) {
        ctx.request_repaint();
    }
    let t = s.t.value;
    if t < 0.004 && !*open {
        ctx.set(id, s);
        return;
    }
    let k = t.clamp(0.0, 1.0);
    let layer = ctx.layer(id, Order::Modal);
    let screen = ctx.screen;
    // The same margin from the screen edges as a sheet keeps.
    let width = width.min(screen.width() - 28.0);
    // Centered above the keyboard and between the system bars.
    let middle = ctx.usable_area().center();
    ctx.interact(id.with("dim"), screen, Rect::EVERYTHING, layer, Sense::Click);
    let h = s.h.max(80.0);
    let scale = lerp(1.16, 1.0, t);
    let r = Rect::from_center_size(middle, vec2(width, h) * scale);
    let mut g = Glass::new(r, Corner::Radius(30.0), ctx.theme.thick).presence(k);
    g.material.blur *= 1.4;
    let a = ctx.prepare_glass(id, &mut g, false);
    let mut p = ctx.painter(layer, screen.expand(64.0));
    p.fill(screen.expand(64.0), 0.0, Color::black(0.28 * k));
    p.glass(&g);
    let inner = Rect::from_center_size(middle, vec2(width, h)).shrink(20.0);
    let mut ui = Ui::new(ctx, layer, id, inner);
    ui.max_rect.max.y = 1.0e5;
    ui.opacity = smoothstep(0.35, 1.0, k);
    ui.surface = a.surface();
    ui.enabled = *open;
    f(&mut ui);
    let used = ui.used().height() + 40.0;
    // The content comes into focus as the panel forms, and the blur fades
    // out with the panel when it closes.
    let blur = BLUR_WHILE_FORMING * (1.0 - smoothstep(0.35, 1.0, k));
    forming_blur(&mut ctx.painter(layer, screen), r.shrink(2.0), Corner::Radius(28.0), blur, k);
    if (used - s.h).abs() > 0.5 {
        s.h = used;
        ctx.request_relayout();
    }
    ctx.set(id, s);
    if *open && ctx.input.take_key(Key::Escape) {
        *open = false;
    }
}

/// Panel that rises from the bottom edge and can be flicked away.
pub fn sheet(ctx: &mut Context, id: Id, open: &mut bool, width: f32, height: f32, f: impl FnOnce(&mut Ui)) {
    #[derive(Clone, Copy, Default)]
    struct St {
        y: Spring,
        drag: f32,
        init: bool,
    }
    let mut s: St = ctx.get(id);
    if !s.init {
        s.y = Spring::new(1.0);
        s.init = true;
    }
    let screen = ctx.screen;
    // Every sheet keeps a margin from the screen edges, whatever width it asks for.
    let width = width.min(screen.width() - 28.0);
    // It rests above the keyboard and the gesture bar, and is never taller
    // than the room there is.
    let area = ctx.usable_area();
    let height = height.min((area.height() - 14.0).max(80.0));
    let travel = height + 40.0;
    let layer = ctx.layer(id, Order::Modal);
    let target = if *open { s.drag / travel } else { 1.0 };
    let tune = if s.drag != 0.0 { Tuning::new(0.08, 1.0) } else { Tuning::new(0.42, 0.82) };
    if s.y.step(target, ctx.tuning(tune), ctx.dt) {
        ctx.request_repaint();
    }
    if s.y.value > 0.998 && !*open {
        s.drag = 0.0;
        ctx.set(id, s);
        return;
    }
    let k = (1.0 - s.y.value).clamp(0.0, 1.0);
    let top = area.max.y - height - 14.0 + s.y.value * travel;
    let r = Rect::from_min_size(vec2(area.center().x - width * 0.5, top), vec2(width, height));
    let dim = ctx.interact(id.with("dim"), screen, Rect::EVERYTHING, layer, Sense::Click);
    ctx.interact(id.with("block"), r, Rect::EVERYTHING, layer, Sense::Hover);
    let grip = Rect::from_min_size(r.min, vec2(width, 34.0));
    let gr = ctx.interact(id.with("grip"), grip, Rect::EVERYTHING, layer, Sense::Drag);
    if gr.held {
        let d = ctx.pointer_or(Vec2::ZERO).y - ctx.input.press_origin.y;
        s.drag = if d < 0.0 { rubber_band(d, 24.0) } else { d };
    }
    if gr.released {
        if s.drag > height * 0.28 {
            *open = false;
        }
        s.drag = 0.0;
    }
    if dim.clicked {
        *open = false;
    }
    // The sheet stretches a little when pulled up.
    let stretch = (-s.y.value * travel).max(0.0);
    let body = Rect { min: r.min, max: vec2(r.max.x, r.max.y + stretch) };
    let mut g = Glass::new(body, Corner::Radius(34.0), ctx.theme.thick).presence(k.max(0.4));
    let a = ctx.prepare_glass(id, &mut g, false);
    let mut p = ctx.painter(layer, screen.expand(64.0));
    p.fill(screen.expand(64.0), 0.0, Color::black(0.48 * k));
    p.glass(&g);
    // A frosted wash, so the sheet is a calm even ground whatever is behind it.
    let wash = if a.surface().text_color().r > 0.5 { Color::gray(0.10).fade(0.74) } else { Color::gray(0.97).fade(0.76) };
    p.fill(body, 34.0, wash.fade(k.clamp(0.0, 1.0)));
    let c = a.surface().tertiary_color();
    p.fill(Rect::from_center_size(vec2(r.center().x, r.min.y + 12.0), vec2(40.0, 5.0)), Corner::Capsule, c);
    let inner = Rect { min: r.min + vec2(24.0, 34.0), max: r.max - vec2(24.0, 20.0) };
    let mut ui = Ui::new(ctx, layer, id, inner);
    ui.surface = a.surface();
    ui.clip = body;
    f(&mut ui);
    // The content comes into focus as the sheet arrives, but stays sharp
    // while the sheet is dragged. Not on a touch screen: a second blur of
    // the whole sheet every frame of its rise costs a phone too much.
    if s.drag == 0.0 && !ctx.input.touch {
        let blur = BLUR_WHILE_FORMING * (1.0 - smoothstep(0.5, 1.0, k));
        forming_blur(&mut ctx.painter(layer, screen), body.shrink(2.0), Corner::Radius(32.0), blur, k);
    }
    ctx.set(id, s);
    if *open && ctx.input.take_key(Key::Escape) {
        *open = false;
    }
}

/// A sheet with two heights, as iOS's medium and large detents. It opens at
/// `medium`, floating; pulled up it grows to full height and reaches the
/// screen's edges; pulled down it goes back, or closes. `f` is told whether
/// the sheet rests at full height: only there should its content scroll.
pub fn sheet_detents(
    ctx: &mut Context,
    id: Id,
    open: &mut bool,
    width: f32,
    medium: f32,
    f: impl FnOnce(&mut Ui, bool),
) {
    #[derive(Clone, Copy, Default)]
    struct St {
        /// 0 in place, 1 away below the screen.
        away: Spring,
        top: Spring,
        full: bool,
        /// Where the top was when a press that may drag it began.
        from: Option<f32>,
        dragging: bool,
        last: f32,
        speed: f32,
        init: bool,
    }
    let screen = ctx.screen;
    let area = ctx.usable_area();
    let floor = area.max.y - 14.0;
    let high = area.min.y + 10.0;
    let medium = medium.min(floor - high - 1.0);
    let low = floor - medium;
    let mut s: St = ctx.get(id);
    if !s.init {
        if !*open {
            return;
        }
        s.away = Spring::new(1.0);
        s.top = Spring::new(low);
        s.init = true;
    }
    let layer = ctx.layer(id, Order::Modal);

    // A vertical drag moves the sheet: anywhere on it while half open, by its
    // head once full, where the rest scrolls.
    let pointer = ctx.pointer_or(Vec2::ZERO);
    let origin = ctx.input.press_origin;
    let top = s.top.value;
    if ctx.input.pressed && *open && origin.y >= top && (!s.full || origin.y < top + 72.0) {
        (s.from, s.dragging, s.last, s.speed) = (Some(top), false, origin.y, 0.0);
    }
    if let Some(from) = s.from {
        if ctx.input.down {
            let d = pointer - origin;
            s.dragging |= d.y.abs() > 8.0 && d.y.abs() > d.x.abs();
            if s.dragging {
                let want = from + d.y;
                let at = if want < high { high + rubber_band(want - high, 24.0) } else { want };
                if ctx.dt > 0.0 {
                    s.speed = lerp(s.speed, (pointer.y - s.last) / ctx.dt, 0.5);
                }
                s.last = pointer.y;
                s.top = Spring::new(at);
                ctx.request_repaint();
            }
        } else {
            if s.dragging {
                // A flick carries it on to the next height.
                let at = s.top.value + s.speed * 0.2;
                if at > low + medium * 0.3 {
                    *open = false;
                } else {
                    s.full = at < (low + high) * 0.5;
                }
            }
            (s.from, s.dragging) = (None, false);
        }
    }

    // Critically damped: it never bounces.
    let tune = ctx.tuning(Tuning::new(0.42, 1.0));
    if *open && !s.dragging && s.top.step(if s.full { high } else { low }, tune, ctx.dt) {
        ctx.request_repaint();
    }
    if s.away.step(if *open { 0.0 } else { 1.0 }, tune, ctx.dt) {
        ctx.request_repaint();
    }
    if s.away.value > 0.998 && !*open {
        ctx.set(id, St::default());
        return;
    }

    let shown = (1.0 - s.away.value).clamp(0.0, 1.0);
    let k = ((low - s.top.value) / (low - high)).clamp(0.0, 1.0);
    let width = width.min(screen.width() - 28.0);
    let top = s.top.value + s.away.value * (screen.max.y - s.top.value + 40.0);
    let left = lerp(area.center().x - width * 0.5, screen.min.x, k);
    let right = lerp(area.center().x + width * 0.5, screen.max.x, k);
    // At full height its foot is off the screen, so only the top is round.
    let foot = lerp(floor, screen.max.y + 40.0, k) + (top - s.top.value);
    let body = Rect { min: vec2(left, top), max: vec2(right, foot) };

    let dim = ctx.interact(id.with("dim"), screen, Rect::EVERYTHING, layer, Sense::Click);
    ctx.interact(id.with("block"), body, Rect::EVERYTHING, layer, Sense::Hover);
    if dim.clicked {
        *open = false;
    }
    let mut g = Glass::new(body, Corner::Radius(34.0), ctx.theme.thick).presence(shown.max(0.4));
    let a = ctx.prepare_glass(id, &mut g, false);
    let mut p = ctx.painter(layer, screen.expand(64.0));
    p.fill(screen.expand(64.0), 0.0, Color::black(0.48 * shown));
    p.glass(&g);
    let dark = a.surface().text_color().r > 0.5;
    // Frosted while half open, solid at full height.
    let ground = if dark { Color::gray(0.10) } else { Color::gray(0.97) };
    let wash = lerp(if dark { 0.74 } else { 0.76 }, 1.0, k);
    p.fill(body, 34.0, ground.fade(wash * shown));
    let c = a.surface().tertiary_color();
    p.fill(Rect::from_center_size(vec2(body.center().x, body.min.y + 12.0), vec2(40.0, 5.0)), Corner::Capsule, c);
    let inner = Rect {
        min: body.min + vec2(24.0, 34.0),
        max: vec2(body.max.x - 24.0, (body.max.y.min(area.max.y) - 20.0).max(body.min.y + 34.0)),
    };
    let rests_full = s.full && !s.dragging && (s.top.value - high).abs() < 1.0;
    let mut ui = Ui::new(ctx, layer, id, inner);
    ui.surface = a.surface();
    ui.clip = body;
    ui.enabled = *open;
    f(&mut ui, rests_full);
    ctx.set(id, s);
    if *open && ctx.input.take_key(Key::Escape) {
        *open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Centers of the buttons of an alert at rest, in points.
    fn button_centers(title: &str, buttons: &[&str]) -> Vec<Vec2> {
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let mut open = true;
        for i in 0..90 {
            ctx.begin_frame(vec2(360.0, 640.0), 1.0, i as f64 / 60.0, &[]);
            alert(&mut ctx, Id::new("alert"), &mut open, title, "Message.", buttons);
            ctx.end_frame();
        }
        let nodes = ctx.access_nodes();
        nodes.iter().filter(|n| n.role == crate::accessibility::Role::Button).map(|n| n.rect.center()).collect()
    }

    #[test]
    fn a_two_height_sheet_grows_when_pulled_up_and_closes_when_pulled_down() {
        use crate::input::Event;
        let mut ctx = Context::new();
        let (mut open, mut full, mut time) = (true, false, 0.0);
        let mut frames = |open: &mut bool, full: &mut bool, events: &[Event], n: usize| {
            for i in 0..n {
                time += 1.0 / 60.0;
                ctx.begin_frame(vec2(360.0, 640.0), 1.0, time, if i == 0 { events } else { &[] });
                sheet_detents(&mut ctx, Id::new("two heights"), open, 344.0, 320.0, |_, f| *full = f);
                ctx.end_frame();
            }
        };
        frames(&mut open, &mut full, &[], 60);
        assert!(open && !full, "it opens half way");
        frames(&mut open, &mut full, &[Event::PointerMoved(vec2(180.0, 360.0)), Event::PointerDown], 1);
        for y in [300.0, 220.0, 150.0, 100.0] {
            frames(&mut open, &mut full, &[Event::PointerMoved(vec2(180.0, y))], 2);
        }
        frames(&mut open, &mut full, &[Event::PointerUp], 90);
        assert!(open && full, "pulled up, it rests at full height");
        frames(&mut open, &mut full, &[Event::PointerMoved(vec2(180.0, 30.0)), Event::PointerDown], 1);
        for y in [200.0, 420.0, 600.0] {
            frames(&mut open, &mut full, &[Event::PointerMoved(vec2(180.0, y))], 2);
        }
        frames(&mut open, &mut full, &[Event::PointerUp], 90);
        assert!(!open, "pulled right down, it closes");
    }

    #[test]
    fn buttons_share_a_row_while_their_labels_fit() {
        let c = button_centers("Delete Album?", &["Cancel", "Delete"]);
        assert_eq!(c.len(), 2, "{c:?}");
        assert!((c[0].y - c[1].y).abs() < 0.5 && c[0].x < c[1].x, "{c:?}");
    }

    #[test]
    fn buttons_stack_full_width_when_a_label_does_not_fit() {
        let c = button_centers("Delete this album?", &["Keep it for now, thank you", "Delete everything now"]);
        assert_eq!(c.len(), 2, "{c:?}");
        assert!((c[0].x - c[1].x).abs() < 0.5 && (c[0].y - c[1].y).abs() > 30.0, "{c:?}");
    }
}
