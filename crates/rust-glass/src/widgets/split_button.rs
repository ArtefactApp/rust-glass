//! [`SplitPill`]: a pill of two buttons that opens into a live bar (a
//! recording, a call, a running timer) and closes back, all as one body of
//! glass. Its sister [`SplitButton`](crate::prelude::SplitButton) is the
//! floating button that splits into drops.
//!
//! Closed, two discs sit side by side in a capsule: the *lead* one carries a
//! plus, the *trail* one whatever you draw. Opened, the capsule grows and
//! darkens, the discs part to its ends (joined by a neck of glass until they
//! are clear of each other), the plus turns into the cross that cancels, the
//! trail disc turns white and becomes the stop button, and the pulse, the time
//! and the live wave come up between them. Nothing is swapped out: the same
//! three pieces of glass move, so there is no frame in which one control
//! vanishes and another appears.
//!
//! The capsule grows on a soft underdamped spring
//! ([`motion::glass::shape`](crate::motion::glass::shape)) and shrinks on a
//! slightly firmer one: it swells a little past the bar and flattens as it
//! lands, and pinches a little as it closes, following the user's
//! [`MotionStyle`](crate::motion::MotionStyle). The discs keep their size.
//!
//! ```
//! # use rust_glass::prelude::*;
//! # use rust_glass::widgets::split_button::{PillBar, SplitPill};
//! # fn f(ui: &mut Ui, recording: &mut bool, seconds: f64, levels: &[f32]) {
//! let anchor = vec2(ui.ctx.screen.center().x, ui.ctx.screen.max.y - 18.0);
//! let pill = SplitPill::new("dock", anchor).expanded(*recording).interact(ui);
//! if pill.trail_clicked {
//!     *recording = true;
//! }
//! if pill.stop_clicked || (*recording && pill.lead_clicked) {
//!     *recording = false;
//! }
//! pill.show(ui, PillBar { seconds, levels }, |ui, center, scale, ink| {
//!     ui.painter().icon(center, 22.0 * scale, Icon::Camera, ink);
//! });
//! # }
//! ```

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use std::hash::Hash;

use crate::accessibility::Role;
use crate::animation::{Spring, Tuning};
use crate::color::Color;
use crate::context::{Id, Response, Sense};
use crate::geometry::{Rect, Vec2, lerp, smoothstep, vec2};
use crate::material::{Corner, Glass, GlassShape};
use crate::motion::glass;
use crate::text::{TextStyle, Weight};
use crate::ui::Ui;
use crate::widgets::press::PressEffect;

/// Diameter of the discs.
const DISC: f32 = 52.0;
/// Space between the discs while closed.
const GAP: f32 = 8.0;
/// Space between the capsule and the discs in it.
const PAD: f32 = 6.0;
/// The widest the open bar gets, between the outer edges of its discs.
const BAR: f32 = 330.0;
/// Space between the open bar and the cross that has split out of it.
const SPLIT_GAP: f32 = 10.0;
/// Space the open capsule keeps to the sides of the screen.
const MARGIN: f32 = 16.0;
/// Width of a wave bar, and from one bar to the next.
const WAVE_BAR: f32 = 2.5;
const WAVE_PITCH: f32 = 5.5;
/// Height of the loudest wave bar.
const WAVE_HEIGHT: f32 = 30.0;

/// What the open bar shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct PillBar<'a> {
    /// How long it has been running.
    pub seconds: f64,
    /// Levels from 0 to 1, oldest first; the newest is drawn next to the stop
    /// button. Keep passing the last ones while the bar closes.
    pub levels: &'a [f32],
}

/// A pill of two buttons that opens into a live bar. See the
/// [module](self).
///
/// It is used in two steps, so that a menu can take part in its glass:
/// [`interact`](Self::interact) moves it and reports the clicks, then
/// [`SplitPillResponse::show`] paints it.
#[must_use]
pub struct SplitPill<'a> {
    id: Id,
    anchor: Vec2,
    disc: f32,
    bar_width: f32,
    trail: bool,
    expanded: bool,
    turned: bool,
    bar_color: Option<Color>,
    lead_label: Option<&'a str>,
    trail_label: Option<&'a str>,
}

impl<'a> SplitPill<'a> {
    /// A pill whose capsule rests with the middle of its bottom edge at
    /// `anchor`, in points.
    pub fn new(id: impl Hash, anchor: Vec2) -> Self {
        Self {
            id: Id::new(("split pill", Id::new(id))),
            anchor,
            disc: DISC,
            bar_width: BAR,
            trail: true,
            expanded: false,
            turned: false,
            bar_color: None,
            lead_label: None,
            trail_label: None,
        }
    }

    /// Whether the bar is open.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    /// Without the second button the trail disc is drawn back into the lead
    /// one and the capsule closes round it.
    pub fn trail(mut self, trail: bool) -> Self {
        self.trail = trail;
        self
    }

    /// Turns the plus into a cross while closed, for a menu that is open
    /// out of it.
    pub fn turned(mut self, turned: bool) -> Self {
        self.turned = turned;
        self
    }

    /// Diameter of the discs, 52 points by default.
    pub fn disc(mut self, diameter: f32) -> Self {
        self.disc = diameter;
        self
    }

    /// The widest the open bar gets; it is narrower on a narrow screen.
    pub fn bar_width(mut self, width: f32) -> Self {
        self.bar_width = width;
        self
    }

    /// The color the glass takes as it opens; its alpha is its strength. A
    /// deep navy by default, which white writing reads on over anything.
    pub fn bar_color(mut self, color: Color) -> Self {
        self.bar_color = Some(color);
        self
    }

    /// What assistive technology calls the two buttons now. While open the
    /// lead one cancels and the trail one stops.
    pub fn labels(mut self, lead: &'a str, trail: &'a str) -> Self {
        self.lead_label = Some(lead);
        self.trail_label = Some(trail);
        self
    }

    /// Moves the pill on and reads its buttons. Paint it with
    /// [`SplitPillResponse::show`] in the same frame.
    pub fn interact(self, ui: &mut Ui) -> SplitPillResponse {
        let id = self.id;
        let expanded = self.expanded;
        let motion = ui.ctx.motion();

        let mut spring: Spring = ui.ctx.get(id.with("morph"));
        let tuning = ui.ctx.tuning(if expanded { glass::shape(&motion) } else { glass::shape_back(&motion) });
        let moving = spring.step_within(expanded as u32 as f32, tuning, ui.ctx.dt, 0.002);
        ui.ctx.set(id.with("morph"), spring);
        let morph = spring.value;
        let t = morph.clamp(0.0, 1.0);
        let presence = ui
            .ctx
            .animate_bool(id.with("presence"), self.trail || expanded, Tuning::new(0.36, 0.95))
            .clamp(0.0, 1.0);

        let d = self.disc;
        let screen = ui.ctx.screen.width();
        let idle = d + (d + GAP) * presence;
        let full = self.bar_width.min(screen - 2.0 * (MARGIN + PAD)).max(idle);
        let room = screen - 2.0 * (MARGIN * 0.5 + PAD) - full;
        let width = width_at(morph, idle, full, room);

        let left = self.anchor.x - width * 0.5;
        let top = self.anchor.y - PAD - d;
        let lead_rest = Rect::from_min_size(vec2(left, top), Vec2::splat(d));
        let trail_rest =
            Rect { min: vec2(left + width - d * presence, top), max: vec2(left + width, top + d) };

        // The jelly is the capsule's alone, about its bottom edge: the discs
        // never draw smaller than they are.
        let stretch = if ui.ctx.theme.reduce_motion { 0.0 } else { motion.stretch().clamp(0.0, 1.6) };
        let (sx, sy) = jelly(morph, stretch);
        let size = vec2((width + 2.0 * PAD) * sx, (d + 2.0 * PAD) * sy);
        let mut body = Rect {
            min: vec2(self.anchor.x - size.x * 0.5, self.anchor.y - size.y),
            max: vec2(self.anchor.x + size.x * 0.5, self.anchor.y),
        };
        // Opening, the cross splits out of the bar as a button of its own,
        // on the same spring, joined by a neck until it is clear; closing, it
        // merges back.
        let split = smoothstep(0.35, 0.85, t);
        body.min.x = lerp(body.min.x, lead_rest.max.x + SPLIT_GAP, split);

        let lead = ui.interact(id.with("lead"), lead_rest, Sense::Click);
        // The trail button is one button with two jobs; it takes neither
        // while it is still far from where that job is done.
        let trail_live = if expanded { t > 0.8 } else { presence > 0.5 && t < 0.4 };
        let trail =
            ui.interact(id.with("trail"), if trail_live { trail_rest } else { Rect::NOTHING }, Sense::Click);
        let lead_gel = PressEffect::update(ui.ctx, &Response { rect: lead_rest, ..lead }, 1.0);
        let trail_gel = PressEffect::update(ui.ctx, &Response { rect: trail_rest, ..trail }, 1.0);

        if let Some(label) = self.lead_label
            && let Some(node) = ui.access(lead.id, Role::Button, lead_rest)
        {
            let node = node.label(label);
            if !expanded {
                node.expanded(self.turned);
            }
        }
        if trail_live
            && let Some(label) = self.trail_label
            && let Some(node) = ui.access(trail.id, Role::Button, trail_rest)
        {
            node.label(label);
        }

        // What a click changes shows from the next frame on.
        if moving || lead.clicked || trail.clicked {
            ui.ctx.request_repaint();
        }

        SplitPillResponse {
            lead_clicked: lead.clicked,
            trail_clicked: trail.clicked && !expanded,
            stop_clicked: trail.clicked && expanded,
            holding: lead.held || lead.pressed || trail.held || trail.pressed,
            moving,
            morph,
            lead: lead_gel.rect,
            body,
            id,
            expanded,
            turned: self.turned,
            presence,
            lead_rest,
            trail_rest,
            lead_gel,
            trail_gel,
            bar_color: self.bar_color,
            shapes: Vec::new(),
            fuse: 0.0,
            glow: None,
            split,
        }
    }
}

/// A [`SplitPill`] this frame: what was clicked, where it is, and the way to
/// paint it.
#[must_use = "the pill is not painted until `show` is called"]
pub struct SplitPillResponse {
    /// The lead button was clicked: the plus, or the cross while open.
    pub lead_clicked: bool,
    /// The trail button was clicked while closed.
    pub trail_clicked: bool,
    /// The stop button was clicked while open.
    pub stop_clicked: bool,
    /// A finger is down on one of its buttons.
    pub holding: bool,
    /// The capsule is still changing shape.
    pub moving: bool,
    /// 0 closed, 1 open; a little past either end while it swings.
    pub morph: f32,
    /// Where the lead disc is drawn.
    pub lead: Rect,
    /// Where the capsule is drawn.
    pub body: Rect,
    id: Id,
    expanded: bool,
    turned: bool,
    presence: f32,
    lead_rest: Rect,
    trail_rest: Rect,
    lead_gel: PressEffect,
    trail_gel: PressEffect,
    bar_color: Option<Color>,
    shapes: Vec<GlassShape>,
    fuse: f32,
    glow: Option<(Vec2, f32)>,
    /// How far the cross has split out of the open bar, 0 to 1.
    split: f32,
}

impl SplitPillResponse {
    /// Makes `shapes` one glass with the two discs, such as the drops of a
    /// menu leaving the lead one. `fuse` is how far apart they still join,
    /// and `glow` the light of a press on one of them.
    pub fn drops(
        mut self,
        shapes: impl IntoIterator<Item = GlassShape>,
        fuse: f32,
        glow: Option<(Vec2, f32)>,
    ) -> Self {
        self.shapes.extend(shapes);
        self.fuse = fuse;
        self.glow = glow;
        self
    }

    /// Paints the pill. `trail_glyph` draws what is on the trail button, given
    /// its center, the scale of its press and the ink that reads on it; it is
    /// faded out as the bar opens. Returns that ink, for writing on the drops.
    pub fn show(
        self,
        ui: &mut Ui,
        bar: PillBar<'_>,
        trail_glyph: impl FnOnce(&mut Ui, Vec2, f32, Color),
    ) -> Color {
        let SplitPillResponse { id, expanded, presence, lead_gel, trail_gel, lead_rest, trail_rest, .. } =
            self;
        let t = self.morph.clamp(0.0, 1.0);
        let dark = ui.ctx.theme.dark;
        let material = ui.ctx.theme.regular;
        // Opaque glass (no transparency) has to stay opaque under every tint.
        let paper = material.tint.filter(|c| c.a >= 0.99);
        let navy = self.bar_color.unwrap_or(if dark {
            Color::rgb(0.043, 0.047, 0.133).alpha(0.87)
        } else {
            Color::rgb(0.149, 0.196, 0.290).alpha(0.66)
        });

        // The capsule, and while the cross splits out of it, the socket the
        // cross leaves, which shrinks under the cross as the neck breaks.
        let split = self.split;
        let mut body_shapes = vec![GlassShape::new(self.body, Corner::Capsule)];
        if split > 0.001 {
            let d = lead_rest.height();
            let socket = Rect::from_center_size(lead_rest.center(), Vec2::splat(lerp(d + 2.0 * PAD, d - 1.0, split)));
            body_shapes.push(GlassShape::new(socket, Corner::Capsule));
        }
        let neck = 18.0 * smoothstep(0.0, 0.25, split) * (1.0 - split);
        // At rest it is drawn exactly as a single capsule always was.
        let mut body = if split > 0.001 {
            Glass::group(body_shapes, material).fuse(neck.max(0.001))
        } else {
            Glass::new(self.body, Corner::Capsule, material)
        };
        let shade = smoothstep(0.0, 0.8, t);
        if shade > 0.0 {
            let strength = if paper.is_some() { 1.0 } else { navy.a };
            let base = body.material.tint.unwrap_or(Color::TRANSPARENT);
            body.material.tint = Some(over(navy.alpha(strength * shade), base));
            body.material.tint_follow = lerp(body.material.tint_follow, 0.0, shade);
        }
        ui.ctx.prepare_glass(id.with("body"), &mut body, true);
        ui.painter().glass(&body);

        // The discs, one piece of glass with whatever was added to them.
        let disc = |idle: Color, open: Color, k: f32| match paper {
            Some(p) => over(idle, p).lerp(over(open, p), k),
            None => idle.lerp(open, k),
        };
        let pale = paper.is_some_and(|p| p.luma() > 0.5);
        let white = Color::WHITE.alpha(0.93);
        let (lead_idle, trail_idle) = if pale {
            // The plus is white on paper too; the other disc a quiet grey.
            (Color::WHITE, Color::black(0.05))
        } else {
            (Color::white(0.95), Color::white(0.16))
        };
        let whiten = smoothstep(0.0, 0.7, t);
        let mut shapes = Vec::with_capacity(2 + self.shapes.len());
        shapes
            .push(GlassShape::new(lead_gel.rect, Corner::Capsule).tint(Some(disc(lead_idle, white, whiten))));
        // Drops leaving the lead disc (a menu out of the plus) fuse with it
        // alone: the trail disc is glass of its own then, so it never joins
        // them.
        let alone = !self.shapes.is_empty();
        // Closed, the other disc is clear glass of its own in every look.
        let clear = paper.is_none() && t < 0.02;
        let mut trail_shape = None;
        if presence > 0.02 {
            let idle = trail_idle.fade(presence);
            let s = GlassShape::new(trail_gel.rect, Corner::Capsule).tint(Some(disc(idle, white, whiten)));
            if alone || clear { trail_shape = Some(s) } else { shapes.push(s) }
        }
        shapes.extend(self.shapes);
        // The neck that stretches and breaks as the discs part, none at rest.
        let pull = 16.0 * (PI * t).sin().max(0.0);
        let mut group = Glass::group(shapes, material).fuse(pull.max(self.fuse).max(0.001));
        let adapted = ui.ctx.prepare_glass(id.with("discs"), &mut group, true);
        group.glow = [lead_gel.glow, trail_gel.glow, self.glow]
            .into_iter()
            .flatten()
            .max_by(|a, b| a.1.total_cmp(&b.1));
        group.brightness = 0.02 * lead_gel.amount.max(trail_gel.amount).max(0.0);
        // Legacy glass lights a press over the whole group, which would wash
        // the drops out white while the cross is held: only theirs then.
        if alone && ui.ctx.theme.legacy_glass {
            group.glow = self.glow;
            group.brightness = 0.0;
        }
        if let Some(s) = trail_shape {
            // Lit and shaded as the rest of the discs.
            let own_material = if clear { ui.ctx.theme.clear } else { material };
            let mut own = Glass::group(vec![s], own_material);
            own.darkness = group.darkness;
            own.shadow_boost = group.shadow_boost;
            own.glow = trail_gel.glow;
            own.brightness = 0.02 * trail_gel.amount.max(0.0);
            ui.painter().glass(&own);
        }
        ui.painter().glass(&group);
        let ink = adapted.surface().text_color();

        // The plus, which turns into a cross.
        let turn = ui.ctx.animate_bool(id.with("turn"), self.turned || expanded, Tuning::new(0.36, 0.9));
        {
            let c = lead_gel.rect.center();
            let mut p = ui.painter();
            for k in 0..2 {
                let a = turn * FRAC_PI_4 + k as f32 * FRAC_PI_2;
                let v = vec2(a.cos(), a.sin()) * 9.5 * lead_gel.scale;
                p.line(c - v, c + v, 2.6, Color::gray(0.1));
            }
        }

        // The trail button: your glyph gives way to the stop square.
        let center = trail_gel.rect.center();
        let glyph = (1.0 - t * 2.2).clamp(0.0, 1.0) * smoothstep(0.4, 1.0, presence);
        if glyph > 0.01 {
            let old = ui.opacity;
            ui.opacity = old * glyph;
            trail_glyph(ui, center, trail_gel.scale, ink);
            ui.opacity = old;
        }
        let stop = smoothstep(0.3, 0.9, t);
        if stop > 0.01 {
            let side = 18.0 * lerp(0.5, 1.0, stop) * trail_gel.scale;
            ui.painter().fill(
                Rect::from_center_size(center, Vec2::splat(side)),
                side * 0.28,
                Color::RED.fade(stop),
            );
        }

        // Between the discs: the pulse, the time and the wave.
        let alpha = ((t - 0.3) / 0.7).clamp(0.0, 1.0);
        if alpha > 0.01 {
            let writing = if navy.luma() < 0.5 { Color::WHITE } else { Color::gray(0.1) };
            let old = ui.opacity;
            ui.opacity = old * alpha;
            content(ui, lead_rest.translate(vec2((SPLIT_GAP + PAD) * split, 0.0)), trail_rest, bar, writing);
            ui.opacity = old;
        }
        if expanded {
            // The pulse and the time run on.
            ui.ctx.request_repaint();
        }
        ink
    }
}

/// The pulse, the time and the wave between the discs. The wave is fixed to
/// the stop button and fades out towards the time, so a bar that is still
/// widening uncovers more of it instead of squeezing it.
fn content(ui: &mut Ui, lead: Rect, trail: Rect, bar: PillBar<'_>, ink: Color) {
    let cy = lead.center().y;
    let right = trail.min.x - 12.0;
    let dot = lead.max.x + 16.0;
    if right - dot < 24.0 {
        return;
    }
    // Down to 0.35 and back, every 1.4 seconds.
    let phase = (ui.ctx.time / 1.4).fract() as f32;
    let pulse = 0.35 + 0.65 * (1.0 - 2.0 * phase).abs();
    ui.painter().fill(
        Rect::from_center_size(vec2(dot, cy), Vec2::splat(10.0)),
        Corner::Capsule,
        Color::RED.fade(pulse),
    );
    let secs = bar.seconds.max(0.0) as u64;
    let time = ui
        .layout_text(&format!("{}:{:02}", secs / 60, secs % 60), &TextStyle::new(17.0).weight(Weight::Bold));
    ui.painter().text(vec2(dot + 13.0, cy - time.size.y * 0.5), &time, ink);

    let left = dot + 13.0 + time.size.x.max(38.0) + 12.0;
    if right - left < WAVE_PITCH {
        return;
    }
    let count = ((right - left - WAVE_BAR) / WAVE_PITCH) as usize + 1;
    let recent = &bar.levels[bar.levels.len().saturating_sub(count)..];
    // Quiet voices still move the bars.
    let peak = recent.iter().copied().fold(0.08_f32, f32::max);
    let mut p = ui.painter();
    for i in 0..count {
        let x = right - WAVE_BAR * 0.5 - i as f32 * WAVE_PITCH;
        let level = recent.len().checked_sub(i + 1).map(|at| recent[at]);
        let h = (WAVE_HEIGHT * (0.12 + 0.88 * level.unwrap_or(0.0) / peak)).max(WAVE_BAR);
        let fade = smoothstep(left, left + 18.0, x) * if level.is_some() { 1.0 } else { 0.4 };
        p.fill(Rect::from_center_size(vec2(x, cy), vec2(WAVE_BAR, h)), Corner::Capsule, ink.fade(fade));
    }
}

/// The distance between the outer edges of the discs at `morph`. Past open
/// the capsule swells by at most 12 % of its travel, and no more than the
/// screen has `room` for; past closed it pinches a little.
fn width_at(morph: f32, idle: f32, full: f32, room: f32) -> f32 {
    let travel = full - idle;
    if morph > 1.0 {
        let most = (0.12 * travel).min(room.max(0.0));
        if most > 0.0 { full + most * (travel * (morph - 1.0) / most).tanh() } else { full }
    } else if morph < 0.0 {
        idle + travel * morph * 0.25
    } else {
        lerp(idle, full, morph)
    }
}

/// How the capsule is stretched at `morph`: a little flatter on the way,
/// flatter and longer as it swings past open, taller and narrower past closed.
fn jelly(morph: f32, stretch: f32) -> (f32, f32) {
    let t = morph.clamp(0.0, 1.0);
    let mid = 4.0 * t * (1.0 - t);
    let swell = (morph - 1.0).max(0.0);
    let pinch = (-morph).max(0.0);
    let x = (1.0 + (swell * 0.06 - pinch * 0.2) * stretch).clamp(0.92, 1.03);
    let y = (1.0 + (pinch * 0.15 - mid * 0.03 - swell * 0.22) * stretch).clamp(0.93, 1.06);
    (x, y)
}

/// `top` laid over `bottom`.
fn over(top: Color, bottom: Color) -> Color {
    let below = bottom.a * (1.0 - top.a);
    let a = top.a + below;
    if a <= 0.0 {
        return Color::TRANSPARENT;
    }
    let mix = |t: f32, b: f32| (t * top.a + b * below) / a;
    Color::rgba(mix(top.r, bottom.r), mix(top.g, bottom.g), mix(top.b, bottom.b), a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capsule_has_no_jump_from_end_to_end() {
        let mut last = width_at(-0.2, 112.0, 330.0, 40.0);
        let mut m = -0.2;
        while m < 1.2 {
            m += 0.001;
            let w = width_at(m, 112.0, 330.0, 40.0);
            assert!((w - last).abs() < 0.5, "jump at {m}: {last} to {w}");
            assert!(w >= last, "shrinks while opening at {m}");
            assert!(w <= 330.0 + 0.12 * 218.0);
            last = w;
        }
        assert_eq!(width_at(0.0, 112.0, 330.0, 40.0), 112.0);
        assert_eq!(width_at(1.0, 112.0, 330.0, 40.0), 330.0);
        // No room to swell: it stops at the bar.
        assert_eq!(width_at(1.1, 112.0, 330.0, -4.0), 330.0);
    }

    #[test]
    fn the_capsule_rests_unstretched() {
        assert_eq!(jelly(0.0, 1.0), (1.0, 1.0));
        assert_eq!(jelly(1.0, 1.0), (1.0, 1.0));
        assert_eq!(jelly(0.5, 0.0), (1.0, 1.0));
    }

    #[test]
    fn a_tint_over_solid_glass_stays_solid() {
        let paper = Color::WHITE;
        assert_eq!(over(Color::black(0.5), paper).a, 1.0);
        assert_eq!(over(Color::black(0.5), Color::TRANSPARENT), Color::black(0.5));
    }
}
