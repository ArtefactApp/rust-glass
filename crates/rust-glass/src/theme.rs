//! Appearance and accessibility settings shared by every widget.

use crate::color::Color;
use crate::material::{GlassStyle, Material};
use crate::motion::{Curve, MotionStyle};

/// Appearance and accessibility settings. Change them through
/// [`Context::theme`](crate::Context::theme) at any time.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Dark appearance for content. Small glass elements still switch between
    /// light and dark on their own, depending on what is behind them.
    pub dark: bool,
    /// Color of prominent buttons, selections and focus rings.
    pub accent: Color,
    /// How tinted glass is, from 0 (clearest) to 1 (fully tinted). This is
    /// the system wide transparency setting of iOS 27. The material presets
    /// are tuned for [`Theme::DEFAULT_GLASS_TINT`].
    pub glass_tint: f32,
    /// Lets small glass elements switch between light and dark with what is
    /// behind them.
    pub adaptive: bool,
    /// The user's glass: Default, Frosted, Crystal or Lite, or their own
    /// tuning. It changes every glass element whose material lets it (see
    /// [`Material::style_response`]).
    pub glass_style: GlassStyle,
    /// Makes glass nearly opaque.
    pub reduce_transparency: bool,
    /// Replaces bouncy springs with short, calm ones and turns off stretching.
    pub reduce_motion: bool,
    /// Strengthens outlines and edges.
    pub increase_contrast: bool,
    /// The user's motion style, or `None` until they choose one: then
    /// [`MotionStyle::BOUNCY`], or [`MotionStyle::CALM`] while
    /// [`Self::reduce_motion`] is on (the system asks to remove animations).
    /// See [`Self::motion_style`].
    pub motion: Option<MotionStyle>,
    /// Multiplies the duration of every tween of flat surfaces, from 0.3 to 3.
    pub motion_duration: f32,
    /// The curve of screen transitions.
    pub motion_curve: Curve,
    /// Plays haptic feedback. See [`Context::haptic`](crate::Context::haptic).
    pub haptics: bool,
    /// Right-to-left layout (Arabic, Hebrew, Persian, Urdu): rows run from the
    /// right, columns align to the right, sliders and switches fill from the
    /// right and the tab bar reads right to left. Off by default; with it off
    /// nothing changes.
    pub rtl: bool,
    /// Experimental: glass as close as it gets to Apple's Liquid Glass of
    /// iOS 26, from values measured in the simulator (see
    /// [`AppleGlass`](crate::material::AppleGlass)). While it is on, every
    /// glass whose material lets the user's style change it is drawn with
    /// Apple's values for its size, and [`Self::glass_style`] and
    /// [`Self::glass_tint`] are ignored; the material's tint is kept. Glass
    /// equal to [`Self::clear`] (tint aside) becomes Apple's clear glass.
    /// Lifted thumbs, the tab bar's blob and plain blurs do not change. Off
    /// by default; with it off nothing changes.
    pub experimental_glass: bool,
    /// Legacy liquid glass: the transparent and surface buttons of
    /// Kyant0/AndroidLiquidGlass, in place of the materials. Coloured glass
    /// keeps its own look.
    pub legacy_glass: bool,
    /// How much white (black in dark) legacy glass lays over what is behind:
    /// 0 is their transparent button, 0.3 their surface button.
    pub legacy_surface: f32,
    /// Whether legacy glass casts its shadow.
    pub legacy_shadows: bool,
    /// Whether experimental glass casts the shadows it has, under menus and sheets.
    pub experimental_shadows: bool,
    /// Clear to tinted, from 0 to 1, as iOS 27's Liquid Glass setting: read
    /// only while [`Self::experimental_glass`] is on. 0.5, the default, is
    /// Apple's glass as measured; 0 is clearer than Apple's clear glass, 1 a
    /// nearly opaque fill of the light or dark tone. See
    /// [`AppleOptics::clear_to_tinted`](crate::material::AppleOptics::clear_to_tinted).
    pub experimental_tint: f32,
    /// Multiplies how far experimental glass bends what is behind it at its
    /// edge; 1, the default, is Apple's.
    pub experimental_refraction: f32,
    /// Multiplies the width of the band of experimental glass that bends:
    /// how thick the glass looks; 1, the default, is Apple's.
    pub experimental_depth: f32,

    /// Material of controls and bars.
    pub regular: Material,
    /// Material of clear buttons over media.
    pub clear: Material,
    /// Material of menus, sheets, windows and panels.
    pub thick: Material,
    /// Material of cards: the glass panels content sits on. The library's own
    /// widgets don't draw cards; apps use it so cards can be tuned apart from
    /// controls. The same as `regular` by default.
    pub card: Material,
    /// Material an open morph menu turns into (the button keeps `regular`).
    /// [`Material::MENU`] by default, iOS's menu glass.
    pub menu: Material,
    /// Material of a lifted slider, switch or segment thumb.
    pub lens: Material,
    /// Material of the lifted tab bar selection.
    pub blob: Material,
    /// Material that bends the tab labels under the lifted selection.
    pub blob_labels: Material,

    /// Height of buttons and fields, in points.
    pub control_height: f32,
    /// Default gap between widgets, in points.
    pub spacing: f32,
    /// Font size of body text.
    pub body_size: f32,
    /// Font size of captions.
    pub caption_size: f32,
    /// Font size of headings.
    pub title_size: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            dark: false,
            accent: Color::BLUE,
            glass_tint: Theme::DEFAULT_GLASS_TINT,
            adaptive: true,
            glass_style: GlassStyle::DEFAULT,
            reduce_transparency: false,
            reduce_motion: false,
            increase_contrast: false,
            motion: None,
            motion_duration: 1.0,
            motion_curve: Curve::DRAWER,
            haptics: true,
            rtl: false,
            experimental_glass: false,
            legacy_glass: false,
            legacy_surface: 0.3,
            legacy_shadows: true,
            experimental_shadows: true,
            experimental_tint: 0.5,
            experimental_refraction: 1.0,
            experimental_depth: 1.0,
            regular: Material::REGULAR,
            clear: Material::CLEAR,
            thick: Material::THICK,
            card: Material::REGULAR,
            menu: Material::MENU,
            lens: Material::LENS,
            blob: Material::BLOB,
            blob_labels: Material::BLOB_LABELS,
            control_height: 36.0,
            spacing: 10.0,
            body_size: 14.0,
            caption_size: 12.0,
            title_size: 24.0,
        }
    }
}

impl Theme {
    /// The default of [`Theme::glass_tint`], between clear and tinted.
    pub const DEFAULT_GLASS_TINT: f32 = 0.35;

    /// The motion style in effect: the user's choice, else Bouncy, or Calm
    /// while the system asks to remove animations.
    pub fn motion_style(&self) -> MotionStyle {
        match self.motion {
            Some(m) => m,
            None if self.reduce_motion => MotionStyle::CALM,
            None => MotionStyle::BOUNCY,
        }
    }

    /// How far the tint setting is past the default, from 0 to 1.
    pub(crate) fn tint_above_default(&self) -> f32 {
        if self.reduce_transparency {
            1.0
        } else {
            ((self.glass_tint - Self::DEFAULT_GLASS_TINT) / (1.0 - Self::DEFAULT_GLASS_TINT)).clamp(0.0, 1.0)
        }
    }

    /// How milky the lifted tab bar selection is, from 0 to 1.
    pub(crate) fn tab_blob_veil(&self) -> f32 {
        if self.reduce_transparency { 1.0 } else { self.glass_tint.clamp(0.0, 1.0) * 0.75 }
    }
    /// Returns the color of text on the window background.
    pub fn text_color(&self) -> Color {
        if self.dark { Color::gray(0.97) } else { Color::gray(0.04) }
    }
    /// Returns the window background color.
    pub fn background_color(&self) -> Color {
        if self.dark { Color::gray(0.07) } else { Color::gray(0.95) }
    }
}

/// What a widget is drawn on. It decides the colors of labels and fills.
///
/// Read it from [`Ui::surface`](crate::Ui::surface) when you draw your own
/// widget, so it looks right on content and on glass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    /// Directly on app content.
    Content {
        /// The content has the dark appearance.
        dark: bool,
    },
    /// On a glass element.
    Glass {
        /// How dark the glass is, from 0 (light) to 1 (dark).
        dark: f32,
    },
}

impl Surface {
    /// Returns how dark the surface is, from 0 (light) to 1 (dark).
    pub fn darkness(&self) -> f32 {
        match self {
            Surface::Content { dark } => *dark as u32 as f32,
            Surface::Glass { dark } => *dark,
        }
    }
    /// Returns `true` on glass.
    pub fn is_glass(&self) -> bool {
        matches!(self, Surface::Glass { .. })
    }
    /// Returns the color of primary text.
    pub fn text_color(&self) -> Color {
        Color::gray(0.04).lerp(Color::gray(0.99), self.darkness())
    }
    /// Returns the color of less important text.
    pub fn secondary_color(&self) -> Color {
        Color::black(0.52).lerp(Color::white(0.62), self.darkness())
    }
    /// Returns the color of hints and disabled text.
    pub fn tertiary_color(&self) -> Color {
        Color::black(0.30).lerp(Color::white(0.36), self.darkness())
    }
    /// Returns the fill of tracks, wells and hovered rows.
    pub fn fill_color(&self) -> Color {
        Color::black(0.085).lerp(Color::white(0.13), self.darkness())
    }
    /// Returns a stronger fill, for selections and switches that are off.
    pub fn strong_fill_color(&self) -> Color {
        Color::black(0.15).lerp(Color::white(0.22), self.darkness())
    }
    /// Returns the color of separator lines.
    pub fn separator_color(&self) -> Color {
        Color::black(0.10).lerp(Color::white(0.14), self.darkness())
    }
    /// Returns the color of a thumb at rest.
    pub fn thumb_color(&self) -> Color {
        Color::WHITE.lerp(Color::gray(0.96), self.darkness())
    }
}
