//! Toasts: short messages at the top of the window, under the row of a top
//! bar. Only a toast's button takes taps: the rest lets them through to what
//! is behind it.

use crate::animation::{POINTS, Spring, Tuning};
use crate::context::{Context, Id, Order, Sense};
use crate::geometry::{Rect, Vec2, lerp, smoothstep, vec2};
use crate::icon::Icon;
use crate::material::{Corner, Glass, GlassShape};
use crate::text::{TextAlign, TextStyle, Weight};

#[derive(Clone, Debug)]
pub(crate) struct ToastState {
    icon: Option<Icon>,
    text: String,
    born: Option<f64>,
    t: Spring,
    y: Spring,
    key: u64,
    /// A button on the toast: its label and the id [`Context::toast_taken`] reports.
    action: Option<(String, String)>,
}

impl ToastState {
    pub(crate) fn new(icon: Option<Icon>, text: String) -> Self {
        Self { icon, text, born: None, t: Spring::new(0.0), y: Spring::default(), key: 0, action: None }
    }

    pub(crate) fn with_action(mut self, label: String, id: String) -> Self {
        self.action = Some((label, id));
        self
    }
}

/// The height of the row of bar buttons a toast keeps clear of.
const TOP_BAR: f32 = 44.0;

pub(crate) fn show_toasts(ctx: &mut Context) {
    let mut list = ctx.take_toasts();
    if list.is_empty() {
        return;
    }
    let layer = ctx.layer(Id::new("toasts"), Order::Toast);
    let now = ctx.time;
    // Below the status bar or the display cutout and the row where a screen's
    // Back and Done sit, so a toast never covers them.
    let mut y = ctx.safe_area.min.y.max(12.0) + TOP_BAR + 8.0;
    // Text as wide as the screen allows: past it, two lines.
    let side = (ctx.safe_area.width() - 32.0).max(120.0);
    let n = list.len();
    let mut shapes = Vec::new();
    let mut faces = Vec::new();
    let mut moving = false;
    let mut next_hide = f64::MAX;
    for (i, t) in list.iter_mut().enumerate() {
        if t.born.is_none() {
            t.born = Some(now);
            t.key = (now * 1000.0) as u64 + i as u64;
        }
        let age = now - t.born.unwrap_or(now);
        let life = if t.action.is_some() { 6.0 } else { 2.6 };
        let show = age < life && i + 4 > n;
        let tune = ctx.tuning(if show { Tuning::new(0.46, 0.70) } else { Tuning::new(0.30, 1.0) });
        moving |= t.t.step(show as u32 as f32, tune, ctx.dt);
        moving |= t.y.step_within(y, ctx.tuning(Tuning::SMOOTH), ctx.dt, POINTS);
        if show {
            next_hide = next_hide.min(life - age);
        }
        let style = TextStyle::new(ctx.theme.body_size).weight(Weight::Semibold);
        let iw = if t.icon.is_some() { 28.0 } else { 0.0 };
        let mut l = ctx.text.layout(&t.text, &style);
        if l.size.x + iw + 40.0 > side {
            // Two lines, centered, and cut with an ellipsis after them. The
            // second pass wraps at the widest line the first one made.
            let cap = (side - iw - 40.0).max(60.0);
            let wrapped = ctx.text.layout(&t.text, &style.wrap(cap).max_lines(2));
            let fit = style.wrap(wrapped.size.x.ceil() + 1.0).max_lines(2).align(TextAlign::Center);
            l = ctx.text.layout(&t.text, &fit);
        }
        let act = t.action.as_ref().map(|(label, _)| ctx.text.layout(label, &TextStyle::new(ctx.theme.body_size).weight(Weight::Bold)));
        let aw = act.as_ref().map_or(0.0, |a| a.size.x + 18.0);
        let full = vec2(l.size.x + iw + 40.0 + aw, (l.size.y + 24.0).max(46.0));
        // Starts as a small drop at the top edge.
        let size = vec2(lerp(46.0, full.x, t.t.value), lerp(34.0, full.y, t.t.value.min(1.1)));
        let cy = lerp(-30.0, t.y.value + full.y * 0.5, t.t.value);
        let r = Rect::from_center_size(vec2(ctx.safe_area.center().x, cy), size.max(Vec2::splat(8.0)));
        shapes.push(GlassShape::new(r, Corner::Capsule));
        faces.push((r, l, t.icon, t.t.value, iw, act, t.action.as_ref().map(|a| a.1.clone()), aw));
        if show {
            y += full.y + 8.0;
        }
    }
    list.retain(|t| t.born.is_some_and(|b| now - b < if t.action.is_some() { 6.0 } else { 2.6 }) || t.t.value > 0.01);
    // A toast that rests needs no frames until it leaves.
    if moving || next_hide == f64::MAX {
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(next_hide.max(0.001)));
    }
    let mut g = Glass::group(shapes, ctx.theme.thick).fuse(5.0);
    g.material.shadow_radius = 22.0;
    g.material.blur = 6.0;
    let a = ctx.prepare_glass(Id::new("toasts"), &mut g, false);
    let c = a.surface().text_color();
    let accent = ctx.theme.accent;
    let mut pressed = Vec::new();
    for (i, f) in faces.iter().enumerate() {
        let (r, a, id) = (f.0, &f.5, &f.6);
        if let (Some(a), Some(_)) = (a, id) {
            let ar = Rect::from_min_size(vec2(r.max.x - 20.0 - a.size.x - 8.0, r.min.y), vec2(a.size.x + 24.0, r.height()));
            if ctx.interact(Id::new(("toast action", i)), ar, Rect::EVERYTHING, layer, Sense::Click).clicked {
                pressed.push(i);
            }
        }
    }
    let mut p = ctx.painter(layer, Rect::EVERYTHING);
    p.glass(&g);
    let mut taken = Vec::new();
    for (i, (r, l, icon, t, iw, act, id, aw)) in faces.into_iter().enumerate() {
        let k = smoothstep(0.45, 0.95, t);
        let x = r.center().x - (l.size.x + iw + aw) * 0.5;
        if let (Some(a), Some(id)) = (act, id) {
            p.text(vec2(r.max.x - 20.0 - a.size.x, r.center().y - a.size.y * 0.5), &a, accent.fade(k));
            if t > 0.9 && pressed.contains(&i) {
                taken.push(id);
            }
        }
        if let Some(i) = icon {
            p.icon(vec2(x + 9.0, r.center().y), 19.0, i, c.fade(k));
        }
        p.text(vec2(x + iw, r.center().y - l.size.y * 0.5), &l, c.fade(k));
    }
    // A tapped button answers: a tick, and the toast leaves at once.
    if !taken.is_empty() {
        ctx.haptic(crate::Feel::Tap);
        for t in &mut list {
            if t.action.as_ref().is_some_and(|a| taken.contains(&a.1)) {
                t.born = Some(now - 100.0);
            }
        }
        ctx.request_repaint();
    }
    ctx.put_toasts(list);
    ctx.toast_taken.extend(taken);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs frames of a window `size` points wide with a toast shown in the
    /// first, and returns the toast's glass as it rests.
    fn shown(insets: [f32; 5], text: &str) -> Rect {
        let mut ctx = Context::new();
        ctx.set_insets(insets);
        for i in 0..100 {
            ctx.begin_frame(vec2(360.0, 640.0), 1.0, i as f64 / 60.0, &[]);
            if i == 0 {
                ctx.toast(Some(Icon::Check), text);
            }
            ctx.end_frame();
        }
        let d = &ctx.paint.data;
        let g = d.gshapes.last().expect("the toast is drawn");
        Rect::from_center_size(vec2(g.center[0], g.center[1]), vec2(g.half[0], g.half[1]) * 2.0)
    }

    #[test]
    fn a_toast_starts_below_the_status_bar_and_the_top_bar() {
        let r = shown([0.0, 40.0, 0.0, 16.0, 0.0], "Saved to Library");
        assert!(r.min.y >= 91.5 && r.min.y < 93.5, "{r:?}");
        assert!((r.height() - 46.0).abs() < 0.5, "one line: {r:?}");
        // With no status bar it still clears the bar row.
        let r = shown([0.0; 5], "Saved to Library");
        assert!((r.min.y - 64.0).abs() < 0.5, "{r:?}");
    }

    #[test]
    fn a_long_toast_wraps_to_two_lines_inside_the_screen() {
        let long = "The album was saved to your library and every photo in it can now be found on all your devices";
        let r = shown([0.0, 40.0, 0.0, 16.0, 0.0], long);
        assert!(r.min.x >= 15.5 && r.max.x <= 360.0 - 15.5, "inside the sides: {r:?}");
        assert!(r.height() > 55.0 && r.height() < 70.0, "two lines: {r:?}");
        assert!(r.min.y >= 91.5, "{r:?}");
    }
}
