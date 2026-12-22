//! Motion settings and the named springs and tweens of the interface.
//!
//! Springs are designed the way Jetpack Compose writes them, as a damping
//! ratio and a stiffness (mass 1), and turned into a [`Tuning`] with
//! [`spring`]. The user's [`MotionStyle`] scales the designed numbers every
//! time a tuning is made, so changing the style takes effect at once.
//!
//! Glass bounces only in what is drawn (scale, translation, a shape's size),
//! never in opacity or color, which use [`glass::settle`].

use crate::animation::Tuning;

/// Turns a spring designed as a damping ratio and a stiffness (mass 1) into a
/// [`Tuning`]: the response is the period of the undamped spring,
/// `2π / √stiffness`.
pub fn spring(damping_ratio: f32, stiffness: f32) -> Tuning {
    Tuning::new(std::f32::consts::TAU / stiffness.max(1.0).sqrt(), damping_ratio)
}

/// How bouncy, quick and lively motion is: the user's setting. It multiplies
/// the designed physics; [`MotionStyle::NORMAL`] is the design exactly.
///
/// Persist it under keys of your choice; the fields are plain numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionStyle {
    /// 0.5 is the design; higher overshoots more.
    pub bounce: f32,
    /// Multiplies stiffness: higher is quicker.
    pub speed: f32,
    /// How far a control swells under the finger.
    pub press: f32,
    /// How much a glass button jiggles when released.
    pub wobble: f32,
    /// How far glass leans towards a dragging finger.
    pub stretch: f32,
    /// How much a long-pressed control grows.
    pub bloom: f32,
}

impl Default for MotionStyle {
    fn default() -> Self {
        Self::BOUNCY
    }
}

impl MotionStyle {
    /// Barely swings; for people who find motion distracting.
    pub const CALM: MotionStyle =
        MotionStyle { bounce: 0.20, speed: 1.45, press: 0.60, wobble: 0.0, stretch: 0.50, bloom: 0.50 };
    /// The design exactly.
    pub const NORMAL: MotionStyle =
        MotionStyle { bounce: 0.50, speed: 1.0, press: 1.0, wobble: 1.0, stretch: 1.0, bloom: 1.0 };
    /// A little livelier than the design. The default.
    pub const BOUNCY: MotionStyle =
        MotionStyle { bounce: 0.75, speed: 0.92, press: 1.30, wobble: 1.60, stretch: 1.20, bloom: 1.20 };
    /// Swings three or four times, like jelly.
    pub const JELLY: MotionStyle =
        MotionStyle { bounce: 0.95, speed: 0.82, press: 1.60, wobble: 2.20, stretch: 1.50, bloom: 1.50 };
    /// The presets by name, for a picker.
    pub const PRESETS: [(&'static str, MotionStyle); 4] =
        [("Calm", Self::CALM), ("Normal", Self::NORMAL), ("Bouncy", Self::BOUNCY), ("Jelly", Self::JELLY)];

    /// The damping ratio a designed one plays at.
    pub fn damping(&self, designed: f32) -> f32 {
        (designed * (1.0 + (0.5 - self.bounce) * 1.2)).clamp(0.12, 0.98)
    }

    /// The stiffness a designed one plays at.
    pub fn stiffness(&self, designed: f32) -> f32 {
        designed * self.speed.clamp(0.4, 2.5)
    }

    /// A designed spring as this style plays it.
    pub fn spring(&self, damping_ratio: f32, stiffness: f32) -> Tuning {
        spring(self.damping(damping_ratio), self.stiffness(stiffness))
    }

    /// A designed spring whose damping is fixed, such as one that must never
    /// bounce: only its stiffness follows the style.
    pub fn spring_fixed(&self, damping_ratio: f32, stiffness: f32) -> Tuning {
        spring(damping_ratio, self.stiffness(stiffness))
    }

    /// [`Self::press`] within its range.
    pub fn press(&self) -> f32 {
        self.press.clamp(0.0, 2.5)
    }
    /// [`Self::wobble`] within its range.
    pub fn wobble(&self) -> f32 {
        self.wobble.clamp(0.0, 3.0)
    }
    /// [`Self::stretch`] within its range.
    pub fn stretch(&self) -> f32 {
        self.stretch.clamp(0.0, 2.5)
    }
    /// [`Self::bloom`] within its range.
    pub fn bloom(&self) -> f32 {
        self.bloom.clamp(0.0, 2.5)
    }
}

/// The springs of glass. Each takes the motion style, so a tuning is made
/// from the designed numbers every time.
pub mod glass {
    use super::{MotionStyle, spring};
    use crate::animation::Tuning;

    /// Rest threshold of a 0..1 progress of glass motion. The usual 0.01
    /// visibly cuts a tall menu's last swing short.
    pub const REST: f32 = 0.0005;
    /// Rest threshold of [`morph_close`].
    pub const MORPH_CLOSE_REST: f32 = 0.01;
    /// Rest threshold of [`morph_chosen`]: the chosen row's action waits for
    /// it, so it stops as soon as it looks landed.
    pub const MORPH_CHOSEN_REST: f32 = 0.03;
    /// A tap shorter than this, in seconds, still plays the whole press.
    pub const MIN_PRESS: f64 = 0.090;

    /// Opacity and color: never bounces.
    pub fn settle(m: &MotionStyle) -> Tuning {
        m.spring_fixed(1.0, 1500.0)
    }
    /// A menu's width unfolding.
    pub fn unfold(m: &MotionStyle) -> Tuning {
        m.spring(0.68, 420.0)
    }
    /// A menu's height, a beat behind its width.
    pub fn unfold_lag(m: &MotionStyle) -> Tuning {
        m.spring(0.60, 340.0)
    }
    /// Capsules, chevrons, thumbs, dialogs and toasts springing open.
    pub fn morph(m: &MotionStyle) -> Tuning {
        m.spring(0.58, 420.0)
    }
    /// A small thing popping in.
    pub fn pop(m: &MotionStyle) -> Tuning {
        m.spring(0.45, 500.0)
    }
    /// A popover folding back into its button; lands without a step.
    pub fn fold(m: &MotionStyle) -> Tuning {
        m.spring_fixed(1.0, 900.0)
    }
    /// A pill growing.
    pub fn shape(m: &MotionStyle) -> Tuning {
        spring(m.damping(0.60).max(0.46), m.stiffness(105.0))
    }
    /// A pill shrinking.
    pub fn shape_back(m: &MotionStyle) -> Tuning {
        spring(m.damping(0.62).max(0.46), m.stiffness(125.0))
    }
    /// The morph menu opening: drip, spread, pour and jelly on one spring.
    pub fn morph_open(m: &MotionStyle) -> Tuning {
        spring(m.damping(0.60).max(0.30), m.stiffness(150.0))
    }
    /// The path of the morph menu opening, drip to pour, without its bounce:
    /// as unhurried as the dismiss. Softer than [`morph_close`] because the
    /// opening is done to the eye at about nine tenths of the way (the rows
    /// are in), while the dismiss is seen all the way back into the button.
    pub fn morph_unfold(m: &MotionStyle) -> Tuning {
        m.spring_fixed(1.0, 67.0)
    }
    /// The morph menu opening, the same in every motion style: the search
    /// bar's kind of spring, setting off at once and landing with a little
    /// give, softer, as a menu travels further than a bar grows.
    pub fn morph_open_fixed() -> Tuning {
        spring(0.62, 120.0)
    }
    /// The morph menu closing when dismissed, the same in every style.
    pub fn morph_close_fixed() -> Tuning {
        spring(1.0, 150.0)
    }
    /// The morph menu closing after a row was chosen, the same in every style.
    pub fn morph_chosen_fixed() -> Tuning {
        spring(1.0, 300.0)
    }
    /// The morph menu closing when dismissed: unhurried, no bounce.
    pub fn morph_close(m: &MotionStyle) -> Tuning {
        m.spring_fixed(1.0, 150.0)
    }
    /// The morph menu closing after a row was chosen: quicker.
    pub fn morph_chosen(m: &MotionStyle) -> Tuning {
        m.spring_fixed(1.0, 300.0)
    }
}

/// The motion of flat surfaces, which are not glass: it never overshoots and
/// does not follow the motion style, except the durations of tweens, which
/// [`Theme::motion_duration`](crate::Theme::motion_duration) multiplies.
pub mod fluid {
    use super::{Curve, spring};
    use crate::animation::Tuning;

    /// A value tracking a moving target.
    pub fn follow() -> Tuning {
        spring(1.0, 520.0)
    }
    /// Cards and rows sinking under the finger.
    pub fn press_in() -> Tuning {
        spring(1.0, 1800.0)
    }
    /// And coming back softly.
    pub fn press_out() -> Tuning {
        spring(1.0, 420.0)
    }
    /// How far a pressed card or row sinks.
    pub const PRESSED_SCALE: f32 = 0.97;

    /// A screen coming in, in seconds, on the screen curve.
    pub const PUSH: f32 = 0.420;
    /// A screen going back.
    pub const POP: f32 = 0.360;
    /// A sheet, dialog or document rising.
    pub const RISE: f32 = 0.400;
    /// Something dismissed.
    pub const DISMISS: f32 = 0.260;
    /// A sheet leaving, on [`SHEET_LEAVE_CURVE`].
    pub const SHEET_LEAVE: f32 = 0.240;
    /// A title swap or a chip lighting up.
    pub const QUICK: f32 = 0.260;
    /// A fade, on [`FADE_CURVE`].
    pub const FADE: f32 = 0.200;
    /// Eases away, then gathers speed off the edge.
    pub const SHEET_LEAVE_CURVE: Curve = Curve::new(0.3, 0.0, 0.8, 0.5);
    /// The curve of fades.
    pub const FADE_CURVE: Curve = Curve::new(0.25, 0.1, 0.25, 1.0);
}

/// A cubic Bézier easing curve from (0, 0) to (1, 1), as in CSS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    /// First control point.
    pub x1: f32,
    /// First control point.
    pub y1: f32,
    /// Second control point.
    pub x2: f32,
    /// Second control point.
    pub y2: f32,
}

impl Default for Curve {
    fn default() -> Self {
        Self::DRAWER
    }
}

impl Curve {
    /// A curve through the two control points.
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }
    /// A fast start and a long, soft landing, like UIKit's drawer. The
    /// default screen curve.
    pub const DRAWER: Curve = Curve::new(0.32, 0.72, 0.0, 1.0);
    /// Material's standard curve.
    pub const STANDARD: Curve = Curve::new(0.4, 0.0, 0.2, 1.0);
    /// Material's emphasized curve.
    pub const EMPHASIZED: Curve = Curve::new(0.05, 0.7, 0.1, 1.0);
    /// Slow at both ends.
    pub const EASE_IN_OUT: Curve = Curve::new(0.42, 0.0, 0.58, 1.0);
    /// No easing.
    pub const LINEAR: Curve = Curve::new(0.0, 0.0, 1.0, 1.0);
    /// The screen curves by name, for a picker.
    pub const SCREEN_CURVES: [(&'static str, Curve); 5] = [
        ("Drawer", Self::DRAWER),
        ("Standard", Self::STANDARD),
        ("Emphasized", Self::EMPHASIZED),
        ("Ease in and out", Self::EASE_IN_OUT),
        ("Linear", Self::LINEAR),
    ];

    /// The eased progress at `t` from 0 to 1.
    pub fn ease(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if t == 0.0 || t == 1.0 {
            return t;
        }
        let bez = |a: f32, b: f32, s: f32| {
            let u = 1.0 - s;
            3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
        };
        let slope = |a: f32, b: f32, s: f32| {
            let u = 1.0 - s;
            3.0 * u * u * a + 6.0 * u * s * (b - a) + 3.0 * s * s * (1.0 - b)
        };
        // Newton's method on x(s) = t, then bisection if it stalls.
        let mut s = t;
        for _ in 0..8 {
            let dx = bez(self.x1, self.x2, s) - t;
            let d = slope(self.x1, self.x2, s);
            if dx.abs() < 1e-5 {
                return bez(self.y1, self.y2, s);
            }
            if d.abs() < 1e-6 {
                break;
            }
            s = (s - dx / d).clamp(0.0, 1.0);
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        s = t;
        for _ in 0..30 {
            let x = bez(self.x1, self.x2, s);
            if (x - t).abs() < 1e-5 {
                break;
            }
            if x < t {
                lo = s;
            } else {
                hi = s;
            }
            s = (lo + hi) * 0.5;
        }
        bez(self.y1, self.y2, s)
    }
}

/// The progress of a tween that started `elapsed` seconds ago and lasts
/// `duration` seconds times `multiplier`, eased by `curve`. 1 once done.
pub fn tween(elapsed: f32, duration: f32, multiplier: f32, curve: &Curve) -> f32 {
    let d = (duration * multiplier.clamp(0.3, 3.0)).max(1e-3);
    curve.ease(elapsed / d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_springs_become_tunings() {
        let t = spring(0.58, 420.0);
        assert!((t.response - 0.3066).abs() < 1e-3, "{t:?}");
        // At Bouncy, morph plays at damping 0.406 and stiffness 386.4.
        let m = MotionStyle::BOUNCY;
        assert!((m.damping(0.58) - 0.406).abs() < 1e-3);
        assert!((m.stiffness(420.0) - 386.4).abs() < 1e-2);
        assert!((glass::morph(&m).response - 0.3196).abs() < 1e-3);
        // The morph menu's floor.
        assert!(glass::morph_open(&MotionStyle { bounce: 2.0, ..m }).damping >= 0.30);
        assert_eq!(glass::morph_close(&m).damping, 1.0);
    }

    #[test]
    fn curves_end_where_they_should() {
        for (_, c) in Curve::SCREEN_CURVES {
            assert_eq!(c.ease(0.0), 0.0);
            assert_eq!(c.ease(1.0), 1.0);
            let mut last = 0.0;
            for i in 1..20 {
                let y = c.ease(i as f32 / 20.0);
                assert!(y >= last - 1e-4, "{c:?} at {i}");
                last = y;
            }
        }
        assert!((Curve::LINEAR.ease(0.3) - 0.3).abs() < 1e-3);
        // The drawer starts fast.
        assert!(Curve::DRAWER.ease(0.2) > 0.4);
    }
}
