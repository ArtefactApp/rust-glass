//! Gestures of two fingers, the zoom of a touchpad or of ctrl and the wheel,
//! and widgets that claim a press from scroll areas.

use super::{Context, Hit, Id, Response, TOUCH_SLOP};
use crate::geometry::{Rect, Vec2, vec2};
use crate::input::TouchPhase;

/// How much one point of wheel movement with ctrl held zooms, as the log of
/// the factor: a notch of the wheel (56 points) zooms by about 10 percent.
const WHEEL_ZOOM: f32 = 0.0017;

/// Fingers closer than this, in points, give no scale or rotation: the
/// numbers would only be noise.
const MIN_SPAN: f32 = 1.0;

/// Where a pinch is in its course, see [`Pinch::phase`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinchPhase {
    /// The second finger went down this frame. Nothing moved yet.
    Started,
    /// The fingers are down, moving or not. A zoom of the touchpad or the
    /// wheel is always `Moved`.
    Moved,
    /// A finger lifted or was cancelled this frame. The movement up to the
    /// lift is in this frame's numbers; the next frame has no pinch.
    Ended,
}

/// One frame of a pinch, from [`Context::pinch`]: how two fingers, a touchpad
/// gesture or ctrl and the wheel moved, scaled and turned what they hold.
/// Positions are in points on screen.
///
/// A point the fingers held at `p` last frame is now at [`Pinch::apply`]`(p)`:
/// scaled by `scale_delta` and turned by `rotation_delta` about `center`,
/// then moved by `pan_delta`.
///
/// ```
/// # use rust_glass::prelude::*;
/// # use rust_glass::context::Pinch;
/// // A canvas shown at `offset + zoom * p` for a point `p` of its content.
/// fn follow(p: &Pinch, zoom: &mut f32, offset: &mut Vec2) {
///     *zoom *= p.scale_delta;
///     *offset = p.apply(*offset);
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinch {
    /// The factor the distance between the fingers changed by this frame.
    /// Over 1 the fingers spread apart (zoom in).
    pub scale_delta: f32,
    /// How far the line between the fingers turned this frame, in radians,
    /// clockwise on screen.
    pub rotation_delta: f32,
    /// How far the middle of the fingers moved this frame.
    pub pan_delta: Vec2,
    /// The middle of the fingers last frame: the point the scale and the
    /// rotation are about. For the touchpad and the wheel, the pointer.
    pub center: Vec2,
    /// Where the pinch is in its course.
    pub phase: PinchPhase,
    /// Two fingers on a touch screen (`true`), or a touchpad gesture or the
    /// wheel (`false`).
    pub touch: bool,
}

impl Pinch {
    /// A pinch that changes nothing, about `center`.
    pub fn still(center: Vec2, phase: PinchPhase) -> Self {
        Self { scale_delta: 1.0, rotation_delta: 0.0, pan_delta: Vec2::ZERO, center, phase, touch: true }
    }

    /// The pinch of two fingers that moved from `a0` and `b0` to `a1` and
    /// `b1`.
    pub fn between(a0: Vec2, b0: Vec2, a1: Vec2, b1: Vec2) -> Self {
        let c0 = (a0 + b0) * 0.5;
        let c1 = (a1 + b1) * 0.5;
        let (d0, d1) = (b0 - a0, b1 - a1);
        let (l0, l1) = (d0.length(), d1.length());
        let (scale, turn) = if l0 >= MIN_SPAN && l1 >= MIN_SPAN {
            let mut turn = d1.y.atan2(d1.x) - d0.y.atan2(d0.x);
            // The short way round.
            if turn > std::f32::consts::PI {
                turn -= std::f32::consts::TAU;
            } else if turn < -std::f32::consts::PI {
                turn += std::f32::consts::TAU;
            }
            (l1 / l0, turn)
        } else {
            (1.0, 0.0)
        };
        Self {
            scale_delta: scale,
            rotation_delta: turn,
            pan_delta: c1 - c0,
            center: c0,
            phase: PinchPhase::Moved,
            touch: true,
        }
    }

    /// Where a point that was at `p` last frame is now: scaled and turned
    /// about [`Self::center`], then moved by [`Self::pan_delta`].
    pub fn apply(&self, p: Vec2) -> Vec2 {
        let d = p - self.center;
        let (s, c) = self.rotation_delta.sin_cos();
        let turned = vec2(d.x * c - d.y * s, d.x * s + d.y * c);
        self.center + self.pan_delta + turned * self.scale_delta
    }

    /// Where a point that is at `p` now was last frame: the inverse of
    /// [`Self::apply`].
    pub fn unapply(&self, p: Vec2) -> Vec2 {
        let d = (p - self.center - self.pan_delta) / self.scale_delta.max(1e-6);
        let (s, c) = (-self.rotation_delta).sin_cos();
        self.center + vec2(d.x * c - d.y * s, d.x * s + d.y * c)
    }
}

/// Two fingers that pinch a region.
#[derive(Clone, Copy, Debug)]
pub(super) struct Gesture {
    /// The region they pinch.
    owner: Id,
    /// The fingers, by id.
    fingers: [u64; 2],
    /// This frame's movement.
    now: Pinch,
}

impl Context {
    /// Notes when the press began and whether it strayed from there, for
    /// [`Self::claim_after_long_press`].
    pub(super) fn update_press(&mut self) {
        if self.input.pressed {
            self.press_time = self.time;
            self.press_strayed = false;
        }
        if self.input.down
            && self.input.pointer.is_some_and(|p| (p - self.input.press_origin).length() > TOUCH_SLOP)
        {
            self.press_strayed = true;
        }
    }

    /// Follows the gestures of the frame: two fingers that pinch a region,
    /// and a zoom of the touchpad or of ctrl and the wheel over one.
    pub(super) fn update_gestures(&mut self) {
        self.wheel_pinch = None;
        if self.gesture.is_some_and(|g| g.now.phase == PinchPhase::Ended) {
            self.gesture = None;
        }
        if let Some(g) = &mut self.gesture {
            let a = self.input.finger(g.fingers[0]).copied();
            let b = self.input.finger(g.fingers[1]).copied();
            g.now = match (a, b) {
                (Some(a), Some(b)) if a.is_down() && b.is_down() => {
                    Pinch::between(a.prev, b.prev, a.pos, b.pos)
                }
                // A lift still delivers the movement up to it.
                (Some(a), Some(b))
                    if a.phase != TouchPhase::Cancelled && b.phase != TouchPhase::Cancelled =>
                {
                    let mut p = Pinch::between(a.prev, b.prev, a.pos, b.pos);
                    p.phase = PinchPhase::Ended;
                    p
                }
                // Cancelled by the system, or the window lost focus: it ends
                // where it was.
                _ => {
                    let at = g.now.center + g.now.pan_delta;
                    Pinch::still(at, PinchPhase::Ended)
                }
            };
            self.take_press();
        } else if self.claimed.is_none() {
            let mut down = self.input.fingers.iter().filter(|f| f.is_down());
            if let (Some(a), Some(b)) = (down.next().copied(), down.next().copied())
                && let Some(owner) = self.pinch_target(&[a.pos, b.pos])
            {
                self.gesture = Some(Gesture {
                    owner,
                    fingers: [a.id, b.id],
                    now: Pinch::still((a.pos + b.pos) * 0.5, PinchPhase::Started),
                });
                self.take_press();
            }
        }

        // The touchpad zooms the region under the pointer. Ctrl and the
        // wheel do too, and then nothing scrolls.
        let ctrl_wheel = self.input.modifiers.ctrl && self.input.scroll.y != 0.0;
        if (self.input.zoom != 1.0 || self.input.rotate != 0.0 || ctrl_wheel)
            && let Some(p) = self.input.pointer
            && let Some(owner) = self.pinch_target(&[p])
        {
            let mut zoom = self.input.zoom;
            if ctrl_wheel {
                zoom *= (self.input.scroll.y * WHEEL_ZOOM).exp();
                self.input.scroll = Vec2::ZERO;
                self.scroll_target = [None; 2];
            }
            let pinch = Pinch {
                scale_delta: zoom,
                rotation_delta: self.input.rotate,
                pan_delta: Vec2::ZERO,
                center: p,
                phase: PinchPhase::Moved,
                touch: false,
            };
            self.wheel_pinch = Some((owner, pinch));
            self.repaint = true;
        }
    }

    /// A gesture holds the fingers: no widget keeps the press and no scroll
    /// area follows the finger.
    fn take_press(&mut self) {
        self.active = None;
        self.pan = None;
        self.fling = None;
        self.hovered = None;
        self.repaint = true;
    }

    /// The topmost region taking pinches that holds all of `points`, unless
    /// something on a layer above it is under one of them.
    fn pinch_target(&self, points: &[Vec2]) -> Option<Id> {
        let key = |h: &Hit| {
            let l = &self.layers[h.layer];
            (l.order, l.z)
        };
        let mut best: Option<((crate::context::Order, u64), usize, Id)> = None;
        for (i, h) in self.prev_hits.iter().enumerate() {
            if h.pinch && points.iter().all(|p| h.rect.contains(*p)) {
                let k = key(h);
                if best.is_none_or(|b| (k, i) > (b.0, b.1)) {
                    best = Some((k, i, h.id));
                }
            }
        }
        let (k, _, id) = best?;
        let covered = self
            .prev_hits
            .iter()
            .any(|h| !h.pinch && key(h) > k && points.iter().any(|p| h.rect.contains(*p)));
        (!covered).then_some(id)
    }

    /// Makes `rect` on `layer` a region that two fingers pinch, and returns
    /// this frame's pinch of it. A touchpad's pinch and ctrl with the wheel
    /// over it zoom it too.
    ///
    /// Two fingers that go down in the region, nothing on a layer above
    /// covering them, start a pinch: it takes the press from the widget under
    /// the first finger, which then neither clicks nor drags, and from any
    /// scroll area, which stops following the finger. It lasts until one of
    /// the two fingers lifts; that frame's pinch has
    /// [`PinchPhase::Ended`]. The widgets in the region still get one finger
    /// as before, such as a canvas that pans with a [`Sense::Drag`](crate::Sense::Drag).
    ///
    /// Call it every frame the region is shown; a pinch can start once it
    /// was shown for a frame.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn f(ctx: &mut Context, rect: Rect, layer: usize, zoom: &mut f32, offset: &mut Vec2) {
    /// if let Some(p) = ctx.pinch(Id::new("canvas"), rect, layer) {
    ///     *zoom = (*zoom * p.scale_delta).clamp(0.25, 8.0);
    ///     *offset = p.apply(*offset);
    /// }
    /// # }
    /// ```
    pub fn pinch(&mut self, id: Id, rect: Rect, layer: usize) -> Option<Pinch> {
        if self.hidden > 0 {
            return None;
        }
        if rect.is_positive() {
            let shown = rect.translate(self.layer_offset(layer));
            self.hits.push(Hit {
                id,
                rect: shown,
                real: shown,
                layer,
                sense: super::Sense::Hover,
                scroll: 0,
                sideways: false,
                pinch: true,
            });
        }
        if let Some(g) = &self.gesture
            && g.owner == id
        {
            return Some(g.now);
        }
        self.wheel_pinch.filter(|w| w.0 == id).map(|w| w.1)
    }

    /// Returns `true` while two fingers pinch a region, so the press of a
    /// widget is not its own.
    pub fn pinching(&self) -> bool {
        self.gesture.is_some()
    }

    /// Claims the press of `id`, the widget being pressed, from scroll areas
    /// and pinches: a finger that moves now drags the widget instead of
    /// scrolling the area around it, and a second finger does not pinch.
    /// The widget keeps [`Response::held`] and [`Response::delta`] until the
    /// finger lifts, and the press no longer clicks. Returns `false`, and
    /// claims nothing, when `id` is not pressed or the finger already
    /// scrolls or pinches.
    ///
    /// Most widgets want [`Self::claim_after_long_press`].
    pub fn claim_touch(&mut self, id: Id) -> bool {
        if self.active != Some(id) || !self.input.down || self.gesture.is_some() {
            return false;
        }
        if self.claimed == Some(id) {
            return true;
        }
        if let Some(pan) = &mut self.pan {
            if pan.axis.is_some() {
                return false;
            }
            pan.blocked = true;
        }
        self.claimed = Some(id);
        self.repaint = true;
        true
    }

    /// Claims the press of `r`'s widget with [`Self::claim_touch`] once it
    /// was held still for a long press
    /// ([`LONG_PRESS`](crate::widgets::press::LONG_PRESS)), and returns
    /// `true` in that frame. Before that the finger still scrolls. Use it to
    /// pick up an item of a scrolling list to move it.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn f(ui: &mut Ui, rect: Rect, moving: &mut bool, y: &mut f32) {
    /// let id = ui.make_id("row");
    /// let r = ui.interact(id, rect, Sense::Click);
    /// if ui.ctx.claim_after_long_press(&r) {
    ///     *moving = true;
    ///     ui.ctx.haptic(Feel::Bloom);
    /// }
    /// if *moving {
    ///     *y += r.delta.y;
    ///     if !r.held {
    ///         *moving = false;
    ///     }
    /// }
    /// # }
    /// ```
    pub fn claim_after_long_press(&mut self, r: &Response) -> bool {
        if !r.held || self.claimed == Some(r.id) || self.press_strayed || self.gesture.is_some() {
            return false;
        }
        if self.pan.as_ref().is_some_and(|p| p.axis.is_some()) {
            return false;
        }
        let held = self.time - self.press_time;
        let long = crate::widgets::press::LONG_PRESS;
        if held >= long {
            return self.claim_touch(r.id);
        }
        self.request_repaint_after(std::time::Duration::from_secs_f64(long - held + 0.001));
        false
    }

    /// Returns `true` while `id` holds a press it claimed with
    /// [`Self::claim_touch`], including the frame the finger lifts.
    pub fn is_claimed(&self, id: Id) -> bool {
        self.claimed == Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < 1e-3
    }

    #[test]
    fn spread_doubles_about_the_middle() {
        let p = Pinch::between(vec2(90.0, 100.0), vec2(110.0, 100.0), vec2(80.0, 100.0), vec2(120.0, 100.0));
        assert!((p.scale_delta - 2.0).abs() < 1e-5);
        assert!(p.rotation_delta.abs() < 1e-6);
        assert!(close(p.pan_delta, Vec2::ZERO));
        assert!(close(p.apply(vec2(100.0, 100.0)), vec2(100.0, 100.0)));
        assert!(close(p.apply(vec2(110.0, 100.0)), vec2(120.0, 100.0)));
    }

    #[test]
    fn fingers_stay_on_what_they_hold() {
        // Spread, turn and move at once: each finger keeps its point.
        let (a0, b0) = (vec2(10.0, 20.0), vec2(50.0, 40.0));
        let (a1, b1) = (vec2(30.0, 10.0), vec2(40.0, 90.0));
        let p = Pinch::between(a0, b0, a1, b1);
        assert!(close(p.apply(a0), a1));
        assert!(close(p.apply(b0), b1));
        assert!(close(p.unapply(a1), a0));
    }

    #[test]
    fn turning_takes_the_short_way() {
        // From pointing left, just above, to pointing left, just below.
        let c = vec2(0.0, 0.0);
        let p = Pinch::between(c, vec2(-10.0, -0.1), c, vec2(-10.0, 0.1));
        assert!(p.rotation_delta.abs() < 0.05, "{}", p.rotation_delta);
    }
}
