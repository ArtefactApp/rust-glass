//! Vector paths rasterized into the glyph atlas, where icons go too, and
//! drawn as tinted coverage like glyphs.
//!
//! A path is rasterized at its exact size in pixels, in tiles of
//! [`TILE`] pixels. A tile all outside the path costs nothing and one all
//! inside is drawn as a plain rectangle, so a large fill only takes room in
//! the atlas along its edge. Only tiles inside the clip are rasterized.
//!
//! Tiles are cached by the path, its style, the linear part of its transform
//! and the quarter pixel its origin falls on, so a path that moves is not
//! rasterized again. A path that scales from frame to frame is rasterized at
//! scales about 3 percent apart and drawn at its exact size; it is drawn
//! sharp again the frame after it stops.
//!
//! Paths take room from the bottom of the atlas up, at most a quarter of it.
//! When half of that is used at the start of a frame, the paths are dropped
//! and those still drawn are rasterized again, so paths never empty the
//! atlas of glyphs.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use super::{AtlasEntry, TextEngine};
use crate::path::{FillRule, Path, Stroke, Transform};

/// Width and height of a tile in pixels.
pub(crate) const TILE: i32 = 256;
/// Tiles remembered at most, empty and solid ones included.
pub(crate) const MAX_TILES: usize = 1 << 15;
/// Paths may take this fraction of the atlas, by height.
const SHARE: u32 = 4;
/// A path drawn at more transforms than this in one frame counts as at
/// rest at all of them.
const MAX_SEEN: usize = 64;

/// How a path is painted.
#[derive(Clone, Copy)]
pub(crate) enum PathStyle<'a> {
    Fill(FillRule),
    Stroke(&'a Stroke),
}

/// A tile to draw, in pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TileDraw {
    /// All inside the path.
    Solid([f32; 4]),
    /// Partly inside: the rectangle and its coverage in the glyph atlas.
    Mask([f32; 4], [f32; 4]),
}

#[derive(Clone, Copy)]
enum Tile {
    Empty,
    Solid,
    Mask(AtlasEntry),
}

/// Room for paths, packed in rows from the bottom of the atlas up.
pub(crate) struct PathShelf {
    size: u32,
    x: u32,
    /// The bottom of the current row, exclusive.
    base: u32,
    row: u32,
    /// The highest row used, or the size when empty.
    pub(crate) top: u32,
}

impl PathShelf {
    pub(crate) fn new(size: u32) -> Self {
        Self { size, x: 1, base: size - 1, row: 0, top: size }
    }

    /// Rows of the atlas in use.
    pub(crate) fn used(&self) -> u32 {
        self.size - self.top
    }

    /// Room for `w` by `h` pixels no higher than `floor`.
    fn allocate(&mut self, w: u32, h: u32, floor: u32) -> Option<(u32, u32)> {
        if w + 2 > self.size {
            return None;
        }
        let (mut x, mut base, mut row) = (self.x, self.base, self.row);
        if x + w + 1 > self.size {
            x = 1;
            base = base.checked_sub(row + 1)?;
            row = 0;
        }
        let y = base.checked_sub(h)?;
        if y < floor {
            return None;
        }
        self.x = x + w + 1;
        self.base = base;
        self.row = row.max(h);
        self.top = self.top.min(y);
        Some((x, y))
    }
}

/// The transforms a path was drawn at in a frame.
#[derive(Default)]
struct Seen {
    frame: u64,
    now: Vec<[u32; 4]>,
    before: Vec<[u32; 4]>,
}

/// Rasterized tiles of paths, and what drawing them needs.
#[derive(Default)]
pub(crate) struct PathCache {
    tiles: HashMap<(u64, i32, i32), Tile>,
    /// Bounds in pixels of each rasterized form of a path.
    boxes: HashMap<u64, Option<[i32; 4]>>,
    /// The transforms each path was drawn at lately, to tell a path that
    /// scales from one at rest.
    seen: HashMap<u64, Seen>,
    frame: u64,
    coverage: Vec<u8>,
    zeno: zeno::Scratch,
    dashes: Vec<f32>,
    missing: Vec<(i32, i32, [i32; 4])>,
    uploads: Vec<(i32, i32, Tile, u32, u32, Vec<u8>)>,
    /// What to draw for the last path.
    pub(crate) out: Vec<TileDraw>,
    /// A path was drawn while it scaled: the next frame draws it sharp.
    pub(crate) moving: bool,
    /// The paths did not all fit this frame.
    pub(crate) full: bool,
    resets: u64,
    /// A texel of full coverage in the atlas, for solid tiles: drawn as
    /// coverage, they meet the tiles around them exactly, where a filled
    /// rectangle's soft edge would leave a faint line.
    white: Option<[f32; 4]>,
}

impl PathCache {
    pub(crate) fn begin_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.moving = false;
        self.full = false;
        if frame.is_multiple_of(240) {
            self.seen.retain(|_, s| frame - s.frame < 240);
        }
    }

    pub(crate) fn needs_reset(&self) -> bool {
        self.full || self.tiles.len() > MAX_TILES
    }

    fn clear(&mut self) {
        if !self.tiles.is_empty() {
            self.resets += 1;
        }
        self.tiles.clear();
        self.boxes.clear();
        self.white = None;
    }

    /// Returns `true` when path `g` is drawn at a transform it was not
    /// drawn at last frame, though it was drawn: it is scaling or turning.
    fn moves(&mut self, g: u64, lin: [u32; 4]) -> bool {
        let frame = self.frame;
        let s = self.seen.entry(g).or_default();
        if s.frame != frame {
            if s.frame + 1 == frame {
                std::mem::swap(&mut s.now, &mut s.before);
            } else {
                s.before.clear();
            }
            s.now.clear();
            s.frame = frame;
        }
        let moving = !s.before.is_empty() && s.before.len() < MAX_SEEN && !s.before.contains(&lin);
        if s.now.len() < MAX_SEEN && !s.now.contains(&lin) {
            s.now.push(lin);
        }
        moving
    }
}

fn zeno_style<'a>(style: PathStyle<'a>, ppp: f32, dashes: &'a mut Vec<f32>) -> zeno::Style<'a> {
    match style {
        PathStyle::Fill(FillRule::NonZero) => zeno::Style::Fill(zeno::Fill::NonZero),
        PathStyle::Fill(FillRule::EvenOdd) => zeno::Style::Fill(zeno::Fill::EvenOdd),
        PathStyle::Stroke(s) => zeno::Style::Stroke(s.to_zeno(ppp, dashes)),
    }
}

impl TextEngine {
    /// Empties the room of paths.
    pub(crate) fn reset_paths(&mut self) {
        self.paths.clear();
        self.path_shelf = PathShelf::new(self.atlas_size);
    }

    /// The path cache: tiles remembered, rows of the glyph atlas they take,
    /// and how many times it was emptied to make room.
    pub fn path_stats(&self) -> (usize, u32, u64) {
        (self.paths.tiles.len(), self.path_shelf.used(), self.paths.resets)
    }

    /// The most rows of the glyph atlas paths may take.
    pub(crate) fn path_rows(&self) -> u32 {
        self.atlas_size / SHARE
    }

    /// Puts `w` by `h` pixels of coverage in the room of paths.
    fn insert_path(&mut self, w: u32, h: u32, data: Vec<u8>) -> Option<AtlasEntry> {
        let floor = |t: &Self| (t.shelf.y + t.shelf.row + 1).max(t.atlas_size - t.path_rows());
        let mut place = self.path_shelf.allocate(w, h, floor(self));
        if place.is_none() && self.atlas_size < super::MAX_ATLAS_SIZE {
            // Growing drops the paths; the frame is laid out again.
            self.grow_atlas();
            place = self.path_shelf.allocate(w, h, floor(self));
        }
        let Some((x, y)) = place else {
            self.paths.full = true;
            return None;
        };
        let size = self.atlas_size as f32;
        self.uploads.push(super::AtlasUpload { color: false, x, y, w, h, data });
        Some(AtlasEntry {
            uv: [x as f32 / size, y as f32 / size, (x + w) as f32 / size, (y + h) as f32 / size],
            offset: crate::geometry::Vec2::ZERO,
            size: crate::geometry::vec2(w as f32, h as f32),
            color: false,
        })
    }

    /// The middle of a block of full coverage in the atlas, as a texture
    /// rectangle of no size.
    fn white_uv(&mut self) -> Option<[f32; 4]> {
        if self.paths.white.is_none() {
            let e = self.insert_path(4, 4, vec![255; 16])?;
            let (x, y) = ((e.uv[0] + e.uv[2]) * 0.5, (e.uv[1] + e.uv[3]) * 0.5);
            self.paths.white = Some([x, y, x, y]);
        }
        self.paths.white
    }

    /// Rasterizes what is missing of `path` drawn with `style` through
    /// `transform` (points to points) at `ppp` pixels per point, inside
    /// `clip` (pixels), and leaves the tiles to draw in `self.paths.out`.
    pub(crate) fn path_tiles(
        &mut self,
        path: &Path,
        style: PathStyle,
        transform: Transform,
        ppp: f32,
        clip: [f32; 4],
    ) {
        self.paths.out.clear();
        let m = transform.then(Transform::scale(ppp));
        let det = m.a * m.d - m.b * m.c;
        if !m.is_finite() || det.abs() < 1e-12 || path.is_empty() {
            return;
        }
        let mut h = DefaultHasher::new();
        path.hash_into(&mut h);
        match style {
            PathStyle::Fill(rule) => (0u8, rule).hash(&mut h),
            PathStyle::Stroke(s) => {
                1u8.hash(&mut h);
                s.hash_into(&mut h);
                if s.non_scaling {
                    ppp.to_bits().hash(&mut h);
                }
            }
        }
        let g = h.finish();
        let lin = [m.a, m.b, m.c, m.d];
        let moving = self.paths.moves(g, lin.map(f32::to_bits));
        self.paths.moving |= moving;

        // While it scales, it is rasterized at scales 2^(1/24) apart and
        // drawn stretched by the rest, `r`.
        let s = det.abs().sqrt();
        let (lq, r) = if moving {
            let sq = ((s.log2() * 24.0).round() / 24.0).exp2();
            (lin.map(|v| (v / s * 65536.0).round() / 65536.0 * sq), s / sq)
        } else {
            (lin, 1.0)
        };
        // The origin's place within its pixel, to a quarter pixel below it,
        // so a path on whole pixels is rasterized exactly there.
        let (wx, wy) = (m.e.floor(), m.f.floor());
        let bx = ((m.e - wx) * 4.0).floor().clamp(0.0, 3.0);
        let by = ((m.f - wy) * 4.0).floor().clamp(0.0, 3.0);
        let (ox, oy) = (bx / 4.0, by / 4.0);
        let mut h = DefaultHasher::new();
        (g, lq.map(f32::to_bits), bx as u8, by as u8).hash(&mut h);
        let k = h.finish();
        let zt = |dx: f32, dy: f32| zeno::Transform::new(lq[0], lq[1], lq[2], lq[3], ox + dx, oy + dy);

        let p = &mut self.paths;
        let bbox = *p.boxes.entry(k).or_insert_with(|| {
            let b = zeno::bounds(&path.cmds, zeno_style(style, ppp, &mut p.dashes), Some(zt(0.0, 0.0)));
            let lim = (1 << 24) as f32;
            let ok = [b.min.x, b.min.y, b.max.x, b.max.y].iter().all(|v| v.is_finite() && v.abs() < lim);
            (ok && b.max.x > b.min.x && b.max.y > b.min.y).then(|| {
                [b.min.x.floor() as i32, b.min.y.floor() as i32, b.max.x.ceil() as i32, b.max.y.ceil() as i32]
            })
        });
        let Some(bbox) = bbox else { return };

        // The clip in the pixels of the raster, a pixel larger.
        let to_raster = |x: f32, y: f32| {
            if moving { ((x - m.e) / r + ox, (y - m.f) / r + oy) } else { (x - wx, y - wy) }
        };
        let (c0, c1) = (to_raster(clip[0], clip[1]), to_raster(clip[2], clip[3]));
        let vis = [
            bbox[0].max(c0.0.floor() as i32 - 1),
            bbox[1].max(c0.1.floor() as i32 - 1),
            bbox[2].min(c1.0.ceil() as i32 + 1),
            bbox[3].min(c1.1.ceil() as i32 + 1),
        ];
        if vis[0] >= vis[2] || vis[1] >= vis[3] {
            return;
        }
        // Tiles start at the top left of the path, so a small one is one tile.
        let cells = [
            (vis[0] - bbox[0]).div_euclid(TILE),
            (vis[1] - bbox[1]).div_euclid(TILE),
            (vis[2] - 1 - bbox[0]).div_euclid(TILE),
            (vis[3] - 1 - bbox[1]).div_euclid(TILE),
        ];
        let cell = |tx: i32, ty: i32| {
            [
                bbox[0] + tx * TILE,
                bbox[1] + ty * TILE,
                (bbox[0] + (tx + 1) * TILE).min(bbox[2]),
                (bbox[1] + (ty + 1) * TILE).min(bbox[3]),
            ]
        };

        // Rasterize the missing tiles at once, a pixel beyond each, so the
        // sampler blends across their edges as across any other pixel.
        p.missing.clear();
        for ty in cells[1]..=cells[3] {
            for tx in cells[0]..=cells[2] {
                if !p.tiles.contains_key(&(k, tx, ty)) {
                    p.missing.push((tx, ty, cell(tx, ty)));
                }
            }
        }
        if !p.missing.is_empty() {
            let mut u = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
            for (_, _, c) in &p.missing {
                u = [u[0].min(c[0] - 1), u[1].min(c[1] - 1), u[2].max(c[2] + 1), u[3].max(c[3] + 1)];
            }
            let (uw, uh) = ((u[2] - u[0]) as usize, (u[3] - u[1]) as usize);
            p.coverage.clear();
            p.coverage.resize(uw * uh, 0);
            let style = zeno_style(style, ppp, &mut p.dashes);
            zeno::Mask::with_scratch(&path.cmds, &mut p.zeno)
                .style(style)
                .transform(Some(zt(-u[0] as f32, -u[1] as f32)))
                .size(uw as u32, uh as u32)
                .render_into(&mut p.coverage, None);
            p.uploads.clear();
            for &(tx, ty, c) in &p.missing {
                let (x0, y0) = ((c[0] - 1 - u[0]) as usize, (c[1] - 1 - u[1]) as usize);
                let (w, h) = ((c[2] - c[0] + 2) as usize, (c[3] - c[1] + 2) as usize);
                let rows = (0..h).map(|y| &p.coverage[(y0 + y) * uw + x0..][..w]);
                // Judged without the pixel around it, which its neighbours
                // draw.
                let (mut none, mut all) = (true, true);
                for row in rows.clone().skip(1).take(h - 2) {
                    let inner = &row[1..w - 1];
                    none &= inner.iter().all(|v| *v == 0);
                    all &= inner.iter().all(|v| *v == 255);
                }
                if none || all {
                    p.uploads.push((tx, ty, if none { Tile::Empty } else { Tile::Solid }, 0, 0, Vec::new()));
                } else {
                    let mut data = Vec::with_capacity(w * h);
                    for row in rows {
                        data.extend_from_slice(row);
                    }
                    p.uploads.push((tx, ty, Tile::Empty, w as u32, h as u32, data));
                }
            }
            let mut uploads = std::mem::take(&mut self.paths.uploads);
            for (tx, ty, tile, w, h, data) in uploads.drain(..) {
                let tile = if w == 0 {
                    tile
                } else {
                    match self.insert_path(w, h, data) {
                        Some(e) => Tile::Mask(e),
                        // Not drawn this frame; the next one makes room.
                        None => continue,
                    }
                };
                self.paths.tiles.insert((k, tx, ty), tile);
            }
            self.paths.uploads = uploads;
        }

        let solid = (cells[1]..=cells[3]).any(|ty| {
            (cells[0]..=cells[2]).any(|tx| matches!(self.paths.tiles.get(&(k, tx, ty)), Some(Tile::Solid)))
        });
        let white = if solid { self.white_uv() } else { None };

        // The tiles, on whole pixels: at rest where they were rasterized,
        // while scaling where their edges fall, so neighbours meet exactly.
        let p = &mut self.paths;
        for ty in cells[1]..=cells[3] {
            for tx in cells[0]..=cells[2] {
                let Some(tile) = p.tiles.get(&(k, tx, ty)) else { continue };
                let c = cell(tx, ty);
                let rect = if moving {
                    let at = |x: i32, y: i32| {
                        (((x as f32 - ox) * r + m.e).round(), ((y as f32 - oy) * r + m.f).round())
                    };
                    let (a, b) = (at(c[0], c[1]), at(c[2], c[3]));
                    [a.0, a.1, b.0, b.1]
                } else {
                    [c[0] as f32 + wx, c[1] as f32 + wy, c[2] as f32 + wx, c[3] as f32 + wy]
                };
                if rect[0] >= rect[2] || rect[1] >= rect[3] {
                    continue;
                }
                match tile {
                    Tile::Empty => {}
                    Tile::Solid => p.out.push(match white {
                        Some(uv) => TileDraw::Mask(rect, uv),
                        None => TileDraw::Solid(rect),
                    }),
                    Tile::Mask(e) => {
                        // The pixel around the tile is only for blending.
                        let du = (e.uv[2] - e.uv[0]) / e.size.x;
                        let dv = (e.uv[3] - e.uv[1]) / e.size.y;
                        let uv = [e.uv[0] + du, e.uv[1] + dv, e.uv[2] - du, e.uv[3] - dv];
                        p.out.push(TileDraw::Mask(rect, uv));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::vec2;

    /// Coverage drawn for `path`, in pixels, summed over its tiles: what
    /// was uploaded for partial tiles and the area of solid ones.
    fn drawn(t: &mut TextEngine, path: &Path, style: PathStyle, tr: Transform) -> f32 {
        t.uploads.clear();
        t.path_tiles(path, style, tr, 1.0, [0.0, 0.0, 4000.0, 4000.0]);
        let mut sum = 0.0;
        for d in &t.paths.out {
            match d {
                TileDraw::Solid(r) => sum += (r[2] - r[0]) * (r[3] - r[1]),
                TileDraw::Mask(r, uv) if uv[0] == uv[2] => sum += (r[2] - r[0]) * (r[3] - r[1]),
                TileDraw::Mask(..) => {}
            }
        }
        // Without the block solid tiles read.
        for u in t.uploads.iter().filter(|u| u.w != 4 || u.h != 4) {
            // Without the pixel around each tile.
            for y in 1..u.h - 1 {
                for x in 1..u.w - 1 {
                    sum += u.data[(y * u.w + x) as usize] as f32 / 255.0;
                }
            }
        }
        sum
    }

    #[test]
    fn a_circle_covers_its_area_and_a_square_is_solid() {
        let mut t = TextEngine::new();
        t.paths.begin_frame(1);
        let circle = Path::new().with_arc(vec2(400.0, 400.0), 300.0, 0.0, std::f32::consts::TAU).closed();
        let area = drawn(&mut t, &circle, PathStyle::Fill(FillRule::NonZero), Transform::IDENTITY);
        let want = std::f32::consts::PI * 300.0 * 300.0;
        assert!((area - want).abs() / want < 0.005, "{area} for {want}");
        // Inside the circle is solid: few tiles are uploaded.
        let solid = |d: &TileDraw| matches!(d, TileDraw::Mask(_, uv) if uv[0] == uv[2]);
        assert!(t.paths.out.iter().any(solid));

        let mut square = Path::new();
        square.rect(crate::geometry::rect(10.0, 10.0, 200.0, 200.0));
        let area = drawn(&mut t, &square, PathStyle::Fill(FillRule::NonZero), Transform::IDENTITY);
        assert_eq!(area, 200.0 * 200.0);
        assert!(t.paths.out.iter().all(solid), "a square on whole pixels is all solid");
        let at: Vec<_> =
            t.paths.out.iter().map(|d| if let TileDraw::Mask(r, _) = d { *r } else { [0.0; 4] }).collect();
        let min = at.iter().fold([f32::MAX; 2], |m, r| [m[0].min(r[0]), m[1].min(r[1])]);
        assert_eq!(min, [10.0, 10.0]);
    }

    #[test]
    fn strokes_cover_width_times_length() {
        let mut t = TextEngine::new();
        t.paths.begin_frame(1);
        let line = Path::new().with_move_to(vec2(20.0, 50.5)).with_line_to(vec2(320.0, 50.5));
        let area = drawn(&mut t, &line, PathStyle::Stroke(&Stroke::new(4.0)), Transform::IDENTITY);
        assert!((area - 1200.0).abs() < 2.0, "{area}");
        // Scaled twice as large, the stroke grows with it.
        let area = drawn(&mut t, &line, PathStyle::Stroke(&Stroke::new(4.0)), Transform::scale(2.0));
        assert!((area - 4800.0).abs() < 8.0, "{area}");
        // Unless it keeps its width.
        let s = Stroke::new(4.0).non_scaling();
        let area = drawn(&mut t, &line, PathStyle::Stroke(&s), Transform::scale(2.0));
        assert!((area - 2400.0).abs() < 4.0, "{area}");
    }

    #[test]
    fn moving_a_path_reuses_its_tiles() {
        let mut t = TextEngine::new();
        let star = Path::new()
            .with_move_to(vec2(50.0, 0.0))
            .with_line_to(vec2(80.0, 100.0))
            .with_line_to(vec2(0.0, 35.0))
            .with_line_to(vec2(100.0, 35.0))
            .with_line_to(vec2(20.0, 100.0))
            .closed();
        let fill = PathStyle::Fill(FillRule::EvenOdd);
        for (i, x) in [10.0, 30.0, 47.0, 300.0].into_iter().enumerate() {
            t.paths.begin_frame(i as u64 + 1);
            t.uploads.clear();
            t.path_tiles(&star, fill, Transform::translate(vec2(x, 20.0)), 2.0, [0.0, 0.0, 2000.0, 2000.0]);
            assert!(!t.paths.out.is_empty());
            assert_eq!(t.uploads.is_empty(), i > 0, "whole pixels apart: rasterized once");
        }
    }
}
