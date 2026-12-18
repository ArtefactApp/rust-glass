//! Physics for things dragged by a finger: a follower that tracks the finger
//! on a stiff spring and wobbles in its press, and squash and stretch by
//! velocity. Written for rust-glass after the behaviour of AndroidLiquidGlass
//! (Kyant0) and AndroidLiquidGlassView (Donny Yale); see NOTICE.

use crate::animation::Spring;
use crate::motion::{MotionStyle, spring};

/// Follows a dragged value: the value on a stiff spring, its velocity
/// smoothed, and a press with a scale whose width and height move on
/// different springs, so the dragged thing wobbles as it lifts and lands.
/// On release the press holds until the value is within 2.5 percent of the
/// range from its target, so the thing does not shrink before it lands.
#[derive(Clone, Copy, Debug, Default)]
pub struct DragFollower {
    /// The value.
    pub value: Spring,
    /// Its velocity in ranges per second, smoothed.
    pub velocity: Spring,
    /// 0 at rest, 1 while held.
    pub press: Spring,
    /// Scale of the width, from 1 at rest to the pressed scale.
    pub scale_x: Spring,
    /// Scale of the height.
    pub scale_y: Spring,
    held: bool,
}

impl DragFollower {
    /// Advances by `dt` towards `target` within a value range of `range`.
    /// `held` is true while the finger is down. Returns `true` while moving.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        target: f32,
        range: f32,
        held: bool,
        pressed_scale: f32,
        style: &MotionStyle,
        dt: f32,
    ) -> bool {
        let range = range.abs().max(1e-3);
        let before = self.value.value;
        let mut moving = self.value.step_within(target, spring(1.0, 1000.0), dt, range * 1e-4);
        let v = if dt > 0.0 { (self.value.value - before) / dt / range } else { 0.0 };
        moving |= self.velocity.step_within(v, spring(0.5, 300.0), dt, 1e-3);
        // Let go only once nearly landed.
        let near = (self.value.value - target).abs() <= range * 0.025;
        self.held = held || (self.held && !near);
        let on = self.held as u32 as f32;
        moving |= self.press.step(on, spring(1.0, 1000.0), dt);
        let scale = 1.0 + (pressed_scale - 1.0) * on;
        moving |= self.scale_x.step(scale, style.spring(0.6, 250.0), dt);
        moving |= self.scale_y.step(scale, style.spring(0.7, 250.0), dt);
        moving
    }
}

/// Squash and stretch by velocity: moving fast along an axis stretches
/// along it and narrows across it, and it springs back to round once the
/// movement stops.
#[derive(Clone, Copy, Debug, Default)]
pub struct SquashStretch {
    /// Scale of the width.
    pub x: Spring,
    /// Scale of the height.
    pub y: Spring,
    last: Option<(f64, f32, f32)>,
    moved_at: f64,
}

impl SquashStretch {
    /// Takes the position at `time` (seconds, positions in points) and
    /// advances by `dt`. `stretch` is the motion style's stretch setting.
    /// Returns `true` while it still changes.
    pub fn step(&mut self, time: f64, x: f32, y: f32, stretch: f32, style: &MotionStyle, dt: f32) -> bool {
        let (mut tx, mut ty) = (1.0, 1.0);
        match self.last {
            // A new movement after a pause starts from here.
            Some((t, lx, ly)) if time - t <= 0.1 && time > t => {
                let ms = ((time - t) * 1000.0) as f32;
                let (vx, vy) = ((x - lx) / ms, (y - ly) / ms);
                if vx != 0.0 || vy != 0.0 {
                    self.moved_at = time;
                }
                if time - self.moved_at <= 0.2 {
                    let k = 0.5 * stretch;
                    if vx.abs() >= vy.abs() {
                        (tx, ty) = (1.0 + vx.abs() * k, 1.0 - vx.abs() * k * 0.5);
                    } else {
                        (tx, ty) = (1.0 - vy.abs() * k * 0.5, 1.0 + vy.abs() * k);
                    }
                }
            }
            _ => {}
        }
        self.last = Some((time, x, y));
        let (tx, ty) = (tx.clamp(0.6, 1.4), ty.clamp(0.6, 1.4));
        let t = style.spring(0.35, 180.0);
        let mut moving = self.x.step(tx, t, dt);
        moving |= self.y.step(ty, t, dt);
        moving || time - self.moved_at <= 0.2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_follower_holds_its_press_until_it_lands() {
        let mut f = DragFollower::default();
        let m = MotionStyle::NORMAL;
        f.step(0.0, 100.0, true, 1.2, &m, 1.0 / 120.0);
        for _ in 0..60 {
            f.step(0.0, 100.0, true, 1.2, &m, 1.0 / 120.0);
        }
        assert!(f.press.value > 0.99);
        // Let go far from the target: still pressed while it travels.
        f.step(80.0, 100.0, false, 1.2, &m, 1.0 / 120.0);
        assert!(f.press.value > 0.9, "{}", f.press.value);
        for _ in 0..240 {
            f.step(80.0, 100.0, false, 1.2, &m, 1.0 / 120.0);
        }
        assert!(f.press.value < 0.01 && (f.scale_x.value - 1.0).abs() < 0.01);
    }

    #[test]
    fn fast_sideways_movement_stretches_wide() {
        let mut s = SquashStretch::default();
        let m = MotionStyle::NORMAL;
        let mut t = 0.0;
        for i in 0..20 {
            t += 1.0 / 120.0;
            s.step(t, i as f32 * 8.0, 0.0, 1.0, &m, 1.0 / 120.0);
        }
        assert!(s.x.value > 1.05 && s.y.value < 1.0, "{} {}", s.x.value, s.y.value);
        for _ in 0..120 {
            t += 1.0 / 120.0;
            s.step(t, 160.0, 0.0, 1.0, &m, 1.0 / 120.0);
        }
        assert!((s.x.value - 1.0).abs() < 0.01);
    }
}
