//! Distortion waves: a swell of light that rolls across the screen from a
//! button or a token, pulling everything towards it for a moment, then
//! bending, blurring and colouring the screen as it passes, its colour
//! lingering on the screen's edges with a hairline, with tiny sparks. Made
//! for the moment something is sent, paid or generated.
//!
//! Ported from Libraries.dev's distortion-waves (MIT, © Jakub Antalik:
//! `packages/distortion-waves`, its React Native model and shader, after
//! DistortionWavesKit). Everything on screen is a pure function of one
//! progress number, so the wave scrubs and runs back alike. Lengths are in
//! points, times in seconds.
//!
//! Use [`DistortionWave`]: start it from a rectangle, show it every frame
//! on a layer above the screen, and change the screen as its front passes
//! ([`DistortionWave::reached`]).

use crate::color::Color;
use crate::context::{Context, Id, Order};
use crate::geometry::{Rect, Vec2, vec2};
use crate::paint::WaveUniform;

/// Where a wave starts and how it travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveType {
    /// Up the screen from a wide button at the bottom, as a payment's
    /// Confirm button.
    Vertical,
    /// Across the screen from its left edge.
    Horizontal,
    /// A ring out of a round source, as a token or an avatar.
    Center,
}

/// The colours of a wave: up to nine flowing along its band, a warm fringe
/// ahead of the front and a cool one behind it. sRGB, 0 to 255.
#[derive(Clone, Debug, PartialEq)]
pub struct WavePalette {
    /// The colours along the band.
    pub colors: Vec<[f32; 3]>,
    /// The fringe ahead of the front.
    pub ahead: [f32; 3],
    /// The fringe behind it.
    pub behind: [f32; 3],
}

fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32, g as f32, b as f32]
}

impl WavePalette {
    /// Every colour, for a dark surface.
    pub fn colorful() -> Self {
        Self {
            colors: vec![
                rgb(255, 201, 21),
                rgb(126, 196, 255),
                rgb(180, 40, 230),
                rgb(235, 100, 160),
                rgb(255, 176, 122),
                rgb(154, 160, 255),
                rgb(127, 217, 238),
            ],
            ahead: rgb(255, 122, 182),
            behind: rgb(90, 190, 255),
        }
    }
    /// Greens: something went through.
    pub fn green() -> Self {
        Self {
            colors: vec![
                rgb(53, 186, 0),
                rgb(140, 235, 90),
                rgb(0, 196, 110),
                rgb(190, 250, 130),
                rgb(40, 160, 60),
                rgb(110, 225, 160),
                rgb(90, 210, 40),
            ],
            ahead: rgb(196, 255, 120),
            behind: rgb(0, 150, 70),
        }
    }
    /// Blues.
    pub fn ocean() -> Self {
        Self {
            colors: vec![
                rgb(40, 120, 255),
                rgb(90, 200, 255),
                rgb(20, 80, 200),
                rgb(120, 230, 240),
                rgb(60, 150, 255),
                rgb(150, 180, 255),
                rgb(0, 180, 220),
            ],
            ahead: rgb(150, 230, 255),
            behind: rgb(30, 70, 220),
        }
    }
    /// Oranges and pinks.
    pub fn sunset() -> Self {
        Self {
            colors: vec![
                rgb(255, 140, 60),
                rgb(255, 90, 120),
                rgb(255, 200, 80),
                rgb(240, 70, 90),
                rgb(255, 170, 120),
                rgb(220, 90, 200),
                rgb(255, 120, 80),
            ],
            ahead: rgb(255, 220, 120),
            behind: rgb(200, 60, 160),
        }
    }
    /// Whites and greys.
    pub fn mono() -> Self {
        Self {
            colors: vec![
                rgb(240, 240, 245),
                rgb(200, 205, 215),
                rgb(255, 255, 255),
                rgb(170, 175, 190),
                rgb(225, 228, 235),
                rgb(190, 195, 205),
                rgb(245, 245, 250),
            ],
            ahead: rgb(255, 255, 255),
            behind: rgb(160, 165, 180),
        }
    }
    /// The same hues for a light surface, less their pale tints.
    pub fn for_light(&self) -> Self {
        let light = |colors: [[u8; 3]; 7], ahead: [u8; 3], behind: [u8; 3]| Self {
            colors: colors.iter().map(|c| rgb(c[0], c[1], c[2])).collect(),
            ahead: rgb(ahead[0], ahead[1], ahead[2]),
            behind: rgb(behind[0], behind[1], behind[2]),
        };
        if *self == Self::colorful() {
            light(
                [
                    [255, 186, 0],
                    [70, 160, 255],
                    [180, 40, 230],
                    [235, 90, 150],
                    [255, 140, 80],
                    [120, 110, 255],
                    [40, 190, 220],
                ],
                [235, 90, 150],
                [70, 160, 255],
            )
        } else if *self == Self::green() {
            light(
                [[53, 186, 0], [40, 160, 60], [0, 196, 110], [90, 210, 40], [0, 150, 70], [60, 200, 120], [70, 180, 20]],
                [53, 186, 0],
                [0, 150, 70],
            )
        } else if *self == Self::ocean() {
            light(
                [
                    [40, 120, 255],
                    [20, 80, 200],
                    [60, 150, 255],
                    [0, 140, 220],
                    [30, 70, 220],
                    [90, 130, 255],
                    [0, 160, 230],
                ],
                [60, 150, 255],
                [30, 70, 220],
            )
        } else if *self == Self::sunset() {
            light(
                [
                    [255, 140, 60],
                    [255, 90, 120],
                    [240, 150, 40],
                    [240, 70, 90],
                    [255, 120, 80],
                    [220, 90, 200],
                    [235, 100, 60],
                ],
                [255, 140, 60],
                [200, 60, 160],
            )
        } else if *self == Self::mono() {
            light(
                [
                    [150, 154, 162],
                    [120, 124, 134],
                    [175, 178, 186],
                    [105, 109, 118],
                    [140, 144, 152],
                    [165, 168, 176],
                    [128, 132, 140],
                ],
                [175, 178, 186],
                [100, 104, 112],
            )
        } else {
            self.clone()
        }
    }
}

/// The wave's numbers. [`WaveStyle::new`] gives the tuned defaults of a
/// type; change what you need.
#[derive(Clone, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct WaveStyle {
    pub kind: WaveType,
    /// Seconds everything is pulled towards the source before it leaves.
    pub anticipation: f32,
    /// Seconds the front takes to cross the screen.
    pub travel: f32,
    pub launch_gap: f32,
    pub linger: f32,
    pub rim_fade: f32,
    /// How much quicker it runs back than out.
    pub return_speed: f32,
    /// The front's easing, as CSS cubic-bezier.
    pub ease: [f32; 4],
    pub pull: f32,
    pub inhale: f32,
    pub gather_glow: f32,
    pub gather_dots: f32,
    /// How far the swell bends the screen.
    pub amplitude: f32,
    pub lens_width: f32,
    pub aberration: f32,
    pub swell: f32,
    /// The blur at the front.
    pub blur: f32,
    pub blur_ahead: f32,
    pub blur_behind: f32,
    pub lead: f32,
    pub tail: f32,
    /// How strong the colour is.
    pub strength: f32,
    pub rim_width: f32,
    pub rim_unevenness: f32,
    pub rim_strength: f32,
    pub rim_softness: f32,
    /// The screen's corner radius, which the colour on the edges follows.
    pub corner_radius: f32,
    pub rim_pulse: f32,
    pub hairline_width: f32,
    pub hairline_opacity: f32,
    pub hairline_white: f32,
    pub hairline_linger: f32,
    pub hairline_fade: f32,
    /// How far the front leans towards where the source was touched.
    pub orientation: f32,
    pub particle_count: usize,
    pub particle_size: f32,
    pub particle_reach: f32,
    pub particle_flight: f32,
    pub particle_gap: f32,
    pub particle_life: f32,
    pub particle_spread: f32,
    pub palette: WavePalette,
}

impl WaveStyle {
    /// The tuned defaults for `kind`.
    pub fn new(kind: WaveType) -> Self {
        let base = Self {
            kind,
            anticipation: 0.5,
            travel: 2.28,
            launch_gap: 0.0,
            linger: -0.35,
            rim_fade: 3.03,
            return_speed: 1.45,
            ease: [0.22, 1.0, 0.36, 1.0],
            pull: 24.0,
            inhale: 56.0,
            gather_glow: 0.33,
            gather_dots: 1.0,
            amplitude: 34.0,
            lens_width: 150.0,
            aberration: 0.78,
            swell: 22.0,
            blur: 18.0,
            blur_ahead: 90.0,
            blur_behind: 240.0,
            lead: 130.0,
            tail: 300.0,
            strength: 0.92,
            rim_width: 14.0,
            rim_unevenness: 1.0,
            rim_strength: 0.82,
            rim_softness: 343.0,
            corner_radius: 62.0,
            rim_pulse: 0.6,
            hairline_width: 1.5,
            hairline_opacity: 0.9,
            hairline_white: 0.95,
            hairline_linger: 0.47,
            hairline_fade: 3.0,
            orientation: 0.5,
            particle_count: 64,
            particle_size: 1.8,
            particle_reach: 150.0,
            particle_flight: 30.0,
            particle_gap: 24.0,
            particle_life: 2.19,
            particle_spread: 1.0,
            palette: WavePalette::colorful(),
        };
        if kind != WaveType::Center {
            return base;
        }
        Self {
            anticipation: 0.25,
            travel: 3.43,
            rim_fade: 2.51,
            hairline_linger: 0.96,
            strength: 0.6,
            rim_strength: 0.6,
            aberration: 0.0,
            gather_glow: 0.0,
            gather_dots: 0.0,
            particle_count: 89,
            particle_life: 3.93,
            particle_spread: 0.64,
            palette: WavePalette::green(),
            corner_radius: 48.0,
            pull: 14.4,
            inhale: 33.6,
            amplitude: 20.4,
            lens_width: 90.0,
            swell: 13.2,
            blur: 10.8,
            blur_ahead: 54.0,
            blur_behind: 144.0,
            lead: 78.0,
            tail: 180.0,
            rim_softness: 205.8,
            particle_reach: 90.0,
            particle_flight: 18.0,
            particle_gap: 11.0,
            ..base
        }
    }

    /// The style for a light surface: colour 40% fainter, a third of the
    /// blur, a trail half as long.
    pub fn for_light_surface(&self) -> Self {
        Self {
            strength: self.strength * 0.6,
            rim_strength: self.rim_strength * 0.6,
            hairline_opacity: if self.palette == WavePalette::mono() { 0.0 } else { self.hairline_opacity * 0.6 },
            gather_glow: self.gather_glow * 0.6,
            blur: self.blur * 0.35,
            blur_behind: self.blur_behind * 0.5,
            palette: self.palette.for_light(),
            ..self.clone()
        }
    }

    /// Seconds for all of it: until the swell has settled, the edges have
    /// cleared and the last spark has faded.
    pub fn duration(&self) -> f32 {
        self.anticipation
            + (self.travel * 0.6)
                .max(self.linger + self.rim_fade)
                .max(self.linger + self.hairline_linger + self.hairline_fade)
                .max(self.particle_life)
    }
}

fn bezier_part(s: f32, a: f32, c: f32) -> f32 {
    let r = 1.0 - s;
    3.0 * r * r * s * a + 3.0 * r * s * s * c + s * s * s
}

/// cubic-bezier(x1, y1, x2, y2) at `x`, solved by halving.
fn bezier_at(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let s = (lo + hi) * 0.5;
        if bezier_part(s, x1, x2) < x {
            lo = s;
        } else {
            hi = s;
        }
    }
    bezier_part((lo + hi) * 0.5, y1, y2)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where the front is at a moment. See [`wave_front`].
#[derive(Clone, Copy, Debug, Default)]
#[allow(missing_docs)]
pub struct Front {
    pub ox: f32,
    pub oy: f32,
    pub tilt: f32,
    pub spine: f32,
    pub radius: f32,
    pub moved: f32,
    pub squash: f32,
    pub time: f32,
    pub energy: f32,
    pub swell: f32,
    pub gravity: f32,
    pub glow: f32,
    pub clear_radius: f32,
    pub hair_clear_radius: f32,
    pub rim: f32,
    pub sparkle: f32,
    pub flying: f32,
    pub launched: bool,
    pub has_cleared: bool,
    pub ring: bool,
    pub sideways: bool,
    pub hold: f32,
}

const COVER_ZONE: f32 = 60.0;
const ARC_SQUASH: f32 = 1.4;
const RELEASE: f32 = 0.22;
const GATHERED_GLOW: f32 = 0.5;
const OVERSHOOT: f32 = 100.0;
const MAX_TILT: f32 = 0.45;
const SETTLE_START: f32 = 0.2;
const SETTLE_END: f32 = 0.55;

/// Where the wave is at `progress`, 0 to 1 of its duration, from `source`
/// on a screen `size` points large. `focus` is where the source was touched.
pub fn wave_front(progress: f32, source: Rect, size: Vec2, style: &WaveStyle, focus: Option<Vec2>) -> Front {
    use std::f32::consts::PI;
    let dur = style.duration();
    let t = progress.clamp(0.0, 1.0) * dur;
    let since_launch = t - style.anticipation;
    let gathered = smooth(0.0, style.anticipation.max(0.001), t);
    let x = (since_launch / style.travel).clamp(0.0, 1.0);
    let e = style.ease;
    let moved = bezier_at(e[0].clamp(0.0, 1.0), e[1], e[2].clamp(0.0, 1.0), e[3], x);

    let ring = style.kind == WaveType::Center;
    let sideways = style.kind == WaveType::Horizontal;
    let full_squash = if ring { 1.0 } else { ARC_SQUASH };
    let (mid_x, mid_y) = (source.center().x, source.center().y);
    let start_radius = source.width().min(source.height()) / 2.0;
    let length = if sideways { source.height() } else { source.width() };
    let start_spine = if ring { 0.0 } else { (length / 2.0 - start_radius).max(0.0) };
    let turned = if sideways { PI / 2.0 } else { 0.0 };
    let (ax, ay) = (turned.cos(), turned.sin());

    let mut lean = 0.0;
    if !ring && let Some(f) = focus {
        let off = if sideways { f.y - mid_y } else { f.x - mid_x };
        lean = (off / (length / 2.0).max(1.0)).clamp(-1.0, 1.0);
    }
    let full_shift = lean * length / 2.0 * style.orientation;
    let full_lean = lean * style.orientation * MAX_TILT;
    let full_tilt = turned + full_lean;
    let opening = smooth(0.0, 0.45, moved);

    let (cs, sn) = (full_tilt.cos(), full_tilt.sin());
    let mut reach = 0.0f32;
    for i in 0..4 {
        let dx = if i & 1 != 0 { size.x } else { 0.0 } - mid_x - full_shift * ax;
        let dy = if i & 2 != 0 { size.y } else { 0.0 } - mid_y - full_shift * ay;
        reach = reach.max(((cs * dx + sn * dy) * full_squash).hypot(-sn * dx + cs * dy));
    }
    let crossed = reach + (style.swell + COVER_ZONE) * full_squash;
    let settling = 1.0 - smooth(SETTLE_START, SETTLE_END, x);
    let launch_radius = start_radius + style.launch_gap.max(0.0);
    let radius = if since_launch < 0.0 {
        launch_radius + style.inhale * (1.0 - gathered)
    } else {
        launch_radius + (crossed + OVERSHOOT - launch_radius) * moved
    };
    let gathered_glow = (GATHERED_GLOW * style.gather_glow.max(0.0)).min(1.0);
    let clear_start = start_radius - style.rim_softness;
    let clear_end = reach + (style.rim_softness + style.swell) * full_squash;
    let facing = smooth(0.0, 0.1, moved);
    Front {
        ox: mid_x + full_shift * facing * ax,
        oy: mid_y + full_shift * facing * ay,
        tilt: turned + full_lean * facing,
        spine: start_spine * (1.0 - opening),
        radius,
        moved,
        squash: 1.0 + (full_squash - 1.0) * smooth(0.0, 0.5, moved),
        time: t,
        energy: smooth(0.0, 0.05, x) * settling,
        swell: style.swell * smooth(0.0, 0.3, moved),
        gravity: style.pull * gathered * (1.0 - smooth(0.0, RELEASE, since_launch)),
        glow: if since_launch < 0.0 {
            gathered_glow * gathered
        } else {
            (gathered_glow + (1.0 - gathered_glow) * smooth(0.0, 0.07, x)) * settling
        },
        clear_radius: clear_start
            + (clear_end - clear_start)
                * bezier_at(0.42, 0.0, 0.58, 1.0, (since_launch - style.linger) / style.rim_fade.max(0.01)),
        hair_clear_radius: clear_start
            + (clear_end - clear_start)
                * bezier_at(
                    0.42,
                    0.0,
                    0.58,
                    1.0,
                    (since_launch - style.linger - style.hairline_linger) / style.hairline_fade.max(0.01),
                ),
        rim: style.rim_strength * smooth(0.0, 0.1, x) * (1.0 - smooth(0.9, 1.0, t / dur)),
        sparkle: smooth(0.0, style.anticipation.max(0.001) * 0.35, t),
        flying: since_launch.max(0.0),
        launched: since_launch > 0.0,
        has_cleared: radius > crossed,
        ring,
        sideways,
        hold: if ring { start_radius } else { 0.0 },
    }
}

/// The signed distance from `p` to the front (positive: not reached yet),
/// as the shader works it out, without the swell's bend.
fn front_distance(f: &Front, p: Vec2) -> f32 {
    let raw = p - vec2(f.ox, f.oy);
    let (cs, sn) = (f.tilt.cos(), f.tilt.sin());
    let q = vec2(cs * raw.x + sn * raw.y, -sn * raw.x + cs * raw.y);
    let mx = q.x * f.squash;
    let v = vec2((mx.abs() - f.spine).max(0.0), q.y);
    let l = v.length().max(1e-3);
    let gx = v.x * q.x.signum() * f.squash / l;
    let gy = v.y / l;
    let g = gx.hypot(gy).max(1e-3);
    (l - f.radius) / g
}

/// The lumps of colour along the edges: centre along the perimeter, length
/// and depth of each.
const LUMPS: usize = 7;

fn lump_hash(i: usize, a: f32, b: f32) -> f32 {
    let v = (i as f32 * a + b).sin() * 43758.547;
    v - v.floor()
}

fn rim_lumps(time: f32, size: Vec2, corner: f32, pulse: f32) -> [[f32; 4]; LUMPS] {
    let ex = (size.x / 2.0 - corner).max(0.0);
    let ey = (size.y / 2.0 - corner).max(0.0);
    let perimeter = 4.0 * (ex + ey + 0.5 * std::f32::consts::PI * corner);
    let mut out = [[0.0; 4]; LUMPS];
    for (i, o) in out.iter_mut().enumerate() {
        let a = lump_hash(i, 12.9898, 1.3);
        let b = lump_hash(i, 78.233, 4.1);
        let c = lump_hash(i, 39.425, 2.7);
        let breath = (0.25 + 0.3 * pulse) * (time * (1.1 + 1.2 * a) * (1.0 + pulse) + i as f32 * 2.4).sin();
        o[0] = perimeter * (i as f32 + 0.35 * a) / LUMPS as f32 + time * (-22.0 + 44.0 * b) * (1.0 + 2.0 * pulse);
        o[1] = perimeter / LUMPS as f32 * (0.2 + 0.25 * c);
        o[2] = (0.2 + 2.6 * b) * (1.0 + breath);
    }
    out
}

/* ── Sparks ── */

const FAN: f32 = 0.22;
const BOW: f32 = 0.3;

fn p_hash(i: f32, n: f32, salt: f32) -> f32 {
    let v = (i * 12.9898 + n * 78.233 + salt * 37.719).sin() * 43758.547;
    v - v.floor()
}

/// A spark's fixed numbers.
#[derive(Clone, Copy, Debug)]
struct Spark {
    index: f32,
    column: f32,
    heading: f32,
    pace: f32,
    drift: f32,
    sway: f32,
    sway_rate: f32,
    twinkle_rate: f32,
    phase: f32,
    life: f32,
    size: f32,
    brightness: f32,
    hop: f32,
    hop_offset: f32,
}

fn make_sparks(style: &WaveStyle) -> Vec<Spark> {
    use std::f32::consts::PI;
    (0..style.particle_count)
        .map(|k| {
            let i = k + 1;
            let scatter = |step: f64| ((i as f64 * step) % 1.0) as f32;
            let small = scatter(0.5497004779);
            Spark {
                index: i as f32,
                column: (scatter(0.7548776662) * 2.0 - 1.0) * 0.92,
                heading: scatter(0.7548776662) * 2.0 * PI,
                pace: 0.35 + 0.72 * scatter(0.8191725134).sqrt(),
                drift: 15.0 + 50.0 * scatter(0.6710436067),
                sway: 3.0 + 11.0 * scatter(0.4142135624),
                sway_rate: 2.5 + 3.5 * scatter(0.7320508076),
                twinkle_rate: 8.0 + 12.0 * scatter(0.2360679775),
                phase: scatter(0.6180339887) * 2.0 * PI,
                life: style.particle_life * (0.4 + 0.6 * scatter(0.6457513111)),
                size: style.particle_size * (0.55 + 0.45 * small * small),
                brightness: 0.3 + 0.7 * scatter(0.6055512755),
                hop: 0.16 + 0.14 * scatter(0.1231056256),
                hop_offset: scatter(0.472135955),
            }
        })
        .collect()
}

/// Each spark's place and opacity at `front`.
fn spark_spots(sparks: &[Spark], front: &Front, source: Rect, style: &WaveStyle, out: &mut Vec<(Vec2, f32, f32)>) {
    use std::f32::consts::PI;
    out.clear();
    let spread = style.particle_spread.clamp(0.0, 1.0);
    let (mid_x, mid_y) = (source.center().x, source.center().y);
    for s in sparks {
        let twinkle = 0.5 + 0.5 * (front.time * s.twinkle_rate + s.phase).sin();
        let glint = s.brightness * (0.7 + 0.3 * twinkle);
        let (x, y, a);
        if !front.launched {
            let hops = front.time / s.hop + s.hop_offset;
            let count = hops.floor();
            let along = hops - count;
            let hopping = smooth(0.0, 0.25, along) * (1.0 - smooth(0.55, 1.0, along));
            let ending = 1.0 - smooth(style.anticipation * 0.75, style.anticipation, front.time);
            a = front.sparkle * hopping * ending * glint * style.gather_dots;
            if front.ring {
                let angle = p_hash(s.index, count, 1.0) * 2.0 * PI;
                let nearest = source.width().min(source.height()) / 2.0 + style.particle_gap + style.particle_flight;
                let away = nearest + (style.particle_reach - nearest).max(0.0) * p_hash(s.index, count, 2.0);
                let d = away - style.particle_flight * along * along;
                x = mid_x + angle.cos() * d;
                y = mid_y + angle.sin() * d;
            } else {
                let half = if front.sideways { source.height() } else { source.width() } / 2.0;
                let face = if front.sideways { source.width() } else { source.height() } / 2.0;
                let across = (p_hash(s.index, count, 1.0) * 2.0 - 1.0) * (half + 24.0);
                let nearest = style.particle_gap + style.particle_flight;
                let away = nearest + (style.particle_reach - nearest).max(0.0) * p_hash(s.index, count, 2.0);
                let corner = source.width().min(source.height()) / 2.0;
                let far = face + away;
                let landing = across.clamp(-half + corner, (half - corner).max(-half + corner));
                let (sx, sy) =
                    if front.sideways { (mid_x + far, mid_y + across) } else { (mid_x + across, mid_y - far) };
                let dx = if front.sideways { mid_x + face } else { mid_x + landing } - sx;
                let dy = if front.sideways { mid_y + landing } else { mid_y - face } - sy;
                let len = dx.hypot(dy).max(1.0);
                let travelled = style.particle_flight * along * along;
                x = sx + dx / len * travelled;
                y = sy + dy / len * travelled;
            }
        } else {
            let burning = 1.0 - smooth(s.life * 0.55, s.life, front.flying);
            a = burning * glint;
            let swaying = s.sway * (s.sway_rate * front.flying + s.phase).sin() * (front.flying / 0.25).min(1.0);
            if front.ring {
                let edge = source.width().min(source.height()) / 2.0;
                let d = edge + ((front.radius - edge) * s.pace + s.drift * front.flying) * spread;
                let (dx, dy) = (s.heading.cos(), s.heading.sin());
                x = front.ox + dx * d - dy * swaying;
                y = front.oy + dy * d + dx * swaying;
            } else {
                let start = source.width().min(source.height()) / 2.0;
                let widening = 1.0 + FAN * front.moved * s.pace * spread;
                let len = if front.sideways { source.height() } else { source.width() };
                let xx = s.column * len / 2.0 * widening + swaying;
                let h = (start + (front.radius - start) * s.pace * spread) * (1.0 - BOW * s.column * s.column)
                    + s.drift * front.flying * spread;
                let (cs, sn) = (front.tilt.cos(), front.tilt.sin());
                x = front.ox + cs * xx + sn * h;
                y = front.oy + sn * xx - cs * h;
            }
        }
        if a > 0.003 {
            out.push((vec2(x, y), a.min(1.0), s.size));
        }
    }
}

/* ── Colour ── */

fn oklab(c: [f32; 3]) -> [f32; 3] {
    let lin = |v: f32| {
        let x = v as f64 / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (lin(c[0]), lin(c[1]), lin(c[2]));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        (0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s) as f32,
        (1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s) as f32,
        (0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s) as f32,
    ]
}

/* ── The wave ── */

/// What a [`DistortionWave`] did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WaveEvents {
    /// The front left its source this frame, after the anticipation.
    pub launched: bool,
    /// The wave finished this frame: `Some(true)` after running out,
    /// `Some(false)` after running back.
    pub finished: Option<bool>,
}

/// A distortion wave: start it, show it every frame, and change the screen
/// under it as its front passes.
///
/// ```
/// # use rust_glass::prelude::*;
/// # use rust_glass::wave::{DistortionWave, WaveStyle, WaveType};
/// # fn f(ctx: &mut Context, wave: &mut DistortionWave, button: Rect, sent: &mut bool) {
/// // On a tap of the Confirm button:
/// wave.start(button, None);
/// // Every frame, after the screen is drawn:
/// let events = wave.show(ctx);
/// if wave.reached(vec2(180.0, 200.0)) {
///     *sent = true; // The amount turns into the receipt as the front passes it.
/// }
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct DistortionWave {
    /// Its numbers.
    pub style: WaveStyle,
    /// Draw it for a light surface (fainter colour, near-black sparks).
    pub light: bool,
    id: Id,
    progress: f32,
    /// 1 running out, -1 running back, 0 at rest.
    direction: f32,
    source: Rect,
    focus: Option<Vec2>,
    launched: bool,
    sparks: Vec<Spark>,
    spots: Vec<(Vec2, f32, f32)>,
    front: Front,
    /// The style the sparks were made for.
    tuned: Option<WaveStyle>,
    /// Running back: from where, and for how long so far.
    back_from: f32,
    back_t: f32,
}

impl DistortionWave {
    /// A wave in `style`, at rest.
    pub fn new(style: WaveStyle) -> Self {
        Self {
            style,
            light: false,
            id: Id::new("distortion wave"),
            progress: 0.0,
            direction: 0.0,
            source: Rect::NOTHING,
            focus: None,
            launched: false,
            sparks: Vec::new(),
            spots: Vec::new(),
            front: Front::default(),
            tuned: None,
            back_from: 0.0,
            back_t: 0.0,
        }
    }

    /// Sets it off from `source`, leaning towards `focus` where the source
    /// was touched, if given.
    pub fn start(&mut self, source: Rect, focus: Option<Vec2>) {
        self.source = source;
        self.focus = focus.filter(|f| source.expand(8.0).contains(*f));
        self.progress = 0.0;
        self.direction = 1.0;
        self.launched = false;
    }

    /// Runs it back into its source, quicker than it came.
    pub fn reverse(&mut self) {
        if self.progress > 0.0 {
            self.direction = -1.0;
            self.back_from = self.progress;
            self.back_t = 0.0;
        }
    }

    /// Straight back to rest, with no wave.
    pub fn reset(&mut self) {
        self.progress = 0.0;
        self.direction = 0.0;
        self.launched = false;
    }

    /// Its progress, from 0 to 1 of [`WaveStyle::duration`].
    pub fn progress(&self) -> f32 {
        self.progress
    }

    /// It is running.
    pub fn is_running(&self) -> bool {
        self.direction != 0.0
    }

    /// Seconds since it left its source, after the anticipation.
    pub fn flying(&self) -> f32 {
        self.front.flying
    }

    /// Whether the front has passed `point` (in points), running out.
    pub fn reached(&self, point: Vec2) -> bool {
        self.direction >= 0.0 && self.front.launched && front_distance(&self.front, point) < 0.0
    }

    /// Advances it and draws it over everything on screen. Call it every
    /// frame, after the screen.
    pub fn show(&mut self, ctx: &mut Context) -> WaveEvents {
        let mut events = WaveEvents::default();
        if self.tuned.as_ref() != Some(&self.style) {
            self.sparks = make_sparks(&self.style);
            self.tuned = Some(self.style.clone());
        }
        let style = if self.light { self.style.for_light_surface() } else { self.style.clone() };
        let total = style.duration().max(0.01);
        if self.direction > 0.0 {
            self.progress = (self.progress + ctx.dt / total).min(1.0);
            if !self.launched && self.progress * total >= style.anticipation {
                self.launched = true;
                events.launched = true;
            }
            if self.progress >= 1.0 {
                self.direction = 0.0;
                events.finished = Some(true);
            }
        } else if self.direction < 0.0 {
            // Back on the wave's easing, quick through the end of its life,
            // so the collapse answers at once.
            self.back_t += ctx.dt * style.return_speed / total;
            let e = style.ease;
            self.progress = self.back_from * (1.0 - bezier_at(e[0], e[1], e[2], e[3], self.back_t.min(1.0)));
            if self.back_t >= 1.0 {
                self.progress = 0.0;
                self.direction = 0.0;
                events.finished = Some(false);
            }
        }
        if self.progress <= 0.0 || self.progress >= 1.0 {
            self.front = Front::default();
            return events;
        }
        ctx.request_repaint();
        let screen = ctx.screen;
        let size = screen.size();
        let front = wave_front(self.progress, self.source, size, &style, self.focus);
        self.front = front;
        let acting = front.energy > 0.0;
        let pal_count = style.palette.colors.len().clamp(1, 9);
        let mut pal = [[0.0f32; 4]; 9];
        for (i, slot) in pal.iter_mut().enumerate() {
            let c = oklab(style.palette.colors[i.min(pal_count - 1)]);
            *slot = [c[0], c[1], c[2], 0.0];
        }
        let lumps = rim_lumps(front.time, size, style.corner_radius, style.rim_pulse);
        let ahead = oklab(style.palette.ahead);
        let behind = oklab(style.palette.behind);
        let u = WaveUniform {
            f: [
                [front.ox, front.oy, front.spine, front.radius],
                [front.squash, front.time, front.energy, front.swell],
                [size.x, size.y, front.gravity, front.glow],
                [front.clear_radius, front.rim, front.tilt, front.ring as u32 as f32],
                [front.hold, front.launched as u32 as f32, front.hair_clear_radius, 0.0],
            ],
            lens: [
                (acting || front.gravity > 0.0) as u32 as f32,
                style.amplitude,
                style.lens_width,
                style.aberration,
            ],
            blur: [if acting { style.blur.max(NEAR) } else { 0.0 }, style.blur_ahead, style.blur_behind, NEAR],
            band: [style.lead, style.tail, style.strength, self.light as u32 as f32],
            rim: [style.rim_width, style.rim_softness, style.corner_radius, style.rim_unevenness],
            hair: [style.rim_pulse, style.hairline_width, style.hairline_opacity, style.hairline_white],
            ahead: [ahead[0], ahead[1], ahead[2], pal_count as f32],
            behind: [behind[0], behind[1], behind[2], 0.0],
            pal,
            lumps,
        };
        let layer = ctx.layer(self.id, Order::Tooltip);
        let mut painter = ctx.painter(layer, Rect::EVERYTHING);
        painter.wave(screen, &u, style.blur.max(NEAR));
        // The sparks: flat dots, white on a dark surface, near-black on a
        // light one.
        let mut spots = std::mem::take(&mut self.spots);
        spark_spots(&self.sparks, &front, self.source, &style, &mut spots);
        let ink = if self.light { Color::gray(0.05) } else { Color::WHITE };
        for (at, a, size) in &spots {
            painter.fill(Rect::from_center_size(*at, Vec2::splat(*size)), crate::material::Corner::Capsule, ink.fade(*a));
        }
        self.spots = spots;
        events
    }
}

/// The near blur of the screen under the wave, in points.
const NEAR: f32 = 7.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_gathers_then_crosses_the_screen() {
        let style = WaveStyle::new(WaveType::Vertical);
        let source = Rect::from_min_size(vec2(20.0, 760.0), vec2(350.0, 58.0));
        let size = vec2(390.0, 844.0);
        let before = wave_front(0.05, source, size, &style, None);
        assert!(!before.launched && before.gravity > 0.0, "it pulls in first");
        let late = wave_front(0.9, source, size, &style, None);
        assert!(late.launched && late.has_cleared, "it has crossed the screen");
        // The top of the screen is reached after the bottom.
        let mid = wave_front((style.anticipation + 0.3) / style.duration(), source, size, &style, None);
        assert!(front_distance(&mid, vec2(195.0, 700.0)) < front_distance(&mid, vec2(195.0, 100.0)));
    }
}
