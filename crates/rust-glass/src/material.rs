//! The glass material: corner shapes, material parameters and presets, and
//! glass elements ready to paint.

use crate::color::Color;
use crate::geometry::{Rect, Vec2, lerp, vec2};

/// The shape of a rectangle's corners.
///
/// Rounded corners are continuous: the curvature ramps up instead of jumping
/// where the straight edge ends, as on Apple platforms. A plain number
/// converts to [`Corner::Radius`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    /// Continuous corners that look like a circular corner of this radius.
    Radius(f32),
    /// Fully rounded ends, slightly squared off the way iOS draws them.
    Capsule,
    /// A capsule of size `base` stretched to the size of the rectangle, each
    /// axis on its own. `power` above 2 squares the shoulders off.
    Stretched {
        /// Size of the capsule before stretching.
        base: Vec2,
        /// Exponent of the corner curve. 2 is a circle.
        power: f32,
    },
    /// Circular corners of this radius, without the continuous curve.
    Circular(f32),
    /// Apple's continuous corner of menus (SwiftUI `.continuous`): the curve
    /// starts 1.53 radii out and meets the circle's diagonal tighter.
    Apple(f32),
}

impl From<f32> for Corner {
    fn from(radius: f32) -> Self {
        Corner::Radius(radius)
    }
}

impl Corner {
    /// Returns the corner radii and the exponent of the corner curve for a
    /// rectangle of `size`.
    pub fn resolve(self, size: Vec2) -> (Vec2, f32) {
        let half = Vec2::splat(size.x.min(size.y) * 0.5);
        match self {
            Corner::Capsule => {
                // Extend the curve along the long side for a smooth transition.
                let mut r = half * 1.16;
                r = r.min(size * 0.5);
                // Nearly square shapes stay circles.
                let k = ((size.x.max(size.y) / size.x.min(size.y).max(0.1)) - 1.0).clamp(0.0, 0.3) / 0.3;
                (half.lerp(r, k), lerp(2.0, 2.18, k))
            }
            Corner::Stretched { base, power } => {
                let (r, _) = Corner::Capsule.resolve(base);
                (vec2(r.x * size.x / base.x.max(0.1), r.y * size.y / base.y.max(0.1)), power)
            }
            Corner::Radius(r) => {
                // A superellipse of extent 1.35r and exponent 2.83 touches a
                // circle of radius r on the diagonal.
                let want = r * 1.35;
                let room = (half.x - r).max(0.0) / (want - r).max(0.01);
                let k = room.clamp(0.0, 1.0);
                (Vec2::splat(lerp(r.min(half.x), want, k).max(0.01)), lerp(2.0, 2.83, k))
            }
            Corner::Circular(r) => (Vec2::splat(r.min(half.x)), 2.0),
            Corner::Apple(r) => {
                // With no room left for the long ramp it closes into a circle.
                let want = r * 1.528;
                let k = ((half.x - r).max(0.0) / (want - r).max(0.01)).clamp(0.0, 1.0);
                (Vec2::splat(lerp(r.min(half.x), want, k).max(0.01)), lerp(2.0, 3.26, k))
            }
        }
    }
}

/// The optical parameters of glass. Lengths are in points.
///
/// The surface is flat in the middle and curves down near its outline.
/// Light passing through the curved part bends towards the middle, so the
/// edge shows the backdrop from further inside. Start from a preset such as
/// [`Material::REGULAR`] and change what you need.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// How far the curved edge bends the backdrop towards the middle.
    pub refraction: f32,
    /// Width of the curved edge, measured inwards from the outline.
    pub depth: f32,
    /// Bend in the opposite direction, in a thin ring right at the outline.
    pub outer_refraction: f32,
    /// Width of the outer ring.
    pub outer_depth: f32,
    /// Outward bend in a wide zone further in, like the raised shoulder of a
    /// drop of liquid.
    pub pinch: f32,
    /// Width of the pinch zone.
    pub pinch_width: f32,
    /// 0 bends equally in all directions. At 1 the main bend works only
    /// sideways and the pinch only up and down.
    pub sideways: f32,
    /// Separation of colors at the edge, as a fraction of the bend.
    pub dispersion: f32,
    /// 0 separates colors evenly around the outline. At 1 only the corners
    /// do, with the order of the colors alternating from corner to corner.
    pub corner_dispersion: f32,
    /// Blur radius of the backdrop.
    pub blur: f32,
    /// Magnification of the backdrop. 1 shows it at its real size.
    pub magnify: f32,
    /// Range the backdrop brightness is mapped to on light glass, as
    /// `(darkest, brightest)`.
    pub light_range: (f32, f32),
    /// Range the backdrop brightness is mapped to on dark glass.
    pub dark_range: (f32, f32),
    /// Color saturation of the backdrop. 1 keeps it unchanged.
    pub saturation: f32,
    /// Strength of the bright edge that catches the light.
    pub rim: f32,
    /// Width of the bright edge.
    pub rim_width: f32,
    /// Part of the bright edge that shows all around, whatever the light
    /// direction.
    pub rim_base: f32,
    /// Strength of the thin dark line just inside the outline.
    pub dark_edge: f32,
    /// Light from the surroundings that spills onto the edge.
    pub light_spill: f32,
    /// Glow on the side facing away from the light.
    pub inner_glow: f32,
    /// Shade on the side facing the light.
    pub inner_shadow: f32,
    /// Opacity of the drop shadow.
    pub shadow: f32,
    /// Blur radius of the drop shadow.
    pub shadow_radius: f32,
    /// Downward offset of the drop shadow.
    pub shadow_y: f32,
    /// How much of the color of the light passing through the shadow carries,
    /// from 0 (gray) to 1.
    pub shadow_tint: f32,
    /// Colored glass. The alpha is the strength of the color.
    pub tint: Option<Color>,
    /// How much the tint follows the brightness of the backdrop. 0 is a flat
    /// fill.
    pub tint_follow: f32,
    /// How much [`Theme::glass_tint`](crate::Theme::glass_tint) and reduced
    /// transparency change this material, from 0 to 1. Use 0 for glass that
    /// must stay clear, such as a lens above its own label.
    pub glass_tint_response: f32,
    /// How much the user's [`GlassStyle`] changes this material, from 0
    /// (not at all) to 1. Lifted thumbs, the tab bar's blob and plain blurs
    /// use 0: they look the same in every style.
    pub style_response: f32,
    /// How liquid the glass feels in motion, from 0 (rigid) to 1. Liquid
    /// glass stretches more as it speeds up and slows down, and wobbles
    /// longer before it settles. 0.5 is the default of every preset.
    pub liquidity: f32,
}

impl Material {
    /// Controls and bars. Readable over any content.
    pub const REGULAR: Material = Material {
        refraction: 17.0,
        depth: 13.0,
        outer_refraction: 3.0,
        outer_depth: 4.0,
        pinch: 0.0,
        pinch_width: 20.0,
        sideways: 0.0,
        dispersion: 0.10,
        corner_dispersion: 0.0,
        blur: 4.2,
        magnify: 1.0,
        light_range: (0.62, 1.0),
        dark_range: (0.06, 0.52),
        saturation: 1.45,
        rim: 0.75,
        rim_width: 0.8,
        rim_base: 0.34,
        dark_edge: 0.22,
        light_spill: 0.18,
        inner_glow: 0.16,
        inner_shadow: 0.05,
        shadow: 0.16,
        shadow_radius: 16.0,
        shadow_y: 6.0,
        shadow_tint: 0.35,
        tint: None,
        tint_follow: 1.0,
        glass_tint_response: 1.0,
        style_response: 1.0,
        liquidity: 0.5,
    };

    /// Clear glass that stays transparent, for controls over photos and video.
    pub const CLEAR: Material = Material {
        refraction: 24.0,
        depth: 18.0,
        outer_refraction: 4.0,
        outer_depth: 4.0,
        dispersion: 0.20,
        blur: 0.5,
        light_range: (0.10, 1.0),
        dark_range: (0.04, 0.92),
        saturation: 1.25,
        rim: 0.85,
        inner_glow: 0.12,
        inner_shadow: 0.07,
        ..Material::REGULAR
    };

    /// Menus, sheets, windows and panels: thicker, with a deeper shadow and
    /// softer light.
    pub const THICK: Material = Material {
        refraction: 34.0,
        depth: 26.0,
        outer_refraction: 4.0,
        outer_depth: 5.0,
        dispersion: 0.10,
        blur: 11.0,
        light_range: (0.68, 1.0),
        dark_range: (0.09, 0.44),
        saturation: 1.6,
        shadow: 0.26,
        shadow_radius: 34.0,
        shadow_y: 14.0,
        light_spill: 0.26,
        inner_glow: 0.10,
        ..Material::REGULAR
    };

    /// An open menu, measured from iOS 26's: a bright, heavily frosted glass
    /// with a soft shadow, a fine outline and a light, sharp rim where the
    /// light falls on its edge; its edge bends little. A morph menu turns
    /// into it as it opens.
    pub const MENU: Material = Material {
        refraction: 8.0,
        depth: 8.0,
        blur: 16.0,
        light_range: (0.65, 0.99),
        saturation: 2.3,
        rim: 1.0,
        rim_width: 1.4,
        rim_base: 0.2,
        dark_edge: 0.15,
        shadow: 0.105,
        shadow_radius: 22.0,
        shadow_y: 10.0,
        ..Material::THICK
    };

    /// The lens a slider, switch or segment thumb turns into while it is held.
    pub const LENS: Material = Material {
        refraction: 20.0,
        depth: 9.4,
        outer_refraction: 6.0,
        outer_depth: 1.6,
        dispersion: 0.17,
        blur: 0.0,
        light_range: (0.15, 1.0),
        dark_range: (0.06, 1.0),
        saturation: 1.06,
        rim: 1.0,
        rim_width: 0.75,
        rim_base: 0.06,
        dark_edge: 0.92,
        light_spill: 0.0,
        inner_glow: 0.20,
        inner_shadow: 0.09,
        shadow: 0.17,
        shadow_radius: 9.0,
        shadow_y: 5.0,
        shadow_tint: 0.95,
        glass_tint_response: 0.0,
        style_response: 0.0,
        ..Material::REGULAR
    };

    /// The selection of a tab bar while it is held: a clear blob that stands
    /// out from the bar. A thin rim shows the bar from further inside, and
    /// the wide zone behind it pulls the edge of the bar inwards.
    pub const BLOB: Material = Material {
        refraction: 24.0,
        depth: 8.0,
        outer_refraction: 0.0,
        outer_depth: 2.0,
        pinch: 6.0,
        pinch_width: 26.0,
        dispersion: 1.2,
        corner_dispersion: 0.3,
        light_range: (0.0, 1.0),
        dark_range: (0.0, 1.0),
        saturation: 1.05,
        rim: 0.55,
        rim_width: 0.6,
        rim_base: 0.12,
        dark_edge: 0.0,
        inner_glow: 0.05,
        inner_shadow: 0.0,
        shadow: 0.13,
        shadow_radius: 11.0,
        shadow_y: 5.0,
        shadow_tint: 0.2,
        ..Material::LENS
    };

    /// Bends the tab labels under [`Material::BLOB`]: near its outline they
    /// smear inwards.
    pub const BLOB_LABELS: Material = Material {
        refraction: 23.0,
        depth: 16.0,
        outer_refraction: 0.0,
        pinch: 0.0,
        sideways: 0.5,
        dispersion: 0.18,
        corner_dispersion: 0.0,
        saturation: 1.0,
        inner_glow: 0.0,
        shadow: 0.0,
        ..Material::BLOB
    };

    /// Glass that only blurs: no bend, edge, light, shadow or tint. See
    /// [`Painter::blur`](crate::Painter::blur).
    pub fn blur(radius: f32) -> Material {
        Material {
            refraction: 0.0,
            depth: 0.1,
            outer_refraction: 0.0,
            outer_depth: 0.1,
            pinch: 0.0,
            dispersion: 0.0,
            corner_dispersion: 0.0,
            blur: radius,
            magnify: 1.0,
            light_range: (0.0, 1.0),
            dark_range: (0.0, 1.0),
            saturation: 1.0,
            rim: 0.0,
            rim_base: 0.0,
            dark_edge: 0.0,
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            shadow: 0.0,
            shadow_radius: 0.0,
            shadow_y: 0.0,
            shadow_tint: 0.0,
            tint: None,
            glass_tint_response: 0.0,
            style_response: 0.0,
            ..Material::REGULAR
        }
    }

    /// Returns the material colored with `color`. Its alpha is the strength.
    pub fn tinted(mut self, color: Color) -> Self {
        self.tint = Some(color);
        self
    }

    /// Returns a material that looks the same on an element `k` times as
    /// large.
    pub fn scaled(mut self, k: f32) -> Material {
        self.refraction *= k;
        self.depth *= k;
        self.outer_refraction *= k;
        self.outer_depth *= k;
        self.pinch *= k;
        self.pinch_width *= k;
        self.rim_width *= k.max(1.0).sqrt();
        self.shadow_radius *= k;
        self.shadow_y *= k;
        self
    }

    /// Mixes towards `other`: `t` = 0 gives `self`, 1 gives `other`. Used
    /// when one kind of glass turns into another.
    pub fn lerp(&self, other: &Material, t: f32) -> Material {
        let o = other;
        let l = |a: f32, b: f32| lerp(a, b, t);
        let l2 = |a: (f32, f32), b: (f32, f32)| (l(a.0, b.0), l(a.1, b.1));
        Material {
            refraction: l(self.refraction, o.refraction),
            depth: l(self.depth, o.depth),
            outer_refraction: l(self.outer_refraction, o.outer_refraction),
            outer_depth: l(self.outer_depth, o.outer_depth),
            pinch: l(self.pinch, o.pinch),
            pinch_width: l(self.pinch_width, o.pinch_width),
            sideways: l(self.sideways, o.sideways),
            dispersion: l(self.dispersion, o.dispersion),
            corner_dispersion: l(self.corner_dispersion, o.corner_dispersion),
            blur: l(self.blur, o.blur),
            magnify: l(self.magnify, o.magnify),
            light_range: l2(self.light_range, o.light_range),
            dark_range: l2(self.dark_range, o.dark_range),
            saturation: l(self.saturation, o.saturation),
            rim: l(self.rim, o.rim),
            rim_width: l(self.rim_width, o.rim_width),
            rim_base: l(self.rim_base, o.rim_base),
            dark_edge: l(self.dark_edge, o.dark_edge),
            light_spill: l(self.light_spill, o.light_spill),
            inner_glow: l(self.inner_glow, o.inner_glow),
            inner_shadow: l(self.inner_shadow, o.inner_shadow),
            shadow: l(self.shadow, o.shadow),
            shadow_radius: l(self.shadow_radius, o.shadow_radius),
            shadow_y: l(self.shadow_y, o.shadow_y),
            shadow_tint: l(self.shadow_tint, o.shadow_tint),
            tint: match (self.tint, o.tint) {
                (None, None) => None,
                (Some(a), Some(b)) => Some(mix_tint(a, b, t)),
                (Some(a), None) => Some(a.fade(1.0 - t)),
                (None, Some(b)) => Some(b.fade(t)),
            },
            tint_follow: l(self.tint_follow, o.tint_follow),
            glass_tint_response: l(self.glass_tint_response, o.glass_tint_response),
            style_response: l(self.style_response, o.style_response),
            liquidity: l(self.liquidity, o.liquidity),
        }
    }
}

/// Mixes two tints by what each actually covers, so fading towards a clear one
/// keeps its colour. Mixed channel by channel, white on its way to clear black
/// passed through a half see-through grey, which showed as a grey shape where a
/// menu folded back into a bare icon.
fn mix_tint(a: Color, b: Color, t: f32) -> Color {
    let alpha = lerp(a.a, b.a, t);
    if alpha <= 1e-4 {
        return a.fade(0.0);
    }
    let ch = |x: f32, y: f32| lerp(x * a.a, y * b.a, t) / alpha;
    Color { r: ch(a.r, b.r), g: ch(a.g, b.g), b: ch(a.b, b.b), a: alpha }
}

/// The user's glass: one setting that changes every glass element at once,
/// as Artefact's Liquid glass setting does. Each value multiplies what a
/// material was designed with, so a sheet keeps its heavier frost relative to
/// a button. [`GlassStyle::DEFAULT`] changes nothing.
///
/// Set it in [`Theme::glass_style`](crate::Theme::glass_style). Persist it
/// under keys of your choice; the fields are plain numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassStyle {
    /// Multiplies the blur of the backdrop.
    pub blur: f32,
    /// Multiplies the width of the curved edge that bends the backdrop.
    pub refraction_height: f32,
    /// Multiplies how far the edge bends the backdrop.
    pub refraction_amount: f32,
    /// A domed surface: the curve reaches further in and the middle
    /// magnifies a little.
    pub depth_effect: bool,
    /// A prismatic edge: colors split further apart where the glass bends.
    pub chromatic_aberration: bool,
    /// Multiplies the color saturation of the backdrop.
    pub saturation: f32,
    /// Added to the brightness of the glass, from -1 to 1.
    pub brightness: f32,
    /// How milky the glass is: above 1 more of its own wash, below 1 clearer.
    pub tint: f32,
    /// Multiplies the bright edge that catches the light.
    pub highlight: f32,
}

impl Default for GlassStyle {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl GlassStyle {
    /// The glass as designed.
    pub const DEFAULT: GlassStyle = GlassStyle {
        blur: 1.0,
        refraction_height: 1.0,
        refraction_amount: 1.0,
        depth_effect: false,
        chromatic_aberration: false,
        saturation: 1.0,
        brightness: 0.0,
        tint: 1.0,
        highlight: 1.0,
    };
    /// Heavier frost and wash: text stays legible over busy pages.
    pub const FROSTED: GlassStyle =
        GlassStyle { blur: 2.4, tint: 1.8, refraction_amount: 0.7, saturation: 0.87, ..Self::DEFAULT };
    /// Clear, strongly bent glass with a prismatic edge.
    pub const CRYSTAL: GlassStyle = GlassStyle {
        blur: 0.3,
        refraction_height: 1.5,
        refraction_amount: 1.6,
        depth_effect: true,
        chromatic_aberration: true,
        tint: 0.6,
        saturation: 1.13,
        ..Self::DEFAULT
    };
    /// No bend, and for blur a single lookup in a small level of the blur
    /// chain, for slower phones: the lightest glass to draw. A heavier wash
    /// does the rest, so labels still read.
    pub const LITE: GlassStyle =
        GlassStyle { blur: 0.0, refraction_height: 0.0, refraction_amount: 0.0, tint: 2.2, ..Self::DEFAULT };
    /// The styles by name, for a picker.
    pub const PRESETS: [(&'static str, GlassStyle); 4] =
        [("Default", Self::DEFAULT), ("Frosted", Self::FROSTED), ("Crystal", Self::CRYSTAL), ("Lite", Self::LITE)];

    /// Returns `m` in this style, as far as its
    /// [`style_response`](Material::style_response) lets it change.
    pub fn apply(&self, m: &Material) -> Material {
        let w = m.style_response.clamp(0.0, 1.0);
        if w <= 0.0 || *self == Self::DEFAULT {
            return *m;
        }
        let mut s = *m;
        s.blur = m.blur * self.blur.max(0.0);
        // Glass carries labels, so a clearer style still frosts what is behind
        // them: about 60 % of the material's own blur, at least 3 pt, never more
        // than its own. A style with no blur at all gets the near free blur of
        // Painter::glass instead.
        if s.blur > 0.0 {
            s.blur = s.blur.max((m.blur * 0.6).max(3.0).min(m.blur));
        }
        let height = self.refraction_height.max(0.0) * if self.depth_effect { 1.25 } else { 1.0 };
        let amount = self.refraction_amount.max(0.0);
        s.depth = (m.depth * height).max(0.1);
        s.outer_depth = (m.outer_depth * height).max(0.1);
        s.pinch_width = (m.pinch_width * height).max(0.1);
        s.refraction = m.refraction * amount;
        s.outer_refraction = m.outer_refraction * amount;
        s.pinch = m.pinch * amount;
        if self.depth_effect {
            s.magnify = m.magnify * 1.05;
        }
        if self.chromatic_aberration {
            s.dispersion = (m.dispersion * 2.2).max(0.22);
        }
        s.saturation = m.saturation * self.saturation.max(0.0);
        s.rim = m.rim * self.highlight.max(0.0);
        // The wash: light glass lifts its darkest backdrop towards white. A
        // colored button keeps its color.
        let k = self.tint.clamp(0.05, 4.0);
        s.light_range.0 = (1.0 - (1.0 - m.light_range.0) / k).clamp(0.0, 0.97);
        if k >= 1.0 {
            // Dark glass draws its range in towards a dark mid tone, so a heavy
            // wash (Lite) stays a little lighter than the card under it
            // instead of sinking to black.
            let mid = 0.24;
            let pull = |v: f32| (mid + (v - mid) / k).clamp(0.0, 1.0);
            s.dark_range = (pull(m.dark_range.0), pull(m.dark_range.1));
        } else {
            // A thinner wash (Crystal) lets more of the backdrop through, but
            // only so far that labels keep their contrast: light glass stays
            // within 0.06 of its own darkest, and dark glass within 0.08 of its
            // own brightest, which keeps a dark button from vanishing over a
            // bright sky.
            s.light_range.0 = s.light_range.0.max(m.light_range.0 - 0.06);
            s.dark_range.1 = (m.dark_range.1 / k).min(m.dark_range.1 + 0.08).clamp(m.dark_range.0 + 0.02, 1.0);
        }
        let b = self.brightness.clamp(-1.0, 1.0);
        if b != 0.0 {
            let lift = |r: (f32, f32)| ((r.0 + b).clamp(0.0, 1.0), (r.1 + b).clamp(0.0, 1.0));
            s.light_range = lift(s.light_range);
            s.dark_range = lift(s.dark_range);
        }
        if w >= 1.0 { s } else { m.lerp(&s, w) }
    }
}

/// The variants of Apple's Liquid Glass (iOS 26) that
/// [`Theme::experimental_glass`](crate::Theme::experimental_glass) draws.
/// Their values were measured in the iOS 26.5 simulator, over synthetic
/// backgrounds, by the Liquid Glass study; tinted glass is `Regular` with a
/// tint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppleGlass {
    /// `.regular`: two classes by size. Small glass switches between a light
    /// and a dark glass with what is behind it; large glass keeps the
    /// appearance, blurs more and saturates strongly.
    Regular,
    /// `.clear`: nearly transparent, the same in light and dark.
    Clear,
}

/// The optics of one Apple glass element, resolved for its size and
/// darkness. Lengths are in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppleOptics {
    /// The backdrop's range `(darkest, brightest)`, after saturation.
    pub range: (f32, f32),
    /// Saturation of the backdrop around its luma.
    pub saturation: f32,
    /// Standard deviation of the Gaussian blur of the backdrop.
    pub blur_sigma: f32,
    /// Width of the band at the outline that bends the backdrop.
    pub depth: f32,
    /// How far the band bends the backdrop inwards at the outline.
    pub refraction: f32,
    /// Strength of the rim as a screen blend at its brightest, on light and
    /// clear glass. On dark glass the shader makes it 0.15 + 0.22 times the
    /// backdrop's luma, as measured.
    pub rim: f32,
    /// How much a tint follows the backdrop's brightness.
    pub tint_follow: f32,
}

impl AppleOptics {
    /// Moves these optics along the clear-to-tinted setting `t` of iOS 27,
    /// for glass of `darkness`. 0.5 leaves them as they are (Apple's glass
    /// as measured). Towards 0 they go to Apple's clear glass and a little
    /// beyond, as iOS 27 beta 5 made its clear end clearer; towards 1 to a
    /// nearly opaque fill of the light or dark tone. Both ends are estimates:
    /// the setting could not be set in the simulator, so they are not
    /// measured.
    pub fn clear_to_tinted(self, t: f32, darkness: f32) -> AppleOptics {
        let t = t.clamp(0.0, 1.0);
        if t == 0.5 {
            return self;
        }
        let mut o = self;
        if t < 0.5 {
            let k = (0.5 - t) / 0.5;
            // Clearer than clear: a lift of 8 and no blur to speak of.
            o.range = (lerp(o.range.0, 0.03, k), lerp(o.range.1, 1.03, k));
            o.saturation = lerp(o.saturation, 1.0, k);
            o.blur_sigma = lerp(o.blur_sigma, 1.0, k);
        } else {
            let k = (t - 0.5) / 0.5;
            let d = darkness.clamp(0.0, 1.0);
            // 5 % of the backdrop over a light or dark fill.
            let fill = (lerp(0.925, 0.10, d), lerp(0.975, 0.15, d));
            o.range = (lerp(o.range.0, fill.0, k), lerp(o.range.1, fill.1, k));
            o.saturation = lerp(o.saturation, 1.0, k);
            o.blur_sigma = lerp(o.blur_sigma, o.blur_sigma.max(8.0), k);
        }
        o
    }
}

impl AppleGlass {
    /// The smallest side, in points, from which glass is of the large class
    /// (measured between 64 and 72).
    pub const LARGE: f32 = 68.0;

    /// The optics of an element whose smaller side is `min_dim` points, at
    /// `darkness` from 0 (light glass) to 1 (dark glass).
    pub fn optics(self, min_dim: f32, darkness: f32, reduce_transparency: bool, increase_contrast: bool) -> AppleOptics {
        let d = darkness.clamp(0.0, 1.0);
        let mix = |a: (f32, f32), b: (f32, f32)| (lerp(a.0, b.0, d), lerp(a.1, b.1, d));
        let large = min_dim >= Self::LARGE;
        // The band is a third of the smaller side, at most 20 pt, and bends
        // about 2.3 times its width at the outline, at most 43 pt (fitted to
        // the bend decoded through clear glass of 24 to 160 pt).
        let depth = (0.33 * min_dim).min(20.0);
        let refraction = (2.3 * depth).min(43.0);
        match self {
            AppleGlass::Clear => {
                let range = if reduce_transparency {
                    mix((0.259, 0.765), (0.043, 0.493))
                } else if increase_contrast {
                    (0.075, 0.775)
                } else {
                    (0.075, 1.115)
                };
                AppleOptics { range, saturation: 1.0, blur_sigma: 1.5, depth, refraction, rim: 0.66, tint_follow: 0.0 }
            }
            AppleGlass::Regular => {
                let (light, dark, saturation, sigma) = if large {
                    let sigma = lerp((0.047 * min_dim).min(7.2), (0.055 * min_dim).min(9.5), d);
                    ((0.694, 0.98), (0.076, 0.36), 2.2, sigma)
                } else {
                    // Least squares lines through the measured curves; small dark
                    // glass is not affine. Saturation fitted to red, green, yellow
                    // and the two mixed colours with the shader's Rec. 709 model.
                    ((0.581, 1.015), (0.069, 0.522), lerp(1.3, 1.5, d), 2.6)
                };
                let range = if reduce_transparency {
                    mix((0.935, 0.965), (0.07, 0.10))
                } else if increase_contrast {
                    mix((0.906, 0.973), (0.045, 0.25))
                } else {
                    mix(light, dark)
                };
                AppleOptics {
                    range,
                    saturation,
                    blur_sigma: sigma,
                    depth,
                    refraction,
                    rim: 0.66,
                    tint_follow: lerp(1.0, 0.0, d),
                }
            }
        }
    }
}

/// One shape of a glass element. Shapes of one element that come close fuse
/// like drops of liquid.
#[derive(Clone, Copy, Debug)]
pub struct GlassShape {
    /// Where the shape is.
    pub rect: Rect,
    /// Its corners.
    pub corner: Corner,
    /// A color for this shape only, instead of the material tint.
    pub tint: Option<Color>,
}

impl GlassShape {
    /// Creates a shape.
    pub fn new(rect: Rect, corner: impl Into<Corner>) -> Self {
        Self { rect, corner: corner.into(), tint: None }
    }
    /// Colors this shape only.
    pub fn tint(mut self, color: Option<Color>) -> Self {
        self.tint = color;
        self
    }
}

/// A glass element ready to paint with [`Painter::glass`](crate::Painter::glass).
///
/// Call [`Context::prepare_glass`](crate::Context::prepare_glass) before
/// painting, so the element adapts to what is behind it.
#[derive(Clone, Debug)]
pub struct Glass {
    /// The shapes of the element. Usually one.
    pub shapes: Vec<GlassShape>,
    /// The material.
    pub material: Material,
    /// Distance in points at which neighbouring shapes start to merge.
    pub fuse: f32,
    /// How formed the element is, from 0 (absent) to 1. It scales the optics,
    /// not just the opacity, so glass appears by thickening.
    pub presence: f32,
    /// 0 uses the light range of the material, 1 the dark range.
    pub darkness: f32,
    /// Extra shadow over busy content.
    pub shadow_boost: f32,
    /// Even brightening, used as press feedback.
    pub brightness: f32,
    /// Extra rotation of the highlights, in radians.
    pub light_bend: f32,
    /// Light under a finger or pointer that presses the glass: where it
    /// touches, in points, and how strong the light is, from 0 to 1. Set by
    /// [`PressEffect::apply`](crate::widgets::press::PressEffect::apply).
    pub glow: Option<(Vec2, f32)>,
    /// Radius of [`Self::glow`] in points; `None` sizes it to the glass.
    pub glow_radius: Option<f32>,
    /// Keeps this glass as it is drawn without
    /// [`Theme::experimental_glass`](crate::Theme::experimental_glass), for
    /// surfaces an app wants unchanged by it, such as its own cards.
    pub classic: bool,
    /// Measure the backdrop for this slot.
    pub(crate) stat_key: Option<u64>,
    /// The half size, in points, that limits the depth of the lens, instead
    /// of that of the smallest shape. See the morph in
    /// [`popup`](crate::widgets::popup::popup).
    pub(crate) depth_half: Option<f32>,
    /// Casts the material's drop shadow even though glass casts none by
    /// default: the open morph menu does, as on iOS.
    pub(crate) cast_shadow: bool,
    /// Never draw the inside at half resolution, for glass whose blur passes
    /// the threshold of that while what is under it must not change look.
    pub(crate) full_resolution: bool,
    /// Strength of a fine neutral line along the outline, dark on light
    /// glass, from 0 to 1: the outline of iOS's menus. Increase Contrast
    /// draws the same line at full strength on all glass.
    pub(crate) outline: f32,
    /// Where the glass will be while it moves or grows, in points: its
    /// backdrop is captured over all of it at once and kept while what is
    /// under it holds still, so a growing menu does not capture on every
    /// frame. It does not change how the glass looks.
    pub(crate) capture_hint: Option<Rect>,
}

impl Glass {
    /// Creates an element of one shape.
    pub fn new(rect: Rect, corner: impl Into<Corner>, material: Material) -> Self {
        Self::group(vec![GlassShape::new(rect, corner)], material)
    }
    /// Creates an element of several shapes that fuse where they come close.
    pub fn group(shapes: Vec<GlassShape>, material: Material) -> Self {
        Self {
            shapes,
            material,
            fuse: 12.0,
            presence: 1.0,
            darkness: 0.0,
            shadow_boost: 0.0,
            brightness: 0.0,
            light_bend: 0.0,
            glow: None,
            glow_radius: None,
            classic: false,
            stat_key: None,
            depth_half: None,
            cast_shadow: false,
            full_resolution: false,
            outline: 0.0,
            capture_hint: None,
        }
    }
    /// Sets [`Glass::presence`].
    pub fn presence(mut self, presence: f32) -> Self {
        self.presence = presence.clamp(0.0, 1.0);
        self
    }
    /// Sets [`Glass::glow`]: light at `position` with `strength` from 0 to 1.
    pub fn glow(mut self, position: Vec2, strength: f32) -> Self {
        self.glow = (strength > 0.001).then_some((position, strength.min(1.0)));
        self
    }
    /// Sets [`Glass::classic`]: experimental glass leaves this one alone.
    pub fn classic(mut self) -> Self {
        self.classic = true;
        self
    }
    /// Sets [`Glass::fuse`].
    pub fn fuse(mut self, distance: f32) -> Self {
        self.fuse = distance;
        self
    }
    /// Sets [`Glass::darkness`].
    pub fn darkness(mut self, darkness: f32) -> Self {
        self.darkness = darkness.clamp(0.0, 1.0);
        self
    }
    /// Returns the rectangle around all shapes.
    pub fn bounds(&self) -> Rect {
        self.shapes.iter().fold(Rect::NOTHING, |a, s| a.union(s.rect))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_styles_leave_the_default_and_the_thumbs_alone() {
        for (_, style) in GlassStyle::PRESETS {
            assert_eq!(style.apply(&Material::LENS), Material::LENS);
            assert_eq!(style.apply(&Material::BLOB), Material::BLOB);
        }
        assert_eq!(GlassStyle::DEFAULT.apply(&Material::REGULAR), Material::REGULAR);
        let lite = GlassStyle::LITE.apply(&Material::THICK);
        assert_eq!((lite.blur, lite.refraction), (0.0, 0.0));
        assert!(lite.light_range.0 > Material::THICK.light_range.0, "a heavier wash");
        let frosted = GlassStyle::FROSTED.apply(&Material::REGULAR);
        assert!(frosted.blur > Material::REGULAR.blur);
        let crystal = GlassStyle::CRYSTAL.apply(&Material::REGULAR.tinted(Color::BLUE));
        assert!(crystal.dispersion > Material::REGULAR.dispersion);
        assert_eq!(crystal.tint, Some(Color::BLUE), "a colored button keeps its color");
    }

    #[test]
    fn clear_and_light_styles_keep_labels_legible() {
        let r = Material::REGULAR;
        let crystal = GlassStyle::CRYSTAL.apply(&r);
        assert!(crystal.blur >= 3.0 && crystal.blur < r.blur, "frosted, but clearer than the default");
        assert!(crystal.dark_range.1 <= 0.6 + 1e-6, "dark glass does not let a bright sky through");
        assert!(crystal.light_range.0 >= r.light_range.0 - 0.06 - 1e-6);
        assert!(GlassStyle::CRYSTAL.apply(&Material::THICK).light_range.0 >= 0.62 - 1e-6);
        // Clear glass stays as clear as it was designed.
        assert_eq!(GlassStyle::CRYSTAL.apply(&Material::CLEAR).blur, Material::CLEAR.blur);
        // Lite on dark: lighter than the material's darkest, and Clear stays
        // lighter than Regular.
        let lite = GlassStyle::LITE.apply(&r);
        let lite_clear = GlassStyle::LITE.apply(&Material::CLEAR);
        assert!(lite.dark_range.0 > r.dark_range.0);
        assert!(lite_clear.dark_range.1 > lite.dark_range.1);
    }
}

#[cfg(test)]
mod tint_tests {
    use super::*;

    #[test]
    fn a_tint_fading_to_clear_never_turns_grey() {
        for t in [0.1, 0.5, 0.9] {
            let c = mix_tint(Color::WHITE, Color::TRANSPARENT, t);
            assert!((c.r - 1.0).abs() < 1e-3 && (c.g - 1.0).abs() < 1e-3, "{t}: {c:?}");
            assert!((c.a - (1.0 - t)).abs() < 1e-3);
        }
    }
}
