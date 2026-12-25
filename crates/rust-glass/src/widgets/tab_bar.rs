//! Floating tab bar.

use crate::accessibility::{Action, Role};
use crate::animation::Tuning;
use crate::color::Color;
use crate::context::{Context, Cursor, Id, Order, Sense};
use crate::geometry::{Rect, Vec2, lerp, vec2};
use crate::icon::Icon;
use crate::input::Key;
use crate::material::{Corner, Glass};
use crate::paint::Feather;
use crate::text::{TextStyle, Weight};
use crate::ui::Ui;
use crate::widgets::drag::SquashStretch;
use crate::widgets::thumb::{
    TAP_BOUNCE, TAP_JELLY, TAP_TRIP, ThumbFlex, drag_target, load_thumb, slid, store_thumb, thumb_rect,
};

/// A floating glass tab bar. While the selection is dragged it lifts into a
/// clear blob that stands out from the bar.
pub struct TabBar<'a> {
    selected: &'a mut usize,
    tabs: &'a [(Icon, &'a str)],
    max_width: Option<f32>,
}

impl<'a> TabBar<'a> {
    /// Creates a tab bar with an icon and a label per tab.
    pub fn new(selected: &'a mut usize, tabs: &'a [(Icon, &'a str)]) -> Self {
        Self { selected, tabs, max_width: None }
    }

    /// Keeps the bar at most `width` points wide, as on a phone: the tabs
    /// move closer together, and the selection narrows only if it must.
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }

    /// Shows the bar centered on `center`, above the content. Returns `true`
    /// when the selection changed.
    pub fn show_at(self, ctx: &mut Context, id: Id, center: Vec2) -> bool {
        let layer = ctx.layer(id, Order::Bar);
        let place = Place { layer, clip: Rect::EVERYTHING, mask: 0, opacity: 1.0, enabled: true };
        self.show_placed(ctx, id, center, place)
    }

    /// Shows the bar centered on `center` inside the content of `ui`, as
    /// part of the page: it is drawn on the layer of `ui`, cut by its clip,
    /// masked and faded with it, and takes input like any widget of `ui`, so
    /// it scrolls with the page and floating bars stay above it. Returns
    /// `true` when the selection changed.
    pub fn show_in(self, ui: &mut Ui, id: Id, center: Vec2) -> bool {
        let (layer, clip, mask, opacity, enabled) = (ui.layer, ui.clip, ui.mask, ui.opacity, ui.enabled);
        let place = Place { layer, clip, mask, opacity, enabled };
        self.show_placed(ui.ctx, id, center, place)
    }

    fn show_placed(self, ctx: &mut Context, id: Id, center: Vec2, place: Place) -> bool {
        let Place { layer, clip, mask, opacity, enabled } = place;
        let n = self.tabs.len().max(1);
        // Neighbouring selections overlap a little, as the pill is wider than
        // the distance between tabs.
        let mut pitch = 77.0;
        let mut pill = vec2(86.0, 54.0);
        let pad = 4.0;
        let mut blob = vec2(112.0, 77.0);
        let wide = pitch * (n - 1) as f32 + pill.x + pad * 2.0;
        if let Some(max) = self.max_width
            && max < wide
            && n > 1
        {
            // Narrower as a whole: the pill keeps its proportion to the
            // distance between tabs, as on the full bar.
            let ratio = pill.x / pitch;
            pitch = ((max - pad * 2.0) / ((n - 1) as f32 + ratio)).max(40.0);
            let narrow = pitch * ratio;
            blob.x *= narrow / pill.x;
            pill.x = narrow;
        }
        let size = vec2(pitch * (n - 1) as f32, 0.0) + pill + Vec2::splat(pad * 2.0);
        let bar = Rect::from_center_size(center, size).snap(ctx.pixels_per_point);
        let center = bar.center();
        let mut r = ctx.interact(id, bar, clip, layer, if enabled { Sense::Drag } else { Sense::Hover });
        if !enabled {
            r.hovered = false;
        }
        ctx.drags_sideways(id);
        ctx.focusable(id);
        if r.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        let ox = bar.min.x;
        // Right to left: the first tab is the rightmost.
        let rtl = ctx.theme.rtl;
        let slot = |i: usize| if rtl { n - 1 - i } else { i };
        let at = |i: usize| pad + pill.x * 0.5 + pitch * slot(i) as f32;
        let before = *self.selected;
        *self.selected = before.min(n - 1);
        let mut d = load_thumb(ctx, id);
        // A finger resting on a tab is a tap until it slides: only then does
        // the lens follow it.
        let slid = slid(ctx, id, &r);
        let dragged = drag_target(ctx, id, &r, ox, d.pos.value, at(0).min(at(n - 1)), at(0).max(at(n - 1)), 10.0).filter(|_| slid);
        let nearest = |x: f32| {
            let s = (((x - (pad + pill.x * 0.5)) / pitch).round().max(0.0) as usize).min(n - 1);
            slot(s)
        };
        if r.released {
            let p = r.pointer.map_or(d.pos.value, |p| p.x - ox);
            *self.selected = if slid { nearest(d.pos.value) } else { nearest(p) };
        }
        if r.focused {
            let (next, prev) = if rtl { (Key::Left, Key::Right) } else { (Key::Right, Key::Left) };
            if ctx.input.take_key(next) {
                *self.selected = (*self.selected + 1).min(n - 1);
            }
            if ctx.input.take_key(prev) {
                *self.selected = self.selected.saturating_sub(1);
            }
        }
        for (i, tab) in self.tabs.iter().enumerate() {
            let tid = id.with(("tab", i));
            if ctx.access_requested(tid, &Action::Click) {
                *self.selected = i;
            }
            let cell = Rect::from_center_size(vec2(ox + at(i), center.y), pill);
            if let Some(node) = ctx.access_node(tid, Role::Tab, cell, layer) {
                node.label(tab.1).selected(*self.selected == i);
            }
        }
        // While dragged, the selection follows the lens to the nearest tab.
        if dragged.is_some() && !r.pressed {
            *self.selected = nearest(d.pos.value);
        }
        let changed = before != *self.selected;
        if changed {
            ctx.haptic(crate::haptics::Feel::Tick);
        }
        if changed && d.lift.value < 0.3 {
            d.lift.value = 0.31;
        }
        // Pressed and not slid: on its way to the tab under the finger already.
        let under = r.pointer.filter(|_| r.held && !slid).map(|p| at(nearest(p.x - ox)));
        let target = dragged.or(under).unwrap_or(at(*self.selected));
        // Under the finger it follows closely; travelling to a tapped tab it
        // takes its time, so the eye can follow the glass across.
        let dragging = dragged.is_some() && !r.pressed;
        // A tap: the unhurried trip with a softened bounce.
        let follow = if dragging { Tuning::new(0.12, 0.94) } else { TAP_TRIP };
        let flex = ThumbFlex::BLOB.liquid(ctx.theme.blob.liquidity);
        let flex = if dragging { flex } else { ThumbFlex { jelly: TAP_JELLY, ..flex.softened(TAP_BOUNCE) } };
        let mut f = d.step_flex(ctx, target, follow, r.held, pill, blob, flex);
        // Squash and stretch by the lens's speed while dragged, at half the
        // strength, on top of its own stretch.
        let mut squash: SquashStretch = ctx.get(id.with("squash"));
        let m = ctx.motion();
        let stretch = if ctx.theme.reduce_motion || !dragging { 0.0 } else { m.stretch() };
        if squash.step(ctx.time, d.pos.value, 0.0, stretch, &m, ctx.dt) {
            ctx.request_repaint();
        }
        ctx.set(id.with("squash"), squash);
        f.size = vec2(
            f.size.x * (1.0 + (squash.x.value - 1.0) * 0.5),
            f.size.y * (1.0 + (squash.y.value - 1.0) * 0.5),
        );
        store_thumb(ctx, id, d);
        let lift = f.lift.clamp(0.0, 1.0);

        // The whole bar swells under the finger, contents included.
        let press = ctx.animate_bool(id.with("press"), r.held, Tuning::new(0.30, 0.74)).max(0.0);
        let (sx, sy) =
            if ctx.theme.reduce_motion { (1.0, 1.0) } else { (1.0 + 0.040 * press, 1.0 + 0.030 * press) };
        let body = if press > 0.0 { bar.scale_from_center(sx, sy) } else { bar };
        let to_x = |x: f32| center.x + (x - size.x * 0.5) * sx;
        let drop = thumb_rect(ctx, vec2(to_x(d.pos.value), center.y), &f);
        // Squeezed as a whole, so a tall blob keeps its flat top and bottom.
        let round = Corner::Stretched { base: f.base, power: lerp(2.18, 2.3, lift) };

        // Light under the finger, which stays where it was when let go and
        // fades there.
        let glow = ctx.animate(
            id.with("glow"),
            r.held as u32 as f32,
            if r.held { Tuning::new(0.16, 1.0) } else { Tuning::new(0.5, 1.0) },
        );
        let mut glow_at: Vec2 = ctx.get(id.with("glow at"));
        if r.held
            && let Some(p) = r.pointer
        {
            glow_at = vec2(p.x.clamp(body.min.x, body.max.x), p.y.clamp(body.min.y, body.max.y)) - center;
            ctx.set(id.with("glow at"), glow_at);
        }
        let glow_at = center + glow_at;

        let mut g = Glass::new(body, Corner::Capsule, ctx.theme.regular);
        let a = ctx.prepare_glass(id, &mut g, true);
        g = g.glow(glow_at, glow * lerp(0.5, 0.2, a.darkness));
        g.brightness = 0.03 * press;
        let s = a.surface();
        let accent = ctx.theme.accent;
        let accent = if a.darkness > 0.5 { accent.lerp(Color::WHITE, 0.15) } else { accent };
        // At the clearest setting the blob is pure glass. Towards tinted it gets
        // a milky body under the labels and bends less.
        let veil = ctx.theme.tab_blob_veil();
        let mut m = ctx.theme.blob;
        m.refraction *= 1.0 - 0.55 * veil;
        m.pinch *= 1.0 - 0.6 * veil;
        m.dispersion *= 1.0 - 0.7 * veil;
        m.inner_glow += 0.10 * veil;
        // The lens stays clear on dark glass, where light would turn it milky.
        let mut lens =
            Glass::new(drop, round, m).presence(lift).glow(glow_at, glow * lerp(0.45, 0.12, a.darkness));
        lens.light_bend = f.bend;
        // The labels bend on their own, and only over the bar: the caps that
        // stand proud of it belong to the lens.
        let mut m = ctx.theme.blob_labels;
        m.refraction *= 1.0 - 0.55 * veil;
        m.dispersion *= 1.0 - 0.7 * veil;
        let mut warp = Glass::new(drop, round, m).presence(lift);
        warp.light_bend = f.bend;
        let inside = body.expand(-3.5);
        let milk = Color::WHITE.lerp(Color::gray(0.30), a.darkness).alpha(0.85 * veil * lift);
        let small = TextStyle::new(10.5).weight(Weight::Semibold);
        let labels: Vec<_> = self.tabs.iter().map(|t| ctx.text.layout(t.1, &small)).collect();

        let mut p = ctx.painter(layer, clip);
        p.mask = mask;
        p.opacity = if enabled { opacity } else { opacity * 0.4 };
        p.glass(&g);
        // The selection at rest is a flat shade of the bar, as on iOS 27:
        // slightly darker on light glass, much darker on dark glass.
        let pill = Color::black(lerp(0.09, 0.50, a.darkness));
        p.fill(drop, round, pill.fade((1.0 - lift * 1.5).max(0.0)));
        p.fill(drop, round, milk);
        let draw = |p: &mut crate::paint::Painter, c: Color, k: f32| {
            for (i, label) in labels.iter().enumerate() {
                let m = vec2(to_x(at(i)), center.y);
                p.icon(m + vec2(0.0, -7.5) * k, 23.0 * k, self.tabs[i].0, c);
                let lr = Rect::from_center_size(m + vec2(0.0, 14.5) * k, label.size);
                p.text_centered(lr, label, c, k);
            }
        };
        let out = p.add_mask(drop, round, true, Feather::default());
        p.with_mask(out, |p| draw(p, s.text_color(), 1.0));
        p.glass(&lens);
        let inm = p.add_mask(drop, round, false, Feather::default());
        p.with_mask(inm, |p| draw(p, accent, 1.0 + 0.18 * lift));
        let over = p.add_mask(
            inside,
            Corner::Capsule,
            false,
            Feather { left: 6.0, top: 6.0, right: 6.0, bottom: 6.0 },
        );
        p.with_mask(over, |p| p.glass(&warp));
        if ctx.shows_focus(id) {
            let mut p = ctx.painter(layer, clip);
            p.mask = mask;
            p.opacity = opacity;
            p.stroke(body.expand(3.5), Corner::Capsule, 2.5, accent);
        }
        changed
    }
}

/// Where a tab bar is drawn: a layer of its own above the content, or the
/// layer of the content it is part of.
#[derive(Clone, Copy)]
struct Place {
    layer: usize,
    clip: Rect,
    mask: u32,
    opacity: f32,
    enabled: bool,
}
