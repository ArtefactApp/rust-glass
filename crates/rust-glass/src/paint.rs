//! Painting: shapes, text, images, masks and glass. Widgets paint in points.
//! The draw list stores pixels, ready for the GPU.

use std::rc::Rc;

use bytemuck::{Pod, Zeroable};

use crate::color::Color;
use crate::geometry::{Rect, Vec2, lerp, vec2};
use crate::icon::Icon;
use crate::material::{AppleGlass, Corner, Glass, Material};
use crate::path::{FillRule, Path, Stroke, Transform};
use crate::text::{PathStyle, TextEngine, TextLayout, TileDraw};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub(crate) struct ShapeInst {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub color2: [f32; 4],
    pub radius: [f32; 2],
    pub stroke: f32,
    pub soft: f32,
    pub clip: [f32; 4],
    pub kind: u32,
    pub mask: u32,
    pub power: f32,
    pub pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub(crate) struct MaskInst {
    pub rect: [f32; 4],
    pub radius: [f32; 2],
    pub power: f32,
    pub invert: f32,
    pub feather: [f32; 4],
    /// Number of the mask this one is combined with. 0 is none.
    pub parent: u32,
    pub pad: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub(crate) struct GShapeInst {
    pub center: [f32; 2],
    pub half: [f32; 2],
    pub radius: [f32; 2],
    pub power: f32,
    pub pad: f32,
    pub tint: [f32; 4],
}

/// The numbers of a distortion wave's frame, as its shader reads them. See
/// [`crate::wave`].
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub(crate) struct WaveUniform {
    pub f: [[f32; 4]; 5],
    pub lens: [f32; 4],
    pub blur: [f32; 4],
    pub band: [f32; 4],
    pub rim: [f32; 4],
    pub hair: [f32; 4],
    pub ahead: [f32; 4],
    pub behind: [f32; 4],
    pub pal: [[f32; 4]; 9],
    pub lumps: [[f32; 4]; 7],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub(crate) struct GlassInst {
    pub bounds: [f32; 4],
    pub clip: [f32; 4],
    pub tint: [f32; 4],
    pub shape_start: u32,
    pub shape_count: u32,
    pub mask: u32,
    pub fuse: f32,
    pub inner_amount: f32,
    pub inner_height: f32,
    pub outer_amount: f32,
    pub outer_height: f32,
    pub dispersion: f32,
    pub blur: f32,
    pub magnify: f32,
    pub opacity: f32,
    pub face_lo: f32,
    pub face_hi: f32,
    pub saturation: f32,
    pub light_bend: f32,
    pub rim: f32,
    pub rim_width: f32,
    pub dark_edge: f32,
    pub light_spill: f32,
    pub inner_glow: f32,
    pub inner_shadow: f32,
    pub brightness: f32,
    pub rim_base: f32,
    pub pinch: f32,
    pub pinch_width: f32,
    pub origin: [f32; 2],
    pub shadow: f32,
    pub shadow_radius: f32,
    pub shadow_y: f32,
    pub shadow_tint: f32,
    pub glow_pos: [f32; 2],
    pub glow: f32,
    pub glow_radius: f32,
    /// The inside of the body drawn at half resolution, in pixels. Set by the
    /// renderer; empty when the glass is drawn at full resolution.
    pub interior: [f32; 4],
    /// Strength of the neutral border of Increase Contrast, from 0 to 1.
    pub contrast: f32,
    pub pad: [f32; 3],
}

const RRECT: u32 = 0;
const GLYPH: u32 = 1;
const SPRITE: u32 = 2;
const IMAGE: u32 = 3;
const ARC: u32 = 4;
const LINE: u32 = 5;
/// A cached layer composited at its offset: premultiplied, times its opacity.
pub(crate) const LAYER: u32 = 7;
/// A cached layer drawn pouring into a rectangle, as a Mac window into the Dock.
pub(crate) const GENIE: u32 = 8;
/// Moves and scales a shape already painted, in pixels: a point `p` goes to
/// `to + (p - pivot) * scale`. Its clip and mask stay where they are. Used to
/// draw the rows of a morph menu over its body while the body still grows,
/// without laying them out again or rasterizing their text at new sizes.
pub(crate) fn transform_shape(s: &mut ShapeInst, pivot: Vec2, to: Vec2, scale: f32) {
    let map = |x: f32, y: f32| to + (vec2(x, y) - pivot) * scale;
    let a = map(s.rect[0], s.rect[1]);
    let b = map(s.rect[2], s.rect[3]);
    s.rect = [a.x, a.y, b.x, b.y];
    match s.kind {
        // The radius of an arc holds its angles.
        ARC => {}
        _ => {
            s.radius = [s.radius[0] * scale, s.radius[1] * scale];
        }
    }
    s.stroke *= scale;
    s.soft *= scale;
    // Turned text keeps its pivot in its second color.
    if (s.kind == GLYPH || s.kind == SPRITE) && s.pad == 1.0 {
        let p = map(s.color2[0], s.color2[1]);
        s.color2[0] = p.x;
        s.color2[1] = p.y;
    }
}

/// Image ids at and above this name the texture of cached layer `id - LAYER_IMAGE`
/// of the frame.
pub(crate) const LAYER_IMAGE: u32 = 0x8000_0000;

/// Handle to an uploaded image. Index 0 is a white pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct ImageId(pub u32);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Cmd {
    Shapes { start: u32, end: u32, image: ImageId },
    Glass { index: u32, probe: u32 },
}

#[derive(Default)]
pub(crate) struct LayerList {
    pub shapes: Vec<ShapeInst>,
    pub glasses: Vec<(GlassInst, Option<u64>)>,
    /// For each glass: where it will be while it moves, in pixels, or empty.
    pub hints: Vec<[f32; 4]>,
    /// (is_glass, index, image)
    order: Vec<(bool, u32, ImageId)>,
}

/// Flattened frame, consumed by the renderer.
#[derive(Default)]
pub(crate) struct DrawData {
    pub shapes: Vec<ShapeInst>,
    pub glasses: Vec<GlassInst>,
    /// For each glass: where it will be while it moves (see
    /// `Glass::capture_hint`), in pixels, or empty.
    pub hints: Vec<[f32; 4]>,
    pub gshapes: Vec<GShapeInst>,
    pub masks: Vec<MaskInst>,
    pub cmds: Vec<Cmd>,
    /// Keys of measured elements, in probe order.
    pub probes: Vec<(u64, [f32; 4])>,
    pub clear: [f32; 4],
    pub light: [f32; 2],
    pub time: f32,
    pub ppp: f32,
    pub quality: crate::gpu::Quality,
    /// The distortion wave of this frame, drawn by the glass element with no
    /// shapes.
    pub wave: Option<WaveUniform>,
    /// Layers cached while they move or fade, each drawn into a texture of
    /// its own. The list of the frame draws each with one shape of kind
    /// [`LAYER`]. Empty in the list of a cached layer.
    pub groups: Vec<GroupData>,
    /// In the list of a cached layer: what lies under it, the wallpaper,
    /// which its glass reads but its texture leaves out.
    pub under: Vec<(ShapeInst, ImageId)>,
    /// In the list of the window: the first `background` shapes are its
    /// wallpaper, drawn before anything else and holding no glass.
    pub background: u32,
}

/// A cached layer: its id and what it draws, at rest.
#[derive(Default)]
pub(crate) struct GroupData {
    pub id: u64,
    pub data: DrawData,
}

/// A cached layer as the context hands it to [`Paint::flatten`]: its id, its
/// offset in pixels and its opacity.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CacheGroup {
    pub id: u64,
    /// Held still under something that moves (`Context::still_layer`): its
    /// glass is not measured, as it would read the picture's empty ground.
    pub still: bool,
    pub offset: [f32; 2],
    pub opacity: f32,
    /// The layer's size as drawn (1 = at rest) and the corner radius, in
    /// pixels, it is clipped to while scaled (0 = square).
    pub scale: f32,
    pub radius: f32,
    /// A picture and where it goes, in pixels, that the layer's glass reads
    /// under it in place of the window's background.
    pub under: Option<(ImageId, [f32; 4])>,
    /// The page's rectangle, the one it pours into, both in pixels, and how
    /// far along it is, 0 at rest.
    pub genie: Option<([f32; 4], [f32; 4], f32)>,
    /// The part of the layer shown, in pixels at rest; the rest is cut
    /// away. `None` shows it whole.
    pub crop: Option<[f32; 4]>,
    /// `under` is drawn under the layer too, moved, cut and rounded with
    /// it: the page's own ground, for a page that is seen away from the
    /// window's background (`Context::cached_layer_framed_on`).
    pub ground: bool,
}

#[derive(Default)]
pub(crate) struct Paint {
    pub ppp: f32,
    pub layers: Vec<LayerList>,
    pub data: DrawData,
    /// Global material adjustments, from the theme.
    pub glass_tint: f32,
    pub glass_style: crate::material::GlassStyle,
    pub reduce_transparency: bool,
    pub increase_contrast: bool,
    /// [`Theme::experimental_glass`](crate::Theme::experimental_glass) is on:
    /// the theme's clear material, which turns into Apple's clear glass,
    /// whether the theme is dark, and the clear-to-tinted setting.
    pub apple: Option<(crate::material::Material, bool, f32)>,
    /// Legacy glass, when on: its surface, and whether it is dark.
    pub legacy: Option<(f32, bool)>,
    /// Shadows in legacy and in experimental glass.
    pub legacy_shadows: bool,
    pub experimental_shadows: bool,
    /// Experimental glass's refraction and depth multipliers.
    pub apple_bend: (f32, f32),
    /// The cached layers of the frame.
    pub groups: Vec<CacheGroup>,
    /// For each layer by index: the cached layer it belongs to, and whether
    /// it is a background, which cached layers draw their glass over.
    pub layer_roles: Vec<(Option<u16>, bool)>,
    /// The shapes of the backgrounds while flattening, kept between frames.
    wallpaper: Vec<(ShapeInst, ImageId)>,
    /// New numbers of masks while a cached layer gets its own.
    remap: Vec<u32>,
}

impl Paint {
    pub fn begin(&mut self, ppp: f32) {
        self.ppp = ppp;
        for l in &mut self.layers {
            l.shapes.clear();
            l.glasses.clear();
            l.hints.clear();
            l.order.clear();
        }
        let d = &mut self.data;
        d.shapes.clear();
        d.glasses.clear();
        d.hints.clear();
        d.gshapes.clear();
        d.masks.clear();
        d.cmds.clear();
        d.probes.clear();
        d.wave = None;
    }

    pub fn ensure_layer(&mut self, i: usize) {
        while self.layers.len() <= i {
            self.layers.push(LayerList::default());
        }
    }

    /// Concatenate layers in the given order. The layers of a cached layer go
    /// to its own list, and the list of the frame composites it where its
    /// first layer would have been drawn.
    pub fn flatten(&mut self, order: &[usize]) {
        let gshapes = std::mem::take(&mut self.data.gshapes);
        let mut groups = std::mem::take(&mut self.data.groups);
        groups.truncate(self.groups.len());
        while groups.len() < self.groups.len() {
            groups.push(GroupData::default());
        }
        for (out, g) in groups.iter_mut().zip(&self.groups) {
            out.id = g.id;
            let d = &mut out.data;
            d.shapes.clear();
            d.glasses.clear();
            d.hints.clear();
            d.cmds.clear();
            d.probes.clear();
            d.under.clear();
        }
        let mut placed = 0u64;
        let mut wallpaper = std::mem::take(&mut self.wallpaper);
        wallpaper.clear();
        // A page pouring into its thumbnail lies over everything else,
        // whatever is being uncovered beneath it.
        let mut pouring = Vec::new();
        // So does a page growing out of a card or shrinking into it, with
        // its ground: it lay under the page it left, and under the shade
        // over that page.
        let mut lifted: Vec<(ShapeInst, ImageId)> = Vec::new();
        // The window's wallpaper: the backgrounds drawn before anything else.
        let mut leading = true;
        self.data.background = 0;
        for &li in order {
            let l = &self.layers[li];
            let (group, background) = self.layer_roles.get(li).copied().unwrap_or((None, false));
            match group.map(|g| g as usize).filter(|&g| g < groups.len()) {
                Some(g) => {
                    leading = false;
                    if g < 64 && placed & (1 << g) == 0 {
                        placed |= 1 << g;
                        let c = self.groups[g];
                        // Its ground first, inside it, under all it holds.
                        if let (true, Some((image, u))) = (c.ground, c.under) {
                            let d = &mut groups[g].data;
                            let at = d.shapes.len() as u32;
                            d.shapes.push(ground_shape([0.0, 0.0], &CacheGroup { scale: 1.0, crop: None, radius: 0.0, opacity: 1.0, ..c }, u));
                            d.cmds.push(Cmd::Shapes { start: at, end: at + 1, image });
                        }
                        let o = c.offset;
                        // The renderer sizes it to the texture; the group is
                        // in `stroke`, which this kind does not use.
                        // `uv` carries the crop, in pixels at rest (empty for
                        // none); the renderer turns it into texture coordinates.
                        let s = ShapeInst {
                            rect: [o[0], o[1], o[0] + 1.0, o[1] + 1.0],
                            uv: c.crop.unwrap_or([0.0; 4]),
                            color: [1.0, 1.0, 1.0, c.opacity],
                            color2: [1.0, 1.0, 1.0, c.opacity],
                            radius: [c.scale, c.radius],
                            stroke: g as f32,
                            soft: 0.0,
                            clip: [-1e9, -1e9, 1e9, 1e9],
                            kind: LAYER,
                            mask: 0,
                            power: 2.0,
                            pad: 0.0,
                        };
                        // Warped: the page and where it goes, in pixels, and how far.
                        let s = match c.genie {
                            Some((page, to, k)) => ShapeInst {
                                rect: page,
                                uv: page,
                                color: to,
                                radius: [k, 0.0],
                                kind: GENIE,
                                ..s
                            },
                            None => s,
                        };
                        if c.genie.is_some() {
                            pouring.push((s, g));
                        } else {
                            let d = &mut self.data;
                            if c.ground {
                                lifted.push((s, ImageId(LAYER_IMAGE | g as u32)));
                            } else {
                                let at = d.shapes.len() as u32;
                                d.shapes.push(s);
                                d.cmds.push(Cmd::Shapes {
                                    start: at,
                                    end: at + 1,
                                    image: ImageId(LAYER_IMAGE | g as u32),
                                });
                            }
                        }
                    }
                    flatten_layer(&mut groups[g].data, l, &gshapes, !self.groups[g].still);
                }
                None => {
                    if background {
                        for &(is_glass, idx, image) in &l.order {
                            if !is_glass {
                                let image = if image == ANY_IMAGE { ImageId(0) } else { image };
                                wallpaper.push((l.shapes[idx as usize], image));
                            }
                        }
                    }
                    flatten_layer(&mut self.data, l, &gshapes, true);
                    leading &= background && l.glasses.is_empty();
                    if leading {
                        self.data.background = self.data.shapes.len() as u32;
                    }
                }
            }
        }
        any_image_to_white(&mut self.data);
        for (g, c) in groups.iter_mut().zip(&self.groups) {
            any_image_to_white(&mut g.data);
            match c.under {
                Some((image, rect)) => g.data.under.push((
                    ShapeInst {
                        rect,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        color: [1.0; 4],
                        color2: [1.0; 4],
                        radius: [0.0; 2],
                        stroke: 0.0,
                        soft: 0.0,
                        clip: rect,
                        kind: IMAGE,
                        mask: 0,
                        power: 2.0,
                        pad: 0.0,
                    },
                    image,
                )),
                None => g.data.under.extend_from_slice(&wallpaper),
            }
            own_indices(&mut g.data, &gshapes, &self.data.masks, &mut self.remap);
            g.data.wave = self.data.wave;
        }
        self.data.gshapes = gshapes;
        self.data.groups = groups;
        for (s, image) in lifted {
            let d = &mut self.data;
            let at = d.shapes.len() as u32;
            d.shapes.push(s);
            d.cmds.push(Cmd::Shapes { start: at, end: at + 1, image });
        }
        for (s, g) in pouring {
            let d = &mut self.data;
            let at = d.shapes.len() as u32;
            d.shapes.push(s);
            d.cmds.push(Cmd::Shapes { start: at, end: at + 1, image: ImageId(LAYER_IMAGE | g as u32) });
        }
        self.wallpaper = wallpaper;
    }
}

/// The ground of cached layer `c` (the picture `u`, in pixels at rest,
/// that lies under it), moved by `o`, scaled, cut and rounded as the layer.
fn ground_shape(o: [f32; 2], c: &CacheGroup, u: [f32; 4]) -> ShapeInst {
    let k = if c.scale > 0.0 { c.scale } else { 1.0 };
    let part = c.crop.unwrap_or(u);
    let (uw, uh) = ((u[2] - u[0]).max(1.0), (u[3] - u[1]).max(1.0));
    ShapeInst {
        rect: [o[0] + part[0] * k, o[1] + part[1] * k, o[0] + part[2] * k, o[1] + part[3] * k],
        uv: [(part[0] - u[0]) / uw, (part[1] - u[1]) / uh, (part[2] - u[0]) / uw, (part[3] - u[1]) / uh],
        color: [1.0, 1.0, 1.0, c.opacity],
        color2: [1.0, 1.0, 1.0, c.opacity],
        radius: [c.radius; 2],
        stroke: 0.0,
        soft: 0.0,
        clip: [-1e9, -1e9, 1e9, 1e9],
        kind: IMAGE,
        mask: 0,
        power: 2.0,
        pad: 0.0,
    }
}

/// Gives a cached layer its own glass shapes and masks, numbered in the order
/// it uses them. What it draws then reads the same from frame to frame
/// whatever is drawn before it, so its texture is drawn again only where it
/// changed.
fn own_indices(d: &mut DrawData, gshapes: &[GShapeInst], masks: &[MaskInst], remap: &mut Vec<u32>) {
    d.gshapes.clear();
    d.masks.clear();
    remap.clear();
    remap.resize(masks.len() + 1, u32::MAX);
    remap[0] = 0;
    // Mask `m` (from 1) and its parents, parents first; returns its new number.
    fn take(m: u32, masks: &[MaskInst], remap: &mut [u32], out: &mut Vec<MaskInst>) -> u32 {
        let Some(&known) = remap.get(m as usize) else { return 0 };
        if known != u32::MAX {
            return known;
        }
        let mut inst = masks[m as usize - 1];
        inst.parent = if inst.parent < m { take(inst.parent, masks, remap, out) } else { 0 };
        out.push(inst);
        let n = out.len() as u32;
        remap[m as usize] = n;
        n
    }
    for sh in &mut d.shapes {
        sh.mask = take(sh.mask, masks, remap, &mut d.masks);
    }
    for g in &mut d.glasses {
        g.mask = take(g.mask, masks, remap, &mut d.masks);
        let (start, n) = (g.shape_start as usize, g.shape_count as usize);
        g.shape_start = d.gshapes.len() as u32;
        d.gshapes.extend_from_slice(&gshapes[start.min(gshapes.len())..(start + n).min(gshapes.len())]);
    }
    for (sh, _) in &mut d.under {
        sh.mask = take(sh.mask, masks, remap, &mut d.masks);
    }
}

/// Shapes that do not care which image is bound get the white pixel.
fn any_image_to_white(d: &mut DrawData) {
    for c in &mut d.cmds {
        if let Cmd::Shapes { image, .. } = c
            && image.0 == u32::MAX
        {
            *image = ImageId(0);
        }
    }
}

/// Appends the paint of layer `l` to `d`. `gshapes` are the glass shapes of
/// the frame.
fn flatten_layer(d: &mut DrawData, l: &LayerList, gshapes: &[GShapeInst], measure: bool) {
    for &(is_glass, idx, image) in &l.order {
        if is_glass {
            let (g, key) = l.glasses[idx as usize];
            let index = d.glasses.len() as u32;
            d.glasses.push(g);
            d.hints.push(l.hints.get(idx as usize).copied().unwrap_or([0.0; 4]));
            let probe = match key.filter(|_| measure) {
                Some(k) => {
                    let s = gshapes[g.shape_start as usize];
                    d.probes.push((
                        k,
                        [
                            s.center[0] - s.half[0],
                            s.center[1] - s.half[1],
                            s.center[0] + s.half[0],
                            s.center[1] + s.half[1],
                        ],
                    ));
                    d.probes.len() as u32 - 1
                }
                None => u32::MAX,
            };
            d.cmds.push(Cmd::Glass { index, probe });
        } else {
            let at = d.shapes.len() as u32;
            d.shapes.push(l.shapes[idx as usize]);
            if let Some(Cmd::Shapes { end, image: im, .. }) = d.cmds.last_mut()
                && *end == at
                && (*im == image || image.0 == u32::MAX || im.0 == u32::MAX)
            {
                *end += 1;
                if im.0 == u32::MAX {
                    *im = image;
                }
            } else {
                d.cmds.push(Cmd::Shapes { start: at, end: at + 1, image });
            }
        }
    }
}

/// Marks a shape that does not care which image is bound.
const ANY_IMAGE: ImageId = ImageId(u32::MAX);

/// Draws shapes, text, images and glass into one layer. Get one from
/// [`Ui::painter`](crate::Ui::painter) or
/// [`Context::painter`](crate::Context::painter). All positions are in points.
pub struct Painter<'a> {
    pub(crate) paint: &'a mut Paint,
    pub(crate) text: &'a mut TextEngine,
    /// The layer painted into.
    pub layer: usize,
    /// Nothing is painted outside this rectangle.
    pub clip: Rect,
    /// Mask applied to everything painted. 0 is none.
    pub mask: u32,
    /// Opacity of everything painted, from 0 to 1.
    pub opacity: f32,
    /// Inside [`Context::hidden`](crate::Context::hidden): nothing is painted.
    pub(crate) hidden: bool,
    /// Hidden, but text and icons are rasterized into the atlas, so they
    /// cost nothing more when they show (see `Context::warm_text`).
    pub(crate) warm: bool,
}

/// How far the edges of a mask fade out, in points. 0 is a hard edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct Feather {
    /// Fade at the left edge.
    pub left: f32,
    /// Fade at the top edge.
    pub top: f32,
    /// Fade at the right edge.
    pub right: f32,
    /// Fade at the bottom edge.
    pub bottom: f32,
}

impl Painter<'_> {
    fn px(&self, r: Rect) -> [f32; 4] {
        let s = self.paint.ppp;
        [r.min.x * s, r.min.y * s, r.max.x * s, r.max.y * s]
    }

    fn base(&self, r: Rect, color: Color) -> ShapeInst {
        ShapeInst {
            rect: self.px(r),
            uv: [0.0; 4],
            color: color.fade(self.opacity).to_array(),
            color2: color.fade(self.opacity).to_array(),
            radius: [0.0; 2],
            stroke: 0.0,
            soft: 0.0,
            clip: self.px(self.clip),
            kind: RRECT,
            mask: self.mask,
            power: 2.0,
            pad: 0.0,
        }
    }

    fn push(&mut self, s: ShapeInst, image: ImageId) {
        if self.hidden || (s.color[3] <= 0.0 && s.color2[3] <= 0.0) {
            return;
        }
        let e = if s.kind == RRECT { s.soft * 2.5 } else { 0.0 } + s.stroke;
        let c = s.clip;
        let (x0, x1) = (s.rect[0].min(s.rect[2]) - e, s.rect[0].max(s.rect[2]) + e);
        let (y0, y1) = (s.rect[1].min(s.rect[3]) - e, s.rect[1].max(s.rect[3]) + e);
        if x1 < c[0] || y1 < c[1] || x0 > c[2] || y0 > c[3] {
            return;
        }
        let l = &mut self.paint.layers[self.layer];
        l.order.push((false, l.shapes.len() as u32, image));
        l.shapes.push(s);
    }

    fn round(&self, s: &mut ShapeInst, r: Rect, corner: Corner) {
        let (rad, n) = corner.resolve(r.size());
        s.radius = [rad.x * self.paint.ppp, rad.y * self.paint.ppp];
        s.power = n;
    }

    /// Adds a mask and returns its number, for [`Painter::with_mask`]. Paint
    /// shows inside `rect`, or outside with `invert`. `feather` fades the
    /// edges of the rectangle.
    ///
    /// The new mask is combined with the painter's current mask, so content a
    /// widget masks for itself still fades at the edge of a scroll area.
    pub fn add_mask(&mut self, rect: Rect, corner: impl Into<Corner>, invert: bool, feather: Feather) -> u32 {
        let (rad, n) = corner.into().resolve(rect.size());
        let s = self.paint.ppp;
        let f = feather;
        let m = MaskInst {
            rect: self.px(rect),
            radius: [rad.x * s, rad.y * s],
            power: n,
            invert: invert as u32 as f32,
            feather: [f.left * s, f.top * s, f.right * s, f.bottom * s],
            parent: self.mask,
            pad: [0; 3],
        };
        self.paint.data.masks.push(m);
        self.paint.data.masks.len() as u32
    }

    /// Runs `f` with `mask` applied to everything it paints.
    pub fn with_mask(&mut self, mask: u32, f: impl FnOnce(&mut Painter)) {
        let old = std::mem::replace(&mut self.mask, mask);
        f(self);
        self.mask = old;
    }

    /// Fills a rectangle.
    pub fn fill(&mut self, rect: Rect, corner: impl Into<Corner>, color: Color) {
        let mut s = self.base(rect, color);
        self.round(&mut s, rect, corner.into());
        self.push(s, ANY_IMAGE);
    }

    /// Fills a rectangle with a linear gradient from `start` to `end`.
    /// `direction` is in coordinates where the rectangle runs from 0 to 1, so
    /// `vec2(0.0, 1.0)` goes from top to bottom.
    pub fn gradient(
        &mut self,
        rect: Rect,
        corner: impl Into<Corner>,
        start: Color,
        end: Color,
        direction: Vec2,
    ) {
        let mut s = self.base(rect, start);
        self.round(&mut s, rect, corner.into());
        s.color2 = end.fade(self.opacity).to_array();
        s.uv = [direction.x, direction.y, 0.0, 0.0];
        self.push(s, ANY_IMAGE);
    }

    /// Draws the outline of a rectangle, centered on its edge.
    pub fn stroke(&mut self, rect: Rect, corner: impl Into<Corner>, width: f32, color: Color) {
        let mut s = self.base(rect, color);
        self.round(&mut s, rect, corner.into());
        s.stroke = (width * self.paint.ppp).max(0.75);
        self.push(s, ANY_IMAGE);
    }

    /// Draws a soft shadow of a rectangle, blurred by `softness` points.
    pub fn shadow(&mut self, rect: Rect, corner: impl Into<Corner>, softness: f32, color: Color) {
        let mut s = self.base(rect, color);
        self.round(&mut s, rect, corner.into());
        s.soft = softness * self.paint.ppp;
        self.push(s, ANY_IMAGE);
    }

    /// Draws a line from `from` to `to` with round ends.
    pub fn line(&mut self, from: Vec2, to: Vec2, width: f32, color: Color) {
        let mut s = self.base(Rect { min: from, max: to }, color);
        s.stroke = (width * 0.5 * self.paint.ppp).max(0.35);
        s.kind = LINE;
        self.push(s, ANY_IMAGE);
    }

    /// Draws an arc with round ends around `center`. Angles are in radians,
    /// clockwise from the right. The color runs from `start_color` to
    /// `end_color` along the arc.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(
        &mut self,
        center: Vec2,
        radius: f32,
        width: f32,
        start: f32,
        sweep: f32,
        start_color: Color,
        end_color: Color,
    ) {
        let mut s = self.base(Rect::from_center_size(center, Vec2::splat(radius * 2.0)), start_color);
        s.color2 = end_color.fade(self.opacity).to_array();
        s.radius = [start, sweep.clamp(0.0, std::f32::consts::TAU)];
        s.stroke = width * 0.5 * self.paint.ppp;
        s.kind = ARC;
        self.push(s, ANY_IMAGE);
    }

    /// Draws the part `uv` (0 to 1 on both axes) of an image into `rect`,
    /// multiplied by `tint`.
    pub fn image(&mut self, rect: Rect, corner: impl Into<Corner>, image: ImageId, uv: Rect, tint: Color) {
        let mut s = self.base(rect, tint);
        self.round(&mut s, rect, corner.into());
        s.uv = [uv.min.x, uv.min.y, uv.max.x, uv.max.y];
        s.kind = IMAGE;
        self.push(s, image);
    }

    /// Draws laid out text with its top left corner at `position`.
    pub fn text(&mut self, position: Vec2, layout: &Rc<TextLayout>, color: Color) {
        self.text_scaled(position, layout, color, 1.0, position);
    }

    /// Draws text turned by `angle` radians (clockwise on screen) about
    /// `pivot`, with its top left corner at `position` before the turn.
    /// Glyphs are rasterized upright and turned as quads, so turned text is
    /// a little softer than upright text.
    pub fn text_rotated(&mut self, position: Vec2, layout: &Rc<TextLayout>, color: Color, angle: f32, pivot: Vec2) {
        if angle.abs() < 1e-4 {
            self.text(position, layout, color);
            return;
        }
        let (pos, l, c) = (position, layout, color);
        if self.hidden || c.a * self.opacity <= 0.002 {
            return;
        }
        let ppp = self.paint.ppp;
        let (cs, sn) = (angle.cos(), angle.sin());
        let half = l.size * 0.5;
        let mid = pos + half - pivot;
        let center = pivot + vec2(mid.x * cs - mid.y * sn, mid.x * sn + mid.y * cs);
        let reach = half.length() + l.font_size;
        if !Rect::from_center_size(center, Vec2::splat(reach * 2.0)).intersects(&self.clip) {
            return;
        }
        for g in &l.glyphs {
            let at = (pos + g.pos) * ppp;
            let Some((e, o)) = self.text.glyph(g, l.font_size * ppp, at) else { continue };
            let min = o + e.offset;
            let max = min + e.size;
            let mut s = self.base(Rect::default(), c);
            s.rect = [min.x, min.y, max.x, max.y];
            s.uv = e.uv;
            s.kind = if e.color { SPRITE } else { GLYPH };
            s.color2 = [pivot.x * ppp, pivot.y * ppp, angle, 0.0];
            s.pad = 1.0;
            self.push(s, ANY_IMAGE);
        }
    }

    /// Draws text scaled around `origin`. It is rasterized close to its final
    /// size, so it stays sharp while a control grows or shrinks.
    pub fn text_scaled(
        &mut self,
        position: Vec2,
        layout: &Rc<TextLayout>,
        color: Color,
        scale: f32,
        origin: Vec2,
    ) {
        let (pos, l, c, about) = (position, layout, color, origin);
        if (self.hidden && !self.warm) || c.a * self.opacity <= 0.002 {
            return;
        }
        let ppp = self.paint.ppp;
        let moving = (scale - 1.0).abs() > 1e-3;
        let want = l.font_size * ppp * scale;
        // While it scales, it is rasterized at sizes about 3 % apart (half a
        // pixel apart on small text), and drawn at its exact size: every size
        // rasterized fills the glyph atlas, and a full atlas is emptied and
        // rebuilt, which costs a frame. Half pixel steps on a phone's large
        // text filled it within minutes of presses and menus.
        let step = (l.font_size * ppp * 0.03).max(0.5);
        let px = if moving { ((want / step).round() * step).max(2.0) } else { l.font_size * ppp };
        let residual = if moving { want / px } else { 1.0 };
        let about_px = about * ppp;
        // Text wholly outside the clip is not rasterized at all, and glyphs
        // outside it are skipped before they reach the atlas.
        let clip = self.clip;
        let margin = l.font_size * scale.max(1.0) * 1.5;
        let corners = [pos, pos + l.size].map(|p| about + (p - about) * scale);
        let bounds = Rect { min: corners[0].min(corners[1]), max: corners[0].max(corners[1]) };
        if !bounds.expand(margin).intersects(&clip) {
            return;
        }
        let near = clip.expand(margin);
        for g in &l.glyphs {
            let at_pt = about + (pos + g.pos - about) * scale;
            if !near.contains(at_pt) {
                continue;
            }
            // Baselines sit on whole pixels at rest. While scaled, the glyph
            // moves away from that same snapped place, so the text lands
            // exactly where it rests and never hops by a fraction of a pixel
            // when the scale reaches 1.
            let mut rest = (pos + g.pos) * ppp;
            rest.y = rest.y.round();
            let at = if moving { about_px + (rest - about_px) * scale } else { rest };
            // While it scales, the glyph is taken at a whole pixel, so it is
            // rasterized once and not again for every fraction of a pixel it
            // passes through; it is still drawn exactly at `at`.
            let key = if moving { vec2(at.x.round(), at.y.round()) } else { at };
            let Some((e, o)) = self.text.glyph(g, px, key) else { continue };
            if self.hidden {
                continue;
            }
            let min = if moving { at + (o - key + e.offset) * residual } else { o + e.offset };
            let max = min + e.size * residual;
            let mut s = self.base(Rect::default(), c);
            s.rect = [min.x, min.y, max.x, max.y];
            s.uv = e.uv;
            s.kind = if e.color { SPRITE } else { GLYPH };
            self.push(s, ANY_IMAGE);
        }
    }

    /// Draws the soft shadow of laid out text placed at `position`: its
    /// glyphs blurred by `blur` points (as a CSS or Android text shadow's
    /// blur radius) in `color`. One quad a glyph, blurred once on the CPU
    /// and cached, so a shadow under a title costs as little as the title.
    /// Draw the text itself over it.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn f(ui: &mut Ui) {
    /// let title = ui.layout_text("Files", &TextStyle::new(34.0));
    /// let at = ui.allocate(title.size).min;
    /// let mut p = ui.painter();
    /// p.text_shadow(at + vec2(0.0, 0.6), &title, Color::black(0.25), 6.0);
    /// p.text(at, &title, Color::WHITE);
    /// # }
    /// ```
    pub fn text_shadow(&mut self, position: Vec2, layout: &Rc<TextLayout>, color: Color, blur: f32) {
        let (pos, l, c) = (position, layout, color);
        if self.hidden || c.a * self.opacity <= 0.002 {
            return;
        }
        let ppp = self.paint.ppp;
        // A blur radius as Android and CSS take it, to a Gaussian's
        // deviation, in pixels.
        let sigma = (blur * ppp * 0.57735 + 0.5).max(0.5);
        // Large glyphs are blurred at a smaller size and drawn larger: the
        // blur hides the lost detail, and the atlas keeps its room.
        let down = (sigma / 3.0).floor().clamp(1.0, 4.0);
        let px = l.font_size * ppp / down;
        let margin = l.font_size + blur * 3.0;
        let bounds = Rect { min: pos, max: pos + l.size };
        if !bounds.expand(margin).intersects(&self.clip) {
            return;
        }
        let near = self.clip.expand(margin);
        for g in &l.glyphs {
            if !near.contains(pos + g.pos) {
                continue;
            }
            let at = (pos + g.pos) * ppp / down;
            let Some((e, o)) = self.text.blurred_glyph(g, px, at, sigma / down) else { continue };
            let min = (o + e.offset) * down;
            let max = min + e.size * down;
            let mut s = self.base(Rect::default(), c);
            s.rect = [min.x, min.y, max.x, max.y];
            s.uv = e.uv;
            s.kind = GLYPH;
            self.push(s, ANY_IMAGE);
        }
    }

    /// Draws text centered in `rect`, scaled around the center.
    pub fn text_centered(&mut self, rect: Rect, layout: &Rc<TextLayout>, color: Color, scale: f32) {
        let pos = rect.center() - layout.size * 0.5;
        self.text_scaled(pos, layout, color, scale, rect.center());
    }

    /// Draws an icon `size` points wide, centered on `center`.
    pub fn icon(&mut self, center: Vec2, size: f32, icon: Icon, color: Color) {
        if (self.hidden && !self.warm) || !Rect::from_center_size(center, Vec2::splat(size)).intersects(&self.clip) {
            return;
        }
        let c = color;
        let want = size * self.paint.ppp;
        // Even pixel sizes; small residual scale while animating.
        let px = ((want / 2.0).round() * 2.0).max(4.0);
        let Some(e) = self.text.icon(icon, px as u32) else { return };
        if self.hidden {
            return;
        }
        let at = center * self.paint.ppp;
        let mut min = at - Vec2::splat(want * 0.5);
        if (want - px).abs() < 0.51 {
            min = vec2(min.x.round(), min.y.round());
        }
        let mut s = self.base(Rect::default(), c);
        s.rect = [min.x, min.y, min.x + want, min.y + want];
        s.uv = e.uv;
        s.kind = GLYPH;
        self.push(s, ANY_IMAGE);
    }

    /// Fills `path`, antialiased at the pixels it covers. Subpaths are closed
    /// for the fill; where the path crosses itself, [`FillRule::NonZero`]
    /// decides what is inside. See [`crate::path`].
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// use rust_glass::path::Path;
    /// # fn f(ui: &mut Ui) {
    /// let mut drop = Path::new();
    /// drop.move_to(vec2(20.0, 0.0))
    ///     .cubic_to(vec2(36.0, 20.0), vec2(40.0, 28.0), vec2(40.0, 34.0))
    ///     .arc(vec2(20.0, 34.0), 20.0, 0.0, std::f32::consts::PI)
    ///     .cubic_to(vec2(0.0, 28.0), vec2(4.0, 20.0), vec2(20.0, 0.0));
    /// ui.painter().fill_path(&drop, Color::rgb(0.2, 0.5, 1.0));
    /// # }
    /// ```
    pub fn fill_path(&mut self, path: &Path, color: Color) {
        self.draw_path(path, PathStyle::Fill(FillRule::NonZero), Transform::IDENTITY, color);
    }

    /// Fills `path` moved, scaled or turned by `transform`, with `rule`
    /// deciding what is inside where it crosses itself.
    pub fn fill_path_transformed(&mut self, path: &Path, transform: Transform, rule: FillRule, color: Color) {
        self.draw_path(path, PathStyle::Fill(rule), transform, color);
    }

    /// Draws the outline of `path` with `stroke`: its width, ends, corners
    /// and dashes.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// use rust_glass::path::{LineCap, LineJoin, Path, Stroke};
    /// # fn f(ui: &mut Ui) {
    /// let mut zigzag = Path::new();
    /// zigzag.move_to(vec2(0.0, 20.0)).line_to(vec2(20.0, 0.0)).line_to(vec2(40.0, 20.0));
    /// let pen = Stroke::new(3.0).cap(LineCap::Round).join(LineJoin::Round);
    /// ui.painter().stroke_path(&zigzag, &pen, Color::BLACK);
    /// # }
    /// ```
    pub fn stroke_path(&mut self, path: &Path, stroke: &Stroke, color: Color) {
        self.draw_path(path, PathStyle::Stroke(stroke), Transform::IDENTITY, color);
    }

    /// Draws the outline of `path` moved, scaled or turned by `transform`.
    /// The width scales with it unless [`Stroke::non_scaling`] is set.
    pub fn stroke_path_transformed(
        &mut self,
        path: &Path,
        transform: Transform,
        stroke: &Stroke,
        color: Color,
    ) {
        self.draw_path(path, PathStyle::Stroke(stroke), transform, color);
    }

    fn draw_path(&mut self, path: &Path, style: PathStyle, transform: Transform, color: Color) {
        if self.hidden || color.a * self.opacity <= 0.0 {
            return;
        }
        let clip = self.px(self.clip);
        self.text.path_tiles(path, style, transform, self.paint.ppp, clip);
        let tiles = std::mem::take(&mut self.text.paths.out);
        for t in &tiles {
            let mut s = self.base(Rect::default(), color);
            match *t {
                TileDraw::Solid(r) => s.rect = r,
                TileDraw::Mask(r, uv) => {
                    s.rect = r;
                    s.uv = uv;
                    s.kind = GLYPH;
                }
            }
            self.push(s, ANY_IMAGE);
        }
        self.text.paths.out = tiles;
    }

    /// Blurs what is already painted under `rect` by `radius` points, on
    /// this layer and below. Use it to soften content while it appears or
    /// disappears. A radius below half a point does nothing.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn f(ui: &mut Ui, appear: f32) {
    /// let rect = ui.allocate(vec2(200.0, 80.0));
    /// ui.label("Fading in");
    /// // Sharp once `appear` reaches 1.
    /// ui.painter().blur(rect, 12.0, 10.0 * (1.0 - appear));
    /// # }
    /// ```
    pub fn blur(&mut self, rect: Rect, corner: impl Into<Corner>, radius: f32) {
        if radius < 0.5 {
            return;
        }
        let opacity = std::mem::replace(&mut self.opacity, 1.0);
        self.glass(&Glass::new(rect, corner, Material::blur(radius)));
        self.opacity = opacity;
    }

    /// Paints a distortion wave over `rect`: glass with no shapes, read by
    /// the wave's own shader. `blur` is its largest blur, in points.
    pub(crate) fn wave(&mut self, rect: Rect, u: &WaveUniform, blur: f32) {
        if self.hidden {
            return;
        }
        let mut inst: GlassInst = Zeroable::zeroed();
        inst.bounds = self.px(rect);
        inst.clip = self.px(self.clip);
        inst.mask = self.mask;
        inst.blur = blur * self.paint.ppp;
        inst.opacity = 1.0;
        // Its look changes every frame, which the damage tracker must see.
        inst.tint = [u.f[1][1], u.f[0][3], u.f[1][2], u.f[2][3]];
        self.paint.data.wave = Some(*u);
        let l = &mut self.paint.layers[self.layer];
        l.order.push((true, l.glasses.len() as u32, ImageId(0)));
        l.glasses.push((inst, None));
        l.hints.push([0.0; 4]);
    }

    /// Paints a glass element. It bends and blurs everything painted before
    /// it, on this layer and below.
    pub fn glass(&mut self, g: &Glass) {
        if self.hidden || g.presence <= 0.001 || g.shapes.is_empty() || self.opacity <= 0.001 {
            return;
        }
        // Every glass, menus and morphs included, so nothing changes material
        // half way through a motion. A plain blur or fill, with no bend and no
        // rim, is not glass and stays as it is.
        if let Some((surface, dark)) = self.paint.legacy
            && (g.material.refraction > 0.01 || g.material.rim > 0.001)
            && !g.classic
            && !coloured(g)
        {
            self.legacy_glass(g, surface, dark);
            return;
        }
        if let Some((clear, _, _)) = self.paint.apple
            && g.material.style_response >= 0.5
            && !g.classic
            && !coloured(g)
        {
            let untinted = |m: &Material| Material { tint: None, ..*m };
            let kind = if untinted(&g.material) == untinted(&clear) { AppleGlass::Clear } else { AppleGlass::Regular };
            self.apple_glass(g, kind);
            return;
        }
        let s = self.paint.ppp;
        let styled = self.paint.glass_style.apply(&g.material);
        let m: &Material = &styled;
        // The setting runs from clear over the preset to fully tinted.
        let setting = self.paint.glass_tint.clamp(0.0, 1.0);
        let preset = crate::theme::Theme::DEFAULT_GLASS_TINT;
        let frost = ((setting - preset) / (1.0 - preset)).max(0.0) * m.glass_tint_response;
        let clear = ((preset - setting) / preset).max(0.0) * m.glass_tint_response;
        let solid_ui = if self.paint.reduce_transparency { m.glass_tint_response } else { 0.0 };
        let presence = g.presence * self.opacity;
        let start = self.paint.data.gshapes.len() as u32;
        let mut min_half = f32::MAX;
        for sh in &g.shapes {
            let size = sh.rect.size().max(Vec2::splat(0.5));
            let (rad, n) = sh.corner.resolve(size);
            let c = sh.rect.center();
            min_half = min_half.min(size.x.min(size.y) * 0.5);
            let tint = sh.tint.or(m.tint).unwrap_or(Color::TRANSPARENT);
            // Do not let a missing tint drag neighbours towards black.
            let tint = if tint.a <= 0.0 { m.tint.unwrap_or(Color::WHITE).alpha(0.0) } else { tint };
            self.paint.data.gshapes.push(GShapeInst {
                center: [c.x * s, c.y * s],
                half: [size.x * 0.5 * s, size.y * 0.5 * s],
                radius: [rad.x * s, rad.y * s],
                power: n,
                pad: 0.0,
                tint: tint.to_array(),
            });
        }
        // The curved part cannot be wider than the element, and the bend scales
        // with it so small controls keep the same look.
        let min_half = g.depth_half.unwrap_or(min_half);
        let own = &g.material;
        let mut max_depth = min_half * 0.98;
        // A style that deepens the edge (Crystal) keeps the middle flat, where
        // the labels are: its extra depth stops at 40 % of the half size.
        let deeper = m.depth > own.depth;
        if deeper {
            max_depth = max_depth.min((min_half * 0.4).max(own.depth));
        }
        let k = (max_depth / m.depth.max(0.1)).min(1.0);
        let depth = m.depth * k;
        let bend = if deeper {
            // No floor on small elements, which would bend a thin edge hard;
            // still never less than the glass as designed bends there.
            let own_k = (min_half * 0.98 / own.depth.max(0.1)).min(1.0);
            (m.refraction * k).max((own.refraction * own_k.max(0.35)).min(m.refraction))
        } else {
            m.refraction * k.max(0.35)
        };
        let refraction = bend * presence;
        // A style's prism splits the colours by at most 2 pt where the bend is
        // greatest, at the rim, and never by less than the glass as designed,
        // so no rainbow spreads deep into the body.
        let dispersion = if m.dispersion > own.dispersion && bend > 0.0 {
            m.dispersion.min((2.0 / bend).max(own.dispersion))
        } else {
            m.dispersion
        };

        let d = g.darkness;
        let mut lo = lerp(m.light_range.0, m.dark_range.0, d);
        let mut hi = lerp(m.light_range.1, m.dark_range.1, d);
        // Increase Contrast frosts glass a little more, besides its border.
        let contrast = if self.paint.increase_contrast && m.rim > 0.0 { 1.0 } else { 0.0 };
        let solid = solid_ui.max(frost * 0.72).max(0.3 * contrast * m.glass_tint_response);
        let target = lerp(0.97, 0.13, d);
        if m.tint.is_none() {
            lo *= 1.0 - 0.05 * clear;
            hi = lerp(hi, 1.0, 0.25 * clear);
        }
        // The frost setting moves from clear to fully tinted.
        if m.tint.is_none() || m.tint_follow > 0.5 {
            lo = lerp(lo, target, solid);
            hi = lerp(hi, lerp(1.0, 0.18, d), solid);
        }
        let blur = m.blur * (1.0 + frost * 1.5) * (1.0 - 0.62 * clear) + 12.0 * solid_ui;
        let mut blur_px = blur * s;
        if blur <= 0.0 && own.blur > 0.0 && m.style_response > 0.0 {
            // A style without blur (Lite) still reads the backdrop from level 3
            // of the blur chain, which the light spill and the dark edge
            // already need. log2(1 + 0.75 * 9.35) is just over 3 (exactly 3
            // falls a rounding below it), so the shader takes one lookup there
            // and mixes no second level, and the full size copy is not needed.
            blur_px = 9.35;
        }
        let bounds = g.bounds();
        // The owner turned glass drop shadows off; to restore them, use the
        // line below instead of 0.0 and everything else follows. Glass that
        // asks for its shadow (the open morph menu, as on iOS) keeps it.
        // let shadow = (m.shadow * (1.0 + g.shadow_boost)).min(0.6);
        let shadow: f32 = if g.cast_shadow { (m.shadow * (1.0 + g.shadow_boost)).min(0.6) } else { 0.0 };
        let cast = shadow > 0.0;
        // Without a shadow each glass shades only its body, its soft outline
        // and the bridges between fused shapes.
        let grow = if cast { m.shadow_radius * 2.0 + m.shadow_y.abs() + 3.0 } else { 2.0 };
        let c = bounds.center();
        // The light of a press covers small controls and stays a spot on
        // large ones.
        let (glow_at, glow) = g.glow.unwrap_or((c, 0.0));
        let glow_radius =
            g.glow_radius.unwrap_or_else(|| (bounds.width().max(bounds.height()) * 0.5).clamp(22.0, 70.0));
        let inst = GlassInst {
            bounds: self.px(bounds.expand(grow + g.fuse * 0.3)),
            clip: self.px(self.clip),
            tint: [m.sideways, m.corner_dispersion, d, m.tint_follow],
            shape_start: start,
            shape_count: g.shapes.len() as u32,
            mask: self.mask,
            fuse: g.fuse * s,
            inner_amount: refraction * s,
            inner_height: depth * s,
            outer_amount: m.outer_refraction * k * presence * s,
            outer_height: m.outer_depth * k * s,
            dispersion,
            blur: blur_px * presence.sqrt(),
            magnify: lerp(1.0, m.magnify, presence),
            opacity: presence,
            face_lo: lo,
            face_hi: hi,
            saturation: m.saturation,
            light_bend: g.light_bend,
            rim: (m.rim * lerp(1.0, 0.72, d)).min(1.0),
            rim_width: m.rim_width * s.max(1.0),
            dark_edge: m.dark_edge.min(0.9),
            light_spill: m.light_spill * presence,
            inner_glow: m.inner_glow * lerp(1.0, 0.6, d),
            inner_shadow: m.inner_shadow,
            brightness: g.brightness,
            rim_base: m.rim_base,
            pinch: m.pinch * k * presence * s,
            pinch_width: m.pinch_width * k * s,
            origin: [c.x * s, c.y * s],
            shadow: shadow * presence,
            // The renderer keeps later paint above the shadow's reach, so a
            // glass that casts none reaches nowhere.
            shadow_radius: if cast { m.shadow_radius * s } else { 0.0 },
            shadow_y: if cast { m.shadow_y * s } else { 0.0 },
            shadow_tint: m.shadow_tint,
            glow_pos: [glow_at.x * s, glow_at.y * s],
            glow: glow * presence,
            glow_radius: glow_radius * s,
            interior: [0.0; 4],
            contrast,
            pad: [if g.full_resolution { 1.0 } else { 0.0 }, g.outline.clamp(0.0, 1.0), 0.0],
        };
        let l = &mut self.paint.layers[self.layer];
        l.order.push((true, l.glasses.len() as u32, ImageId(0)));
        l.glasses.push((inst, g.stat_key));
        let hint = g.capture_hint.map_or([0.0; 4], |r| [r.min.x * s, r.min.y * s, r.max.x * s, r.max.y * s]);
        self.paint.layers[self.layer].hints.push(hint);
    }

    /// Paints `g` as legacy glass (see
    /// [`Theme::legacy_glass`](crate::Theme::legacy_glass)): the shader has its
    /// numbers, so only the shape, the surface and the press go along.
    fn legacy_glass(&mut self, g: &Glass, surface: f32, dark: bool) {
        const LEGACY_SHADOW_REACH: f32 = 36.0;
        let s = self.paint.ppp;
        let presence = g.presence * self.opacity;
        let start = self.paint.data.gshapes.len() as u32;
        let mut side = 0.0f32;
        for sh in &g.shapes {
            let size = sh.rect.size().max(Vec2::splat(0.5));
            side = side.max(size.x.min(size.y));
            let (rad, n) = sh.corner.resolve(size);
            let c = sh.rect.center();
            self.paint.data.gshapes.push(GShapeInst {
                center: [c.x * s, c.y * s],
                half: [size.x * 0.5 * s, size.y * 0.5 * s],
                radius: [rad.x * s, rad.y * s],
                power: n,
                pad: 0.0,
                tint: sh.tint.unwrap_or(Color::WHITE.alpha(0.0)).to_array(),
            });
        }
        // From their button to their dialog as the glass grows, continuously,
        // so a button morphing into a menu never changes material at a step.
        let t = crate::geometry::smoothstep(56.0, 180.0, g.depth_half.map_or(side, |h| side.max(h * 2.0)));
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let surface = mix(surface, if dark { 0.4 } else { 0.6 });
        let bounds = g.bounds();
        let cast = self.paint.legacy_shadows;
        // As far as the shadow shows, only while it is drawn: its 10 % at a
        // deviation of 14 points is under a quarter of a step of 8-bit colour
        // 32 points past the edge, with its 4 point drop 36. It reached 48,
        // and the 12 points more around every glass were drawn again with it
        // on every frame a glass moved.
        let grow = if cast { LEGACY_SHADOW_REACH } else { 2.0 };
        let c = bounds.center();
        let (glow_at, glow) = g.glow.unwrap_or((c, 0.0));
        // A spot under the finger: this glass is pale already, and a full
        // light over a bar's height washed half of it out white.
        let glow_radius = g.glow_radius.unwrap_or_else(|| bounds.height().min(44.0));
        // Android's blur of 2 points (16 in their dialog), as the deviation it draws.
        let sigma = 0.57735 * mix(2.0, 16.0) * s + 0.5;
        let inst = GlassInst {
            bounds: self.px(bounds.expand(grow)),
            clip: self.px(self.clip),
            tint: [0.0, 0.0, if dark { 1.0 } else { 0.0 }, 0.0],
            shape_start: start,
            shape_count: g.shapes.len() as u32,
            mask: self.mask,
            fuse: g.fuse * s,
            inner_amount: mix(24.0, 48.0) * s,
            inner_height: mix(12.0, 24.0) * s,
            outer_amount: 0.0,
            outer_height: 0.0,
            dispersion: 0.0,
            blur: apple_blur_px(sigma),
            magnify: 1.0,
            opacity: presence,
            face_lo: surface,
            face_hi: 1.0,
            saturation: 1.5,
            light_bend: 0.0,
            rim: 0.5,
            rim_width: s,
            dark_edge: 0.0,
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            brightness: g.brightness + if dark { 0.0 } else { 0.08 * t },
            rim_base: 0.0,
            pinch: 0.0,
            pinch_width: 0.0,
            origin: [c.x * s, c.y * s],
            // Theirs always casts one.
            shadow: if cast { 0.1 * presence } else { 0.0 },
            shadow_radius: 24.0 * s,
            shadow_y: 4.0 * s,
            shadow_tint: 0.0,
            glow_pos: [glow_at.x * s, glow_at.y * s],
            glow: glow * presence * 0.28,
            glow_radius: glow_radius * s,
            interior: [0.0; 4],
            contrast: 0.0,
            // Full resolution; the last number picks the legacy shading.
            pad: [0.0, 0.0, 2.0],
        };
        let l = &mut self.paint.layers[self.layer];
        l.order.push((true, l.glasses.len() as u32, ImageId(0)));
        l.glasses.push((inst, g.stat_key));
        let hint = g.capture_hint.map_or([0.0; 4], |r| [r.min.x * s, r.min.y * s, r.max.x * s, r.max.y * s]);
        self.paint.layers[self.layer].hints.push(hint);
    }

    /// Paints `g` as Apple's glass of `kind`, for its size and darkness (see
    /// [`Theme::experimental_glass`](crate::Theme::experimental_glass)). The
    /// material gives only its tint and its shadow.
    fn apple_glass(&mut self, g: &Glass, kind: AppleGlass) {
        let s = self.paint.ppp;
        let m = &g.material;
        let presence = g.presence * self.opacity;
        let start = self.paint.data.gshapes.len() as u32;
        let mut min_half = f32::MAX;
        let mut max_half = 0.0f32;
        for sh in &g.shapes {
            let size = sh.rect.size().max(Vec2::splat(0.5));
            let (rad, n) = sh.corner.resolve(size);
            let c = sh.rect.center();
            min_half = min_half.min(size.x.min(size.y) * 0.5);
            max_half = max_half.max(size.x.min(size.y) * 0.5);
            let tint = sh.tint.or(m.tint).unwrap_or(Color::TRANSPARENT);
            let tint = if tint.a <= 0.0 { m.tint.unwrap_or(Color::WHITE).alpha(0.0) } else { tint };
            // Apple's tinted glass is an opaque fill of the tint that follows the
            // backdrop a little.
            let tint = if tint.a >= 0.8 { tint.alpha(1.0) } else { tint };
            self.paint.data.gshapes.push(GShapeInst {
                center: [c.x * s, c.y * s],
                half: [size.x * 0.5 * s, size.y * 0.5 * s],
                radius: [rad.x * s, rad.y * s],
                power: n,
                pad: 0.0,
                tint: tint.to_array(),
            });
        }
        let d = g.darkness;
        // The class (tone, blur) is the smallest shape's. The band is the
        // largest shape's at most: the shader bends each shape by its size.
        let (min_half, max_half) = match g.depth_half {
            Some(h) => (h, h),
            None => (min_half, max_half),
        };
        let tint = self.paint.apple.map_or(0.5, |a| a.2);
        let o = kind
            .optics(min_half * 2.0, d, self.paint.reduce_transparency, self.paint.increase_contrast)
            .clear_to_tinted(tint, d);
        let band = kind.optics(max_half * 2.0, d, false, false);
        let (kr, kd) = self.paint.apple_bend;
        let wanted = band.depth * kd;
        let depth = wanted.min(max_half * 0.98).max(0.1);
        let refraction = band.refraction * kr * depth / wanted.max(0.1) * presence;
        let bounds = g.bounds();
        let shadow: f32 = if g.cast_shadow && self.paint.experimental_shadows { (m.shadow * (1.0 + g.shadow_boost)).min(0.6) } else { 0.0 };
        let cast = shadow > 0.0;
        let grow = if cast { m.shadow_radius * 2.0 + m.shadow_y.abs() + 3.0 } else { 2.0 };
        let c = bounds.center();
        let (glow_at, glow) = g.glow.unwrap_or((c, 0.0));
        let glow_radius =
            g.glow_radius.unwrap_or_else(|| (bounds.width().max(bounds.height()) * 0.5).clamp(22.0, 70.0));
        // Light regular glass over light content shows a dark hairline round
        // it (the bar buttons on the owner's iPhone): the rim, a screen
        // blend, cannot show there.
        let hairline = if kind == AppleGlass::Regular { APPLE_HAIRLINE * (1.0 - d.clamp(0.0, 1.0)) } else { 0.0 };
        let outline = g.outline.max(hairline);
        let inst = GlassInst {
            bounds: self.px(bounds.expand(grow + g.fuse * 0.3)),
            clip: self.px(self.clip),
            // Clear glass is the same in light and dark.
            tint: [0.0, 0.0, if kind == AppleGlass::Clear { 0.0 } else { d }, o.tint_follow],
            shape_start: start,
            shape_count: g.shapes.len() as u32,
            mask: self.mask,
            fuse: g.fuse * s,
            inner_amount: refraction * s,
            inner_height: depth * s,
            // Apple's glass has no outer ring: these carry its band's share of
            // a shape's half size and its bend per band width to the shader.
            outer_amount: 2.3 * kr,
            outer_height: 0.66 * kd,
            dispersion: 0.0,
            blur: apple_blur_px(o.blur_sigma * s) * presence.sqrt(),
            magnify: 1.0,
            opacity: presence,
            face_lo: o.range.0,
            face_hi: o.range.1,
            saturation: o.saturation,
            // The light falls from the top left: the rim is brightest on the
            // top left and bottom right.
            light_bend: g.light_bend - std::f32::consts::FRAC_PI_4,
            rim: o.rim,
            rim_width: s.max(1.0),
            dark_edge: 0.0,
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            brightness: g.brightness,
            rim_base: 0.05,
            pinch: 0.0,
            pinch_width: 0.0,
            origin: [c.x * s, c.y * s],
            shadow: shadow * presence,
            shadow_radius: if cast { m.shadow_radius * s } else { 0.0 },
            shadow_y: if cast { m.shadow_y * s } else { 0.0 },
            shadow_tint: 0.0,
            glow_pos: [glow_at.x * s, glow_at.y * s],
            glow: glow * presence,
            glow_radius: glow_radius * s,
            interior: [0.0; 4],
            contrast: 0.0,
            // The last flag asks the shader for Apple's profiles.
            pad: [if g.full_resolution { 1.0 } else { 0.0 }, outline.clamp(0.0, 1.0), 1.0],
        };
        let l = &mut self.paint.layers[self.layer];
        l.order.push((true, l.glasses.len() as u32, ImageId(0)));
        l.glasses.push((inst, g.stat_key));
        let hint = g.capture_hint.map_or([0.0; 4], |r| [r.min.x * s, r.min.y * s, r.max.x * s, r.max.y * s]);
        self.paint.layers[self.layer].hints.push(hint);
    }
}

/// Whether `g` carries a colour (a tinted chip, a prominent or coloured
/// button): experimental glass leaves those on the classic glass, where they
/// stay as bright as without it. White and grey tints are not colours.
pub(crate) fn coloured(g: &Glass) -> bool {
    let chroma = |c: Color| c.a >= 0.3 && c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b) > 0.12;
    g.material.tint.is_some_and(chroma) || g.shapes.iter().any(|s| s.tint.is_some_and(chroma))
}

/// Strength of the hairline round light regular Apple glass, fitted to the
/// owner's iPhone (Preview's bar buttons over a page): about a fifth darker
/// than the glass at the edge turned from the light.
const APPLE_HAIRLINE: f32 = 0.4;

/// The blur radius in pixels that gives a Gaussian blur of `sigma` pixels,
/// as measured from rendered edges.
fn apple_blur_px(sigma: f32) -> f32 {
    sigma * APPLE_BLUR_PER_SIGMA
}

/// Calibrated by rendering a black and white edge under glass and fitting an
/// error function to it.
const APPLE_BLUR_PER_SIGMA: f32 = 1.56;
