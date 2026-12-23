//! Vector paths: lines, curves and arcs, filled or stroked with
//! [`Painter::fill_path`](crate::Painter::fill_path) and
//! [`Painter::stroke_path`](crate::Painter::stroke_path).
//!
//! Paths are rasterized at the exact pixel size they are drawn at, with
//! antialiased edges, and cached: drawing the same path again, or moving it,
//! costs no new rasterization. While a path scales from frame to frame, as in
//! a pinch, it is rasterized at sizes about 3 percent apart and drawn exactly
//! at its size, and it is sharp again in the frame it comes to rest.
//!
//! ```
//! # use rust_glass::prelude::*;
//! use rust_glass::path::{FillRule, LineCap, Path, Stroke, Transform};
//! # fn f(ui: &mut Ui) {
//! let mut tri = Path::new();
//! tri.move_to(vec2(0.0, 0.0)).line_to(vec2(40.0, 0.0)).line_to(vec2(20.0, 30.0)).close();
//! let mut p = ui.painter();
//! p.fill_path(&tri, Color::rgb(0.2, 0.5, 1.0));
//! let curve = Path::new().with_move_to(vec2(0.0, 60.0)).with_cubic_to(
//!     vec2(30.0, 20.0),
//!     vec2(70.0, 100.0),
//!     vec2(100.0, 60.0),
//! );
//! p.stroke_path(&curve, &Stroke::new(3.0).cap(LineCap::Round), Color::BLACK);
//! // The same triangle, turned and moved.
//! let t = Transform::rotate(0.3).then_translate(vec2(120.0, 20.0));
//! p.fill_path_transformed(&tri, t, FillRule::NonZero, Color::rgb(1.0, 0.4, 0.2));
//! # }
//! ```

use std::f32::consts::{FRAC_PI_2, TAU};
use std::hash::{Hash, Hasher};

use crate::geometry::{Rect, Vec2, vec2};

/// A path of straight and curved segments in points, made of one or more
/// subpaths. Build it with the methods that return `&mut Self` (`move_to`,
/// `line_to`, ...) or chain the `with_` methods on a new path.
///
/// A segment without a [`Path::move_to`] before it starts at the origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub(crate) cmds: Vec<zeno::Command>,
    /// The current point, and the start of the current subpath.
    pen: Option<(Vec2, Vec2)>,
}

fn pt(v: Vec2) -> zeno::Point {
    zeno::Point::new(v.x, v.y)
}

impl Path {
    /// An empty path.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if the path has no segments.
    pub fn is_empty(&self) -> bool {
        !self.cmds.iter().any(|c| !matches!(c, zeno::Command::MoveTo(_)))
    }

    /// Removes every segment, keeping the memory.
    pub fn clear(&mut self) {
        self.cmds.clear();
        self.pen = None;
    }

    fn start(&mut self) -> Vec2 {
        match self.pen {
            Some((at, _)) => at,
            None => {
                self.move_to(Vec2::ZERO);
                Vec2::ZERO
            }
        }
    }

    /// Starts a new subpath at `to`.
    pub fn move_to(&mut self, to: Vec2) -> &mut Self {
        self.cmds.push(zeno::Command::MoveTo(pt(to)));
        self.pen = Some((to, to));
        self
    }

    /// A straight line to `to`.
    pub fn line_to(&mut self, to: Vec2) -> &mut Self {
        self.start();
        self.cmds.push(zeno::Command::LineTo(pt(to)));
        self.set_pen(to);
        self
    }

    /// A quadratic curve to `to`, bent towards `control`.
    pub fn quad_to(&mut self, control: Vec2, to: Vec2) -> &mut Self {
        self.start();
        self.cmds.push(zeno::Command::QuadTo(pt(control), pt(to)));
        self.set_pen(to);
        self
    }

    /// A cubic curve to `to`, leaving towards `c1` and arriving from `c2`.
    pub fn cubic_to(&mut self, c1: Vec2, c2: Vec2, to: Vec2) -> &mut Self {
        self.start();
        self.cmds.push(zeno::Command::CurveTo(pt(c1), pt(c2), pt(to)));
        self.set_pen(to);
        self
    }

    /// An arc of the circle around `center` with `radius`, from the angle
    /// `start` through `sweep`, in radians clockwise from the right, as
    /// [`Painter::arc`](crate::Painter::arc) has them. A negative sweep goes
    /// counterclockwise. The arc joins the current point with a straight
    /// line, or starts a new subpath when there is none.
    pub fn arc(&mut self, center: Vec2, radius: f32, start: f32, sweep: f32) -> &mut Self {
        let at = |a: f32| center + vec2(a.cos(), a.sin()) * radius;
        let from = at(start);
        if self.pen.is_none() {
            self.move_to(from);
        } else {
            self.line_to(from);
        }
        if radius <= 0.0 || sweep == 0.0 || !sweep.is_finite() {
            return self;
        }
        let sweep = sweep.clamp(-TAU, TAU);
        // Quarter turns or less, each a cubic.
        let n = (sweep.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
        let step = sweep / n as f32;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n {
            let a0 = start + step * i as f32;
            let a1 = a0 + step;
            let (p0, p1) = (at(a0), at(a1));
            let t0 = vec2(-a0.sin(), a0.cos()) * radius * k;
            let t1 = vec2(-a1.sin(), a1.cos()) * radius * k;
            self.cmds.push(zeno::Command::CurveTo(pt(p0 + t0), pt(p1 - t1), pt(p1)));
        }
        self.set_pen(at(start + sweep));
        self
    }

    /// Closes the current subpath with a straight line to its start. The
    /// next segment starts there too.
    pub fn close(&mut self) -> &mut Self {
        if let Some((_, start)) = self.pen {
            self.cmds.push(zeno::Command::Close);
            self.pen = Some((start, start));
        }
        self
    }

    /// Adds a closed rectangle.
    pub fn rect(&mut self, r: Rect) -> &mut Self {
        self.move_to(r.min)
            .line_to(vec2(r.max.x, r.min.y))
            .line_to(r.max)
            .line_to(vec2(r.min.x, r.max.y))
            .close()
    }

    /// Adds a closed circle.
    pub fn circle(&mut self, center: Vec2, radius: f32) -> &mut Self {
        self.pen = None;
        self.arc(center, radius, 0.0, TAU).close()
    }

    /// [`Self::move_to`] for chaining on a new path.
    pub fn with_move_to(mut self, to: Vec2) -> Self {
        self.move_to(to);
        self
    }

    /// [`Self::line_to`] for chaining on a new path.
    pub fn with_line_to(mut self, to: Vec2) -> Self {
        self.line_to(to);
        self
    }

    /// [`Self::quad_to`] for chaining on a new path.
    pub fn with_quad_to(mut self, control: Vec2, to: Vec2) -> Self {
        self.quad_to(control, to);
        self
    }

    /// [`Self::cubic_to`] for chaining on a new path.
    pub fn with_cubic_to(mut self, c1: Vec2, c2: Vec2, to: Vec2) -> Self {
        self.cubic_to(c1, c2, to);
        self
    }

    /// [`Self::arc`] for chaining on a new path.
    pub fn with_arc(mut self, center: Vec2, radius: f32, start: f32, sweep: f32) -> Self {
        self.arc(center, radius, start, sweep);
        self
    }

    /// [`Self::close`] for chaining on a new path.
    pub fn closed(mut self) -> Self {
        self.close();
        self
    }

    /// The smallest rectangle around every point of the path, control points
    /// of curves included, so it may be a little larger than the curve.
    pub fn bounds(&self) -> Rect {
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        let mut add = |p: &zeno::Point| {
            min = min.min(vec2(p.x, p.y));
            max = max.max(vec2(p.x, p.y));
        };
        for c in &self.cmds {
            match c {
                zeno::Command::MoveTo(p) | zeno::Command::LineTo(p) => add(p),
                zeno::Command::QuadTo(a, p) => {
                    add(a);
                    add(p);
                }
                zeno::Command::CurveTo(a, b, p) => {
                    add(a);
                    add(b);
                    add(p);
                }
                zeno::Command::Close => {}
            }
        }
        if min.x > max.x { Rect::default() } else { Rect { min, max } }
    }

    fn set_pen(&mut self, to: Vec2) {
        if let Some(p) = &mut self.pen {
            p.0 = to;
        }
    }

    /// Feeds the geometry to `h`.
    pub(crate) fn hash_into(&self, h: &mut impl Hasher) {
        fn put(h: &mut impl Hasher, tag: u8, points: &[&zeno::Point]) {
            h.write_u8(tag);
            for p in points {
                h.write_u32(p.x.to_bits());
                h.write_u32(p.y.to_bits());
            }
        }
        h.write_usize(self.cmds.len());
        for c in &self.cmds {
            match c {
                zeno::Command::MoveTo(p) => put(h, 0, &[p]),
                zeno::Command::LineTo(p) => put(h, 1, &[p]),
                zeno::Command::QuadTo(a, p) => put(h, 2, &[a, p]),
                zeno::Command::CurveTo(a, b, p) => put(h, 3, &[a, b, p]),
                zeno::Command::Close => put(h, 4, &[]),
            }
        }
    }
}

/// Which parts of a path that crosses itself are inside, for a fill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// Inside where the path winds around a point at least once, either way.
    #[default]
    NonZero,
    /// Inside where a line from the point crosses the path an odd number of
    /// times: overlaps make holes.
    EvenOdd,
}

/// The ends of an open stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineCap {
    /// Flat, at the end point.
    #[default]
    Butt,
    /// Flat, half the width beyond the end point.
    Square,
    /// A half circle around the end point.
    Round,
}

/// The corners where the segments of a stroke meet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineJoin {
    /// Pointed, cut off as a bevel past the miter limit.
    #[default]
    Miter,
    /// Cut off flat.
    Bevel,
    /// Rounded.
    Round,
}

/// How a path is stroked: its width in points, ends, corners and dashes.
///
/// ```
/// use rust_glass::path::{LineCap, LineJoin, Stroke};
/// let pen = Stroke::new(2.0).cap(LineCap::Round).join(LineJoin::Round);
/// let dashed = Stroke::new(1.5).dash(&[6.0, 4.0], 0.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// Width in points, scaled by the transform the path is drawn with
    /// unless [`Self::non_scaling`] is set.
    pub width: f32,
    /// The ends of open subpaths.
    pub cap: LineCap,
    /// The corners.
    pub join: LineJoin,
    /// How far a miter corner may reach, as a multiple of the width, before
    /// it is cut off as a bevel.
    pub miter_limit: f32,
    /// Lengths of dashes and gaps, in turn. Empty for a solid line.
    pub dashes: Vec<f32>,
    /// How far into the dash pattern the line starts.
    pub dash_offset: f32,
    /// The width stays in points on screen whatever the transform, like a
    /// hairline that stays thin while a drawing zooms.
    pub non_scaling: bool,
}

impl Stroke {
    /// A solid stroke `width` points wide with flat ends and pointed
    /// corners.
    pub fn new(width: f32) -> Self {
        Self {
            width,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 4.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
            non_scaling: false,
        }
    }

    /// Sets the ends.
    pub fn cap(mut self, cap: LineCap) -> Self {
        self.cap = cap;
        self
    }

    /// Sets the corners.
    pub fn join(mut self, join: LineJoin) -> Self {
        self.join = join;
        self
    }

    /// Sets the miter limit.
    pub fn miter_limit(mut self, limit: f32) -> Self {
        self.miter_limit = limit;
        self
    }

    /// Dashes the stroke: `pattern` gives dash and gap lengths in turn, in
    /// the same units as the width.
    pub fn dash(mut self, pattern: &[f32], offset: f32) -> Self {
        self.dashes = pattern.to_vec();
        self.dash_offset = offset;
        self
    }

    /// Keeps the width in points on screen whatever the transform.
    pub fn non_scaling(mut self) -> Self {
        self.non_scaling = true;
        self
    }

    pub(crate) fn hash_into(&self, h: &mut impl Hasher) {
        self.width.to_bits().hash(h);
        self.cap.hash(h);
        self.join.hash(h);
        self.miter_limit.to_bits().hash(h);
        self.dashes.len().hash(h);
        for d in &self.dashes {
            d.to_bits().hash(h);
        }
        self.dash_offset.to_bits().hash(h);
        self.non_scaling.hash(h);
    }

    /// The stroke for zeno. A stroke that does not scale with the transform
    /// is drawn after it, in pixels: its width and dashes are multiplied by
    /// `scale`, the pixels per point. `dashes` holds the pattern zeno reads.
    pub(crate) fn to_zeno<'a>(&'a self, scale: f32, dashes: &'a mut Vec<f32>) -> zeno::Stroke<'a> {
        let k = if self.non_scaling { scale } else { 1.0 };
        let mut s = zeno::Stroke::new(self.width * k);
        s.cap(match self.cap {
            LineCap::Butt => zeno::Cap::Butt,
            LineCap::Square => zeno::Cap::Square,
            LineCap::Round => zeno::Cap::Round,
        })
        .join(match self.join {
            LineJoin::Miter => zeno::Join::Miter,
            LineJoin::Bevel => zeno::Join::Bevel,
            LineJoin::Round => zeno::Join::Round,
        })
        .miter_limit(self.miter_limit)
        .scale(!self.non_scaling);
        dashes.clear();
        // A pattern with no length, or a negative or endless one, would
        // draw nothing sensible: the line stays solid.
        if self.dashes.iter().all(|d| d.is_finite() && *d >= 0.0) && self.dashes.iter().sum::<f32>() > 0.0 {
            dashes.extend(self.dashes.iter().map(|d| d * k));
        }
        let dashes: &'a [f32] = dashes;
        if !dashes.is_empty() {
            s.dash(dashes, self.dash_offset * k);
        }
        s
    }
}

/// A 2D affine transform: scale, rotation, skew and translation. A point
/// `p` goes to `(a * p.x + c * p.y + e, b * p.x + d * p.y + f)`.
///
/// Build it from simple steps with `then_`: each applies after the ones
/// before it.
///
/// ```
/// # use rust_glass::prelude::*;
/// use rust_glass::path::Transform;
/// // Twice as large, turned a quarter clockwise, then 10 points right.
/// let t = Transform::scale(2.0).then_rotate(std::f32::consts::FRAC_PI_2).then_translate(vec2(10.0, 0.0));
/// let p = t.apply(vec2(1.0, 0.0));
/// assert!((p - vec2(10.0, 2.0)).length() < 1e-5);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct Transform {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    /// Changes nothing.
    pub const IDENTITY: Self = Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    /// Moves by `v`.
    pub fn translate(v: Vec2) -> Self {
        Self { e: v.x, f: v.y, ..Self::IDENTITY }
    }

    /// Scales by `s` about the origin.
    pub fn scale(s: f32) -> Self {
        Self::scale_xy(s, s)
    }

    /// Scales by `x` across and `y` down about the origin.
    pub fn scale_xy(x: f32, y: f32) -> Self {
        Self { a: x, d: y, ..Self::IDENTITY }
    }

    /// Turns by `angle` radians clockwise on screen about the origin.
    pub fn rotate(angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        Self { a: c, b: s, c: -s, d: c, e: 0.0, f: 0.0 }
    }

    /// Scales by `s` about `center`.
    pub fn scale_about(center: Vec2, s: f32) -> Self {
        Self::translate(-center).then_scale(s).then_translate(center)
    }

    /// Turns by `angle` radians clockwise about `center`.
    pub fn rotate_about(center: Vec2, angle: f32) -> Self {
        Self::translate(-center).then_rotate(angle).then_translate(center)
    }

    /// This transform, then `next`.
    pub fn then(self, next: Transform) -> Self {
        let n = next;
        Self {
            a: n.a * self.a + n.c * self.b,
            b: n.b * self.a + n.d * self.b,
            c: n.a * self.c + n.c * self.d,
            d: n.b * self.c + n.d * self.d,
            e: n.a * self.e + n.c * self.f + n.e,
            f: n.b * self.e + n.d * self.f + n.f,
        }
    }

    /// This transform, then a move by `v`.
    pub fn then_translate(self, v: Vec2) -> Self {
        self.then(Self::translate(v))
    }

    /// This transform, then a scale by `s` about the origin.
    pub fn then_scale(self, s: f32) -> Self {
        self.then(Self::scale(s))
    }

    /// This transform, then a turn by `angle` radians clockwise about the
    /// origin.
    pub fn then_rotate(self, angle: f32) -> Self {
        self.then(Self::rotate(angle))
    }

    /// Where the point `p` goes.
    pub fn apply(&self, p: Vec2) -> Vec2 {
        vec2(self.a * p.x + self.c * p.y + self.e, self.b * p.x + self.d * p.y + self.f)
    }

    /// Where the direction `v` goes: the transform without its move.
    pub fn apply_vector(&self, v: Vec2) -> Vec2 {
        vec2(self.a * v.x + self.c * v.y, self.b * v.x + self.d * v.y)
    }

    /// The transform that undoes this one, unless it flattens everything
    /// onto a line.
    pub fn inverse(&self) -> Option<Self> {
        let det = self.a * self.d - self.b * self.c;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Self { a, b, c, d, e: -(a * self.e + c * self.f), f: -(b * self.e + d * self.f) })
    }

    pub(crate) fn is_finite(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f].iter().all(|v| v.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_compose_in_order() {
        let t = Transform::translate(vec2(5.0, 0.0)).then_scale(2.0);
        assert_eq!(t.apply(vec2(1.0, 1.0)), vec2(12.0, 2.0));
        let r = Transform::rotate_about(vec2(10.0, 10.0), std::f32::consts::PI);
        assert!((r.apply(vec2(12.0, 10.0)) - vec2(8.0, 10.0)).length() < 1e-4);
        let i = t.then_rotate(0.7).inverse().unwrap();
        let p = vec2(3.0, -4.0);
        assert!((i.apply(t.then_rotate(0.7).apply(p)) - p).length() < 1e-4);
        assert!(Transform::scale(0.0).inverse().is_none());
    }

    #[test]
    fn arcs_land_where_they_should() {
        let mut p = Path::new();
        p.arc(vec2(0.0, 0.0), 10.0, 0.0, std::f32::consts::PI);
        // Two quarter turns from the right, clockwise, to the left.
        assert_eq!(p.cmds.len(), 3);
        let zeno::Command::CurveTo(_, _, end) = p.cmds[2] else { panic!() };
        assert!((end.x + 10.0).abs() < 1e-4 && end.y.abs() < 1e-4);
        assert!(!p.is_empty() && Path::new().with_move_to(Vec2::ZERO).is_empty());
    }
}
