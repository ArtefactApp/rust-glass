//! The press of glass controls: the surface swells under the finger, leans
//! towards a finger that drags, jiggles like jelly when let go, lights up
//! under the finger and blooms when held. Flat surfaces (rows, cards, tiles)
//! sink a little instead, see [`flat_press`].
//!
//! Every value runs on its own spring, designed as in Compose and scaled by
//! the user's [`MotionStyle`](crate::motion::MotionStyle).

use crate::animation::{Spring, Spring2d, Tuning};
use crate::context::{Context, Id, Response};
use crate::geometry::{Rect, Vec2, vec2};
use crate::material::Glass;
use crate::motion::{MotionStyle, fluid, glass, spring};

/// Returns how far an elastic edge gives when pulled by `distance`. The
/// result approaches `limit` but never reaches it.
pub fn rubber_band(distance: f32, limit: f32) -> f32 {
    let a = distance.abs() * 0.55;
    distance.signum() * (1.0 - 1.0 / (a / limit + 1.0)) * limit
}

/// How long a finger rests before a long press blooms, in seconds.
pub const LONG_PRESS: f64 = 0.400;
/// How far a finger may move before a long press is cancelled, in points.
pub const TOUCH_SLOP: f32 = 8.0;
/// Velocity kick of the wobble when the finger goes down.
const KICK_DOWN: f32 = -10.0;
/// Velocity kick of the wobble when the finger lifts, times the wobble
/// setting and how far the press had gone.
const KICK_UP: f32 = 34.0;

#[derive(Clone, Copy, Default)]
struct PressState {
    press: Spring,
    /// The finger's offset from where it went down.
    pos: Spring2d,
    wobble: Spring,
    glow: Spring,
    expand: Spring,
    bloom_glow: Spring,
    hover: Spring,
    /// Where the light under the finger is, from the center of the control.
    glow_at: Vec2,
    /// When the finger went down.
    down_at: f64,
    /// Pressed as far as the eye is concerned: at least the minimum press.
    held: bool,
    /// The long press bloomed during this press.
    bloomed: bool,
    /// Moved too far for a long press.
    cancelled: bool,
    /// Coming to rest quickly and without a swing, under an overlay.
    settling: bool,
    /// The finger lifted on the control: a press that a scroll took away
    /// lets go at once instead of playing the minimum press.
    lifted: bool,
}

/// The press of a control in this frame. Use it for your own controls.
///
/// ```
/// # use rust_glass::prelude::*;
/// # use rust_glass::widgets::press::PressEffect;
/// # fn f(ui: &mut Ui) {
/// let response = ui.allocate_response(vec2(44.0, 44.0), Sense::Click);
/// let press = PressEffect::update(ui.ctx, &response, 1.0);
/// let fill = ui.surface.fill_color();
/// ui.painter().fill(press.rect, Corner::Capsule, fill);
/// # }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct PressEffect {
    /// Where to draw the surface. It equals the widget rectangle at rest.
    pub rect: Rect,
    /// Scale for the content, so it grows with the surface without shaking.
    pub scale: f32,
    /// How far the press has gone, from 0 to about 1.
    pub amount: f32,
    /// For fills and menu rows. Glass itself does not react to hover.
    pub hover: f32,
    /// Rotation for the highlights while pulled sideways, in radians.
    pub bend: f32,
    /// Light under the finger: position and strength. It rises at once and
    /// fades after the release.
    pub glow: Option<(Vec2, f32)>,
    /// Radius of that light, in points.
    pub glow_radius: f32,
    /// Even white wash while pressed.
    pub wash: f32,
    /// How far a long press has bloomed, from 0 to about 1.
    pub bloom: f32,
    /// The long press bloomed past half: a click is not a tap any more.
    pub bloomed: bool,
}

impl PressEffect {
    /// Updates the press of the widget behind `r`. `strength` scales the
    /// motion, 0 turns it off. No long press.
    pub fn update(ctx: &mut Context, r: &Response, strength: f32) -> PressEffect {
        Self::update_with(ctx, r, strength, false)
    }

    /// Like [`Self::update`]; with `long_press` a finger that rests blooms
    /// the control and plays [`Feel::Bloom`](crate::haptics::Feel::Bloom).
    pub fn update_with(ctx: &mut Context, r: &Response, strength: f32, long_press: bool) -> PressEffect {
        let m = ctx.motion();
        Self::update_styled(ctx, r, strength, long_press, m)
    }

    /// Like [`Self::update`], in the motion style `m` whatever style the user
    /// chose, for a control that plays one motion in every style.
    pub(crate) fn update_in(ctx: &mut Context, r: &Response, strength: f32, m: MotionStyle) -> PressEffect {
        Self::update_styled(ctx, r, strength, false, m)
    }

    fn update_styled(
        ctx: &mut Context,
        r: &Response,
        strength: f32,
        long_press: bool,
        m: MotionStyle,
    ) -> PressEffect {
        let mut s: PressState = ctx.get(r.id);
        let (dt, now) = (ctx.dt, ctx.time);
        let rest = r.rect;
        let (w, h) = (rest.width().max(1.0), rest.height().max(1.0));
        let motion = if ctx.theme.reduce_motion { 0.0 } else { strength };

        if r.pressed {
            s.down_at = now;
            s.held = true;
            s.bloomed = false;
            s.cancelled = false;
            s.settling = false;
            s.lifted = false;
            s.pos.set(Vec2::ZERO);
            s.wobble.velocity += KICK_DOWN;
            if let Some(p) = r.pointer {
                s.glow_at = p - rest.center();
            }
        }
        s.lifted |= r.released;
        // A tap shorter than the minimum press still plays all of it.
        let short = s.held && !r.held && s.lifted && now - s.down_at < glass::MIN_PRESS;
        if short {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                glass::MIN_PRESS - (now - s.down_at) + 0.001,
            ));
        }
        let held = (r.held || short) && !s.settling;
        if s.held && !held {
            s.held = false;
            s.wobble.velocity += KICK_UP * m.wobble() * s.press.value.max(0.0);
        }

        // The long press: a finger that rests, and does not wander off.
        let offset = match (r.held, r.pointer) {
            (true, Some(p)) => p - ctx.input.press_origin,
            _ => Vec2::ZERO,
        };
        if long_press && r.held && !s.bloomed && !s.cancelled {
            if offset.length() > TOUCH_SLOP {
                s.cancelled = true;
            } else if now - s.down_at >= LONG_PRESS {
                s.bloomed = true;
                ctx.haptic(crate::haptics::Feel::Bloom);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                    LONG_PRESS - (now - s.down_at) + 0.001,
                ));
            }
        }
        let blooming = held && s.bloomed;

        // Under an overlay everything comes to rest, critically damped.
        let settle = spring(1.0, 1400.0);
        let (settling, reduce) = (s.settling, ctx.theme.reduce_motion);
        let calm = |tu: Tuning| if reduce { Tuning::new(tu.response.min(0.25), 1.0) } else { tu };
        let theirs = ctx.theme.legacy_glass;
        let t = |d: f32, k: f32| match (settling, theirs) {
            (true, _) => settle,
            // Legacy glass springs as theirs: damping 0.5, stiffness 300.
            (false, true) => calm(spring(0.5, 300.0)),
            (false, false) => calm(m.spring(d, k)),
        };
        let fixed = |k: f32| if settling { settle } else { calm(m.spring_fixed(1.0, k)) };
        let mut moving =
            s.press.step(held as u32 as f32, if held { t(0.66, 620.0) } else { t(0.50, 380.0) }, dt);
        if r.held && !s.settling {
            s.pos.set(offset);
        } else {
            moving |= s.pos.step_within(Vec2::ZERO, t(0.52, 360.0), dt, 0.01);
        }
        moving |= s.wobble.step_within(0.0, t(0.42, 420.0), dt, 0.01);
        moving |= s.glow.step(held as u32 as f32, fixed(if held { 900.0 } else { 380.0 }), dt);
        moving |=
            s.expand.step(blooming as u32 as f32, if blooming { t(0.52, 340.0) } else { t(0.46, 420.0) }, dt);
        moving |= s.bloom_glow.step(blooming as u32 as f32, fixed(if blooming { 900.0 } else { 380.0 }), dt);
        moving |= s.hover.step(r.hovered as u32 as f32, Tuning::SNAP, dt);
        if r.held
            && let Some(p) = r.pointer
        {
            // The light follows the finger, staying on the control.
            let half = rest.size() * 0.5;
            s.glow_at = (p - rest.center()).max(-half).min(half);
        }
        if s.settling && !moving {
            s.settling = false;
        }
        if moving {
            ctx.request_repaint();
        }
        ctx.set(r.id, s);

        let legacy = ctx.theme.legacy_glass && h <= 72.0;
        // The swell, the lean towards a dragging finger and the jelly.
        let (press_k, stretch_k) = (m.press() * motion, m.stretch() * motion);
        let press = s.press.value;
        let bloom = s.expand.value * (14.0 * m.bloom() * motion / w.max(h)).min(0.12 * m.bloom() * motion);
        let scale = 1.0 + 4.0 * press_k / h * press + bloom;
        let o = s.pos.value();
        let k = 0.05 * stretch_k;
        let side = w.min(h);
        // A dragging finger pulls the glass along and stretches it, a lot at
        // first and then less and less, up to a limit, as iOS's glass does:
        // the same give near the finger, never a control dragged out of shape.
        let lean_max = (0.18 * side * stretch_k).clamp(1.0, 12.0);
        let lean = vec2(lean_max * (k * o.x / lean_max).tanh(), lean_max * (k * o.y / lean_max).tanh());
        let max_drag = 4.0 * stretch_k / h;
        let angle = o.y.atan2(o.x);
        let wobble = s.wobble.value * motion;
        let wobble_x = wobble * (2.5 / w).min(0.045);
        let wobble_y = wobble * (2.5 / h).min(0.045);
        let long_side = w.max(h);
        let stretch_max = (0.06 * stretch_k).max(1e-4);
        let limit = |x: f32| stretch_max * (x / stretch_max).tanh();
        let scale_x =
            scale + limit(max_drag * (angle.cos() * o.x / long_side).abs() * (w / h).min(1.0)) + wobble_x;
        let scale_y =
            scale + limit(max_drag * (angle.sin() * o.y / long_side).abs() * (h / w).min(1.0)) - wobble_y;
        // Released, a control never draws smaller than at rest: the press
        // springing back past it and the jelly dip are cut at rest size,
        // their swell above it stays.
        let (scale_x, scale_y) = if held { (scale_x, scale_y) } else { (scale_x.max(1.0), scale_y.max(1.0)) };
        let (lean, scale_x, scale_y) = if legacy {
            let lean = vec2(side * (0.05 * o.x / side).tanh(), side * (0.05 * o.y / side).tanh());
            let grow = 1.0 + 4.0 / h * press;
            // Bounded: a long drag (or a scroll begun here) must not pull it into a tall pill.
            let x = grow + 4.0 / h * (angle.cos() * o.x / long_side).abs().min(1.0) * (w / h).min(1.0);
            let y = grow + 4.0 / h * (angle.sin() * o.y / long_side).abs().min(1.0) * (h / w).min(1.0);
            (lean, x, y)
        } else {
            (lean, scale_x, scale_y)
        };
        let rect = Rect::from_center_size(rest.center() + lean, vec2(w * scale_x, h * scale_y));
        let active = moving || held || s.press.value.abs() > 1e-4;

        let bloom_glow = s.bloom_glow.value.clamp(0.0, 1.0);
        let glow = s.glow.value.clamp(0.0, 1.0);
        let light = if legacy { 0.15 * press.clamp(0.0, 1.0) } else { 0.15 * glow + 0.10 * bloom_glow };
        let stretch_at = vec2(rect.width() / w, rect.height() / h);
        PressEffect {
            // Exact at rest, so edges stay on whole pixels.
            rect: if active { rect } else { rest },
            // Content follows the swell, not the jelly.
            scale: if legacy { 1.0 + 4.0 / h * press.max(0.0) } else { 1.0 + (scale - 1.0).max(0.0) * 0.6 },
            amount: press,
            hover: s.hover.value,
            bend: (lean.x * 0.018).clamp(-0.4, 0.4),
            glow: (light > 0.002 && strength > 0.0).then(|| {
                (rect.center() + vec2(s.glow_at.x * stretch_at.x, s.glow_at.y * stretch_at.y), light)
            }),
            glow_radius: side * if legacy { 1.5 } else { 1.5 + 0.5 * bloom_glow },
            wash: match (strength > 0.0, legacy) {
                (false, _) => 0.0,
                (true, true) => 0.08 * press.clamp(0.0, 1.0),
                (true, false) => 0.08 * glow + 0.05 * bloom_glow,
            },
            bloom: s.expand.value,
            bloomed: s.bloomed && s.expand.value >= 0.5,
        }
    }

    /// Brings the press of `id` to rest quickly and without a swing, as when
    /// the control opens a menu or sheet over itself, so the scene under the
    /// overlay stops redrawing.
    pub fn settle(ctx: &mut Context, id: Id) {
        let mut s: PressState = ctx.get(id);
        s.settling = true;
        s.held = false;
        s.bloomed = false;
        ctx.set(id, s);
        ctx.request_repaint();
    }

    /// Applies the effect to the glass of the widget.
    pub fn apply(&self, glass: &mut Glass) {
        let press = self.amount.max(0.0);
        glass.brightness = self.wash;
        glass.glow = self.glow;
        glass.glow_radius = Some(self.glow_radius);
        glass.light_bend = self.bend;
        glass.material.refraction *= 1.0 + 0.25 * press;
        glass.material.shadow *= 1.0 + 0.35 * press;
    }
}

#[derive(Clone, Copy, Default)]
struct FlatState {
    scale: Spring,
    down_at: f64,
    held: bool,
}

/// The press of a flat surface (a row, a card, a tile, a chip): it sinks to
/// 0.97 and comes back softly, without the jelly of glass. Returns the
/// scale to draw it at. The press lasts at least the minimum press.
pub fn flat_press(ctx: &mut Context, r: &Response) -> f32 {
    let mut s: FlatState = ctx.get(r.id);
    let now = ctx.time;
    if r.pressed {
        s.down_at = now;
        s.held = true;
    }
    let short = s.held && !r.held && now - s.down_at < glass::MIN_PRESS;
    if short {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(
            glass::MIN_PRESS - (now - s.down_at) + 0.001,
        ));
    }
    let held = r.held || short;
    if !held {
        s.held = false;
    }
    let target = if held && !ctx.theme.reduce_motion { fluid::PRESSED_SCALE } else { 1.0 };
    if s.scale.step_within(target, if held { fluid::press_in() } else { fluid::press_out() }, ctx.dt, 0.0005)
    {
        ctx.request_repaint();
    }
    ctx.set(r.id, s);
    s.scale.value
}

/// Snaps the flat press of `id` back at once, as when a long press opens a
/// sheet over the surface.
pub fn flat_rest(ctx: &mut Context, id: Id) {
    ctx.set(id, FlatState { scale: Spring::new(1.0), ..Default::default() });
}
