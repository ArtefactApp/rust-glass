//! Text layout. Text uses the interface font of the platform, or a family a
//! style names, shaped by cosmic-text. Layouts are cached, so laying out the
//! same text every frame is cheap.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use cosmic_text::{
    Align as CtAlign, Attrs, Buffer, CacheKey, CacheKeyFlags, Family, FontSystem, Metrics, Shaping,
    Style as CtStyle, SwashCache, SwashContent, Weight as CtWeight, Wrap, fontdb,
};

use crate::geometry::{Vec2, vec2};
use crate::icon::Icon;

mod paths;
pub(crate) use paths::{PathStyle, TileDraw};

pub(crate) const ATLAS_SIZE: u32 = 2048;
/// The glyph atlas grows to this size before it is ever cleared.
pub(crate) const MAX_ATLAS_SIZE: u32 = 4096;
pub(crate) const SPRITE_ATLAS_SIZE: u32 = 1024;

/// Font weight. A variable font is set at this weight on its `wght` axis;
/// a family of static faces uses the face closest to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Weight {
    /// 300.
    Light,
    /// 400.
    #[default]
    Regular,
    /// 500.
    Medium,
    /// 600.
    Semibold,
    /// 700.
    Bold,
    /// 800.
    ExtraBold,
    /// 900.
    Black,
    /// Any weight from 1 to 1000, such as 650.
    Custom(u16),
}

impl Weight {
    /// The weight as a number, 400 for regular.
    pub fn value(self) -> u16 {
        match self {
            Weight::Light => 300,
            Weight::Regular => 400,
            Weight::Medium => 500,
            Weight::Semibold => 600,
            Weight::Bold => 700,
            Weight::ExtraBold => 800,
            Weight::Black => 900,
            Weight::Custom(w) => w.clamp(1, 1000),
        }
    }
}

/// Horizontal alignment of wrapped lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TextAlign {
    /// Lines start at the left edge.
    #[default]
    Left,
    /// Lines are centered.
    Center,
    /// Lines end at the right edge.
    Right,
}

/// How text is set: size, weight, font and wrapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Font size in points.
    pub size: f32,
    /// Font weight.
    pub weight: Weight,
    /// Use the monospace font.
    pub mono: bool,
    /// A font family by name, such as `"Outfit"`, or `None` for the
    /// interface font ([`TextEngine::sans`]). Add the font first with
    /// [`TextEngine::add_font`]. It wins over [`TextStyle::mono`].
    pub family: Option<&'static str>,
    /// Italic: the family's italic face, or its upright face slanted when it
    /// has none.
    pub italic: bool,
    /// Wrap lines at this width in points. `None` keeps one line.
    pub wrap: Option<f32>,
    /// Alignment of wrapped lines.
    pub align: TextAlign,
    /// Keeps one line and cuts it with an ellipsis at this width in points.
    /// `None` keeps all of it. See [`TextStyle::truncate`].
    pub truncate: Option<f32>,
    /// Cuts wrapped text with an ellipsis after this many lines. It needs
    /// [`TextStyle::wrap`]. See [`TextStyle::max_lines`].
    pub max_lines: Option<u16>,
    /// Line height as a multiple of the font size. `None` keeps the default
    /// (1.28). See [`TextStyle::line_height`].
    pub line_height: Option<f32>,
}

impl TextStyle {
    /// Creates a regular, unwrapped style of `size` points.
    pub fn new(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Regular,
            mono: false,
            family: None,
            italic: false,
            wrap: None,
            align: TextAlign::Left,
            truncate: None,
            max_lines: None,
            line_height: None,
        }
    }
    /// Sets the weight.
    pub fn weight(mut self, weight: Weight) -> Self {
        self.weight = weight;
        self
    }
    /// Uses the monospace font.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
    /// Uses the font family `name`, added with [`TextEngine::add_font`] or
    /// installed on the system. Characters it lacks fall back to other fonts.
    pub fn family(mut self, name: &'static str) -> Self {
        self.family = Some(name);
        self
    }
    /// Sets the text in italic.
    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }
    /// Wraps lines at `width` points.
    pub fn wrap(mut self, width: f32) -> Self {
        self.wrap = Some(width);
        self
    }
    /// Sets the alignment of wrapped lines.
    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }
    /// Keeps the text on one line and cuts it with "…" where it would pass
    /// `max_width` points. Text that fits is left as it is. The layout is
    /// cached like any other, so pass the same width every frame.
    pub fn truncate(mut self, max_width: f32) -> Self {
        self.truncate = Some(max_width);
        self
    }
    /// Cuts wrapped text with "…" after `lines` lines. Set the width with
    /// [`TextStyle::wrap`].
    pub fn max_lines(mut self, lines: u16) -> Self {
        self.max_lines = Some(lines);
        self
    }
    /// Sets the line height as a multiple of the font size (default 1.28),
    /// for example 1.5 for roomy reading text.
    pub fn line_height(mut self, multiple: f32) -> Self {
        self.line_height = Some(multiple);
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    /// Pen position in points, relative to the layout origin. `y` is the baseline.
    pub pos: Vec2,
    font: fontdb::ID,
    glyph: u16,
    weight: CtWeight,
    flags: CacheKeyFlags,
}

#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub top: f32,
    pub height: f32,
    /// Byte range in the source text.
    pub start: usize,
    pub end: usize,
    /// (byte offset, x) for every cursor stop on the line, in order.
    pub stops: Vec<(usize, f32)>,
}

/// Text that has been shaped and laid out. Paint it with
/// [`Painter::text`](crate::Painter::text).
#[derive(Clone, Debug)]
pub struct TextLayout {
    /// Size of the laid out text in points.
    pub size: Vec2,
    /// Font size it was laid out at.
    pub font_size: f32,
    pub(crate) glyphs: Vec<Glyph>,
    pub(crate) lines: Vec<Line>,
}

impl TextLayout {
    /// Returns the caret before byte `index` as `(x, top, height)`.
    pub fn caret(&self, index: usize) -> (f32, f32, f32) {
        for (i, l) in self.lines.iter().enumerate() {
            let last = i + 1 == self.lines.len();
            if index <= l.end || last {
                let next_starts_here = !last && self.lines[i + 1].start == index && index == l.end;
                if next_starts_here {
                    continue;
                }
                let x = l.stops.iter().rev().find(|s| s.0 <= index).map_or(0.0, |s| s.1);
                return (x, l.top, l.height);
            }
        }
        (0.0, 0.0, self.font_size * 1.3)
    }

    /// Returns the byte index closest to `point`.
    pub fn hit(&self, point: Vec2) -> usize {
        let p = point;
        let Some(line) = self.lines.iter().find(|l| p.y < l.top + l.height).or(self.lines.last()) else {
            return 0;
        };
        let mut best = (f32::MAX, line.start);
        for &(i, x) in &line.stops {
            let d = (x - p.x).abs();
            if d < best.0 {
                best = (d, i);
            }
        }
        best.1
    }
}

/// Where a rasterized glyph lives in its atlas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AtlasEntry {
    pub uv: [f32; 4],
    pub offset: Vec2,
    pub size: Vec2,
    pub color: bool,
}

pub(crate) struct AtlasUpload {
    pub color: bool,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

struct Shelf {
    size: u32,
    x: u32,
    y: u32,
    row: u32,
    /// Nothing is placed at or below this row: paths are there.
    limit: u32,
}

impl Shelf {
    fn new(size: u32) -> Self {
        Self { size, x: 1, y: 1, row: 0, limit: size }
    }
    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if self.x + w + 1 > self.size {
            self.x = 1;
            self.y += self.row + 1;
            self.row = 0;
        }
        if self.y + h + 1 > self.size.min(self.limit) || w + 2 > self.size {
            return None;
        }
        let at = (self.x, self.y);
        self.x += w + 1;
        self.row = self.row.max(h);
        Some(at)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Glyph(CacheKey),
    Icon(Icon, u32),
    /// A glyph blurred by a radius in pixels, for a soft shadow.
    Blurred(CacheKey, u16),
}

/// Lays out text and keeps the fonts. Reach it through
/// [`Context::text`](crate::Context::text).
pub struct TextEngine {
    pub(crate) fonts: FontSystem,
    swash: SwashCache,
    buffer: Buffer,
    /// Layouts by key, with the frame and time they were last used.
    layouts: HashMap<u64, (Rc<TextLayout>, u64, f64)>,
    retention: f64,
    time: f64,
    atlas: HashMap<Key, Option<AtlasEntry>>,
    shelf: Shelf,
    sprite_shelf: Shelf,
    /// Room for paths at the bottom of the glyph atlas.
    path_shelf: paths::PathShelf,
    pub(crate) paths: paths::PathCache,
    pub(crate) uploads: Vec<AtlasUpload>,
    /// Family name of the interface font. Change it after
    /// [`TextEngine::add_font`] to use your own font.
    pub sans: String,
    /// Family name of the monospace font.
    pub mono: String,
    frame: u64,
    full: bool,
    ppp: f32,
    /// Width and height of the glyph atlas in pixels.
    pub(crate) atlas_size: u32,
    /// The atlases were emptied since the renderer last uploaded, so what it
    /// shows from the last frame is no longer valid.
    pub(crate) atlas_reset: bool,
    grown: bool,
    /// Times the glyph atlas was full and emptied.
    resets: u64,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    /// Loads the system fonts and picks the interface font of the platform.
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        // fontdb knows no font folders on Android.
        #[cfg(target_os = "android")]
        crate::android::load_fonts(&mut db);
        #[cfg(not(target_os = "android"))]
        db.load_system_fonts();
        let has =
            |db: &fontdb::Database, name: &str| db.faces().any(|f| f.families.iter().any(|x| x.0 == name));
        let pick =
            |db: &fontdb::Database, names: &[&str]| names.iter().find(|n| has(db, n)).map(|n| n.to_string());
        // The platform's own interface font, so text matches other native apps.
        let sans = pick(
            &db,
            &[
                #[cfg(target_os = "android")]
                "Roboto",
                "SF Pro Text",
                ".SF NS",
                "Inter",
                "Segoe UI Variable",
                "Segoe UI",
                "Cantarell",
                "Noto Sans",
                "DejaVu Sans",
                "Arial",
            ],
        )
        .unwrap_or_else(|| "sans-serif".into());
        let mono = pick(
            &db,
            &[
                "SF Mono",
                "Cascadia Mono",
                "Consolas",
                "JetBrains Mono",
                "Menlo",
                "DejaVu Sans Mono",
                "Roboto Mono",
                "Droid Sans Mono",
            ],
        )
        .unwrap_or_else(|| "monospace".into());
        let mut fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        let buffer = Buffer::new(&mut fonts, Metrics::new(16.0, 20.0));
        Self {
            fonts,
            swash: SwashCache::new(),
            buffer,
            layouts: HashMap::new(),
            atlas: HashMap::new(),
            shelf: Shelf::new(ATLAS_SIZE),
            sprite_shelf: Shelf::new(SPRITE_ATLAS_SIZE),
            path_shelf: paths::PathShelf::new(ATLAS_SIZE),
            paths: paths::PathCache::default(),
            uploads: Vec::new(),
            sans,
            mono,
            frame: 0,
            full: false,
            ppp: 1.0,
            retention: 30.0,
            time: 0.0,
            atlas_size: ATLAS_SIZE,
            atlas_reset: false,
            resets: 0,
            grown: false,
        }
    }

    /// Adds a font file. Its family becomes available by name.
    pub fn add_font(&mut self, bytes: Vec<u8>) {
        self.fonts.db_mut().load_font_data(bytes);
        self.layouts.clear();
    }

    /// Keeps layouts that are not drawn for at least `keep`. A layout is
    /// dropped only when both this time and 240 frames have passed since it
    /// was last used. The default is 30 seconds.
    pub fn set_retention(&mut self, keep: std::time::Duration) {
        self.retention = keep.as_secs_f64();
    }

    /// The glyph atlas: its width and height in pixels, the glyphs and icons
    /// in it, and how many times it was full and emptied.
    pub fn atlas_stats(&self) -> (u32, usize, u64) {
        (self.atlas_size, self.atlas.len(), self.resets)
    }

    /// Number of laid out texts in the cache.
    pub fn cached_layouts(&self) -> usize {
        self.layouts.len()
    }

    pub(crate) fn begin_frame(&mut self, ppp: f32, time: f64) {
        self.frame += 1;
        self.time = time;
        if ppp != self.ppp {
            self.ppp = ppp;
            self.layouts.clear();
            self.full = true;
        }
        // For testing: `RUST_GLASS_ATLAS_CHURN=1` empties the atlas on every
        // frame, which must not change a pixel.
        static CHURN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *CHURN.get_or_init(|| std::env::var_os("RUST_GLASS_ATLAS_CHURN").is_some_and(|v| v != "0")) {
            self.full = true;
        }
        if self.full {
            // Start over with an empty atlas; visible glyphs are rasterized again
            // during this frame.
            self.full = false;
            self.atlas.clear();
            self.shelf = Shelf::new(self.atlas_size);
            self.sprite_shelf = Shelf::new(SPRITE_ATLAS_SIZE);
            self.uploads.clear();
            self.atlas_reset = true;
            self.resets += 1;
            self.reset_paths();
        } else if self.paths.needs_reset() || self.path_shelf.used() > self.path_rows() / 2 {
            // Paths change room without the glyphs: what is drawn again of
            // them is rasterized again this frame.
            self.reset_paths();
            self.atlas_reset = true;
        }
        self.paths.begin_frame(self.frame);
        if self.frame.is_multiple_of(240) {
            let (f, now, keep) = (self.frame, self.time, self.retention);
            // A budget keeps text that changes all the time, such as a clock,
            // from filling memory while the time limit has not passed.
            let keep = if self.layouts.len() > 20_000 { 0.0 } else { keep };
            self.layouts.retain(|_, v| f - v.1 < 240 || now - v.2 < keep);
        }
    }

    /// Lays out `text` in `style`. Results are cached.
    pub fn layout(&mut self, text: &str, style: &TextStyle) -> Rc<TextLayout> {
        let st = style;
        let mut h = std::hash::DefaultHasher::new();
        text.hash(&mut h);
        st.size.to_bits().hash(&mut h);
        st.weight.hash(&mut h);
        st.mono.hash(&mut h);
        st.family.hash(&mut h);
        st.italic.hash(&mut h);
        st.wrap.map(f32::to_bits).hash(&mut h);
        st.align.hash(&mut h);
        st.truncate.map(f32::to_bits).hash(&mut h);
        st.max_lines.hash(&mut h);
        st.line_height.map(f32::to_bits).hash(&mut h);
        let key = h.finish();
        if let Some((l, used, at)) = self.layouts.get_mut(&key) {
            (*used, *at) = (self.frame, self.time);
            return l.clone();
        }
        let l = Rc::new(self.shape(text, st));
        self.layouts.insert(key, (l.clone(), self.frame, self.time));
        l
    }

    fn shape(&mut self, text: &str, st: &TextStyle) -> TextLayout {
        if let Some(max) = st.truncate {
            return self.shape_truncated(text, st, max);
        }
        let l = self.shape_text(text, st);
        match (st.wrap, st.max_lines) {
            (Some(_), Some(n)) if l.lines.len() > n.max(1) as usize => {
                self.shape_clamped(text, st, l, n.max(1) as usize)
            }
            _ => l,
        }
    }

    /// One line of `text`, cut with an ellipsis where it passes `max` points.
    fn shape_truncated(&mut self, text: &str, st: &TextStyle, max: f32) -> TextLayout {
        let flat = TextStyle { wrap: None, truncate: None, max_lines: None, ..*st };
        let full = self.shape_text(text, &flat);
        if full.size.x <= max && full.lines.len() <= 1 {
            return full;
        }
        let room = (max - self.shape_text("…", &flat).size.x).max(0.0);
        // The last place to cut that leaves room for the ellipsis.
        let cut = full.lines[0].stops.iter().rev().find(|s| s.1 <= room).map_or(0, |s| s.0);
        let head = text[..cut.min(text.len())].trim_end();
        self.shape_text(&format!("{head}…"), &flat)
    }

    /// `full`, wrapped text of more than `lines` lines, cut after `lines`
    /// with an ellipsis.
    fn shape_clamped(&mut self, text: &str, st: &TextStyle, full: TextLayout, lines: usize) -> TextLayout {
        let mut end = full.lines[lines - 1].end.min(text.len());
        let mut out = full;
        // The ellipsis may push the last word onto another line: take
        // characters back until it fits.
        for _ in 0..48 {
            let head = text[..end].trim_end();
            out = self.shape_text(&format!("{head}…"), st);
            if out.lines.len() <= lines || head.is_empty() {
                break;
            }
            end = head.char_indices().next_back().map_or(0, |(i, _)| i);
        }
        out
    }

    fn shape_text(&mut self, text: &str, st: &TextStyle) -> TextLayout {
        let ppp = self.ppp;
        let px = st.size * ppp;
        let line_h = (px * st.line_height.unwrap_or(1.28)).round();
        let family = match st.family {
            Some(name) => std::borrow::Cow::Borrowed(name),
            None if st.mono => std::borrow::Cow::Owned(self.mono.clone()),
            None => std::borrow::Cow::Owned(self.sans.clone()),
        };
        let style = if st.italic { CtStyle::Italic } else { CtStyle::Normal };
        let attrs =
            Attrs::new().family(Family::Name(&family)).weight(CtWeight(st.weight.value())).style(style);
        let align = match st.align {
            TextAlign::Left => None,
            TextAlign::Center => Some(CtAlign::Center),
            TextAlign::Right => Some(CtAlign::Right),
        };
        let b = &mut self.buffer;
        b.set_metrics(Metrics::new(px, line_h));
        b.set_wrap(if st.wrap.is_some() { Wrap::WordOrGlyph } else { Wrap::None });
        b.set_size(st.wrap.map(|w| w * ppp), None);
        b.set_text(text, &attrs, Shaping::Advanced, align);
        b.shape_until_scroll(&mut self.fonts, false);

        // Byte offset of each source line in the full text.
        let mut line_start = vec![0usize];
        for (i, c) in text.char_indices() {
            if c == '\n' {
                line_start.push(i + 1);
            }
        }
        let mut glyphs = Vec::new();
        let mut lines: Vec<Line> = Vec::new();
        let mut width = 0f32;
        let mut last_line = None;
        for run in b.layout_runs() {
            last_line = Some(run.line_i);
            let base = line_start.get(run.line_i).copied().unwrap_or(0);
            let mut stops: Vec<(usize, f32)> = Vec::with_capacity(run.glyphs.len() + 1);
            let (mut start, mut end) = (usize::MAX, 0);
            for g in run.glyphs {
                glyphs.push(Glyph {
                    pos: vec2(
                        (g.x + g.font_size * g.x_offset) / ppp,
                        (run.line_y + g.y - g.font_size * g.y_offset) / ppp,
                    ),
                    font: g.font_id,
                    glyph: g.glyph_id,
                    weight: g.font_weight,
                    flags: g.cache_key_flags,
                });
                stops.push((base + g.start, g.x / ppp));
                start = start.min(base + g.start);
                end = end.max(base + g.end);
            }
            let last_x = run.glyphs.last().map_or(0.0, |g| (g.x + g.w) / ppp);
            if start == usize::MAX {
                start = base;
                end = base;
            }
            stops.push((end, last_x));
            width = width.max(last_x - run.glyphs.first().map_or(0.0, |g| g.x / ppp).min(0.0));
            lines.push(Line { top: run.line_top / ppp, height: run.line_height / ppp, start, end, stops });
        }
        // cosmic-text lays out the empty line after a final newline itself;
        // add it only when it did not.
        if text.ends_with('\n') && last_line.is_none_or(|i| i + 1 < line_start.len()) {
            let top = lines.last().map_or(0.0, |l| l.top + l.height);
            lines.push(Line {
                top,
                height: line_h / ppp,
                start: text.len(),
                end: text.len(),
                stops: vec![(text.len(), 0.0)],
            });
        }
        if lines.is_empty() {
            lines.push(Line { top: 0.0, height: line_h / ppp, start: 0, end: 0, stops: vec![(0, 0.0)] });
        }
        if let (Some(w), true) = (st.wrap, st.align != TextAlign::Left) {
            width = w;
        }
        let height = lines.last().map_or(line_h / ppp, |l| l.top + l.height);
        TextLayout { size: vec2(width, height), font_size: st.size, glyphs, lines }
    }

    /// Rasterize (or fetch) a glyph drawn at pixel position `pos`. Returns the
    /// entry plus the integer pixel origin.
    pub(crate) fn glyph(&mut self, g: &Glyph, px: f32, pos: Vec2) -> Option<(AtlasEntry, Vec2)> {
        let (key, x, y) = CacheKey::new(g.font, g.glyph, px, (pos.x, pos.y), g.weight, g.flags);
        let k = Key::Glyph(key);
        let origin = vec2(x as f32, y as f32);
        if let Some(e) = self.atlas.get(&k) {
            return e.map(|e| (e, origin));
        }
        let entry = self.swash.get_image_uncached(&mut self.fonts, key).and_then(|img| {
            let p = img.placement;
            if p.width == 0 || p.height == 0 {
                return None;
            }
            let color = matches!(img.content, SwashContent::Color);
            let data = match img.content {
                SwashContent::SubpixelMask => img.data.as_chunks::<4>().0.iter().map(|c| c[1]).collect(),
                _ => img.data,
            };
            self.insert(color, p.width, p.height, data, vec2(p.left as f32, -p.top as f32))
        });
        self.atlas.insert(k, entry);
        entry.map(|e| (e, origin))
    }

    /// A glyph at `px`, blurred by `blur` pixels (a Gaussian of that
    /// standard deviation), for a soft text shadow. Taken at whole pixels:
    /// a blur hides where in a pixel it started. Cached like a glyph.
    pub(crate) fn blurred_glyph(
        &mut self,
        g: &Glyph,
        px: f32,
        pos: Vec2,
        blur: f32,
    ) -> Option<(AtlasEntry, Vec2)> {
        let pos = vec2(pos.x.round(), pos.y.round());
        let (key, x, y) = CacheKey::new(g.font, g.glyph, px, (pos.x, pos.y), g.weight, g.flags);
        let sigma = (blur * 4.0).round().clamp(1.0, 4000.0) as u16;
        let k = Key::Blurred(key, sigma);
        let origin = vec2(x as f32, y as f32);
        if let Some(e) = self.atlas.get(&k) {
            return e.map(|e| (e, origin));
        }
        let entry = self.swash.get_image_uncached(&mut self.fonts, key).and_then(|img| {
            let p = img.placement;
            if p.width == 0 || p.height == 0 || matches!(img.content, SwashContent::Color) {
                return None;
            }
            let mask: Vec<u8> = match img.content {
                SwashContent::SubpixelMask => img.data.as_chunks::<4>().0.iter().map(|c| c[1]).collect(),
                _ => img.data,
            };
            let (data, w, h, pad) = blur_mask(&mask, p.width, p.height, sigma as f32 / 4.0);
            let offset = vec2(p.left as f32 - pad as f32, -p.top as f32 - pad as f32);
            self.insert(false, w, h, data, offset)
        });
        self.atlas.insert(k, entry);
        entry.map(|e| (e, origin))
    }

    /// Icon rasterized at `px` by `px` pixels.
    pub(crate) fn icon(&mut self, icon: Icon, px: u32) -> Option<AtlasEntry> {
        let k = Key::Icon(icon, px);
        if let Some(e) = self.atlas.get(&k) {
            return *e;
        }
        let (data, w, h) = icon.rasterize(px);
        let entry = self.insert(false, w, h, data, Vec2::ZERO);
        self.atlas.insert(k, entry);
        entry
    }

    fn insert(&mut self, color: bool, w: u32, h: u32, data: Vec<u8>, offset: Vec2) -> Option<AtlasEntry> {
        self.shelf.limit = self.path_shelf.top;
        let mut place = if color { self.sprite_shelf.allocate(w, h) } else { self.shelf.allocate(w, h) };
        if place.is_none() && !color && self.atlas_size < MAX_ATLAS_SIZE {
            self.grow_atlas();
            place = self.shelf.allocate(w, h);
        }
        let size = if color { SPRITE_ATLAS_SIZE } else { self.atlas_size } as f32;
        let Some((x, y)) = place else {
            self.full = true;
            return None;
        };
        self.uploads.push(AtlasUpload { color, x, y, w, h, data });
        Some(AtlasEntry {
            uv: [x as f32 / size, y as f32 / size, (x + w) as f32 / size, (y + h) as f32 / size],
            offset,
            size: vec2(w as f32, h as f32),
            color,
        })
    }

    /// Doubles the glyph atlas instead of emptying it. Glyphs keep their
    /// pixels in the top left quarter; the renderer copies them over.
    fn grow_atlas(&mut self) {
        self.grown = true;
        self.atlas_size *= 2;
        self.shelf.size = self.atlas_size;
        for e in self.atlas.values_mut().flatten() {
            if !e.color {
                e.uv = e.uv.map(|v| v * 0.5);
            }
        }
        // Paths start over at the bottom of the larger atlas.
        self.reset_paths();
        self.shelf.limit = self.path_shelf.top;
    }

    /// The atlas grew during this frame.
    pub(crate) fn take_grown(&mut self) -> bool {
        std::mem::take(&mut self.grown)
    }

    /// The atlas overflowed during this frame; it is rebuilt on the next one.
    pub(crate) fn needs_rebuild(&self) -> bool {
        self.full
    }

    /// Paths want another frame: one was drawn while it scaled and is drawn
    /// sharp in the next, or some did not fit and get room in the next.
    pub(crate) fn paths_want_frame(&self) -> bool {
        self.paths.moving || self.paths.full
    }
}

/// Blurs a coverage mask `w` by `h` with a Gaussian of deviation `sigma`
/// pixels, made of three box blurs, on a border wide enough for the blur.
/// Returns the pixels, their size and the border added on each side.
fn blur_mask(mask: &[u8], w: u32, h: u32, sigma: f32) -> (Vec<u8>, u32, u32, u32) {
    // Three boxes of this width have the deviation asked for.
    let r = (((12.0 * sigma * sigma / 3.0 + 1.0).sqrt() - 1.0) * 0.5).round().max(1.0) as usize;
    let pad = (3 * r + 1) as u32;
    let (bw, bh) = (w + 2 * pad, h + 2 * pad);
    let (bw_, bh_) = (bw as usize, bh as usize);
    let mut a = vec![0.0f32; bw_ * bh_];
    for y in 0..h as usize {
        for x in 0..w as usize {
            a[(y + pad as usize) * bw_ + x + pad as usize] = mask[y * w as usize + x] as f32;
        }
    }
    let mut b = vec![0.0f32; a.len()];
    let norm = 1.0 / (2 * r + 1) as f32;
    // One running box along a line of `n` values `step` apart.
    let run = |src: &[f32], dst: &mut [f32], start: usize, step: usize, n: usize| {
        let mut sum = 0.0;
        for i in 0..=r.min(n - 1) {
            sum += src[start + i * step];
        }
        for i in 0..n {
            dst[start + i * step] = sum * norm;
            if i + r + 1 < n {
                sum += src[start + (i + r + 1) * step];
            }
            if i >= r {
                sum -= src[start + (i - r) * step];
            }
        }
    };
    for _ in 0..3 {
        for y in 0..bh_ {
            run(&a, &mut b, y * bw_, 1, bw_);
        }
        for x in 0..bw_ {
            run(&b, &mut a, x, bw_, bh_);
        }
    }
    let data = a.iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect();
    (data, bw, bh, pad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blurred_mask_keeps_its_ink_and_spreads_it() {
        let mut mask = vec![0u8; 9 * 9];
        for y in 3..6 {
            for x in 3..6 {
                mask[y * 9 + x] = 255;
            }
        }
        let (out, w, h, pad) = blur_mask(&mask, 9, 9, 3.0);
        assert_eq!((w, h), (9 + 2 * pad, 9 + 2 * pad));
        let sum = |v: &[u8]| v.iter().map(|&a| a as f32).sum::<f32>();
        // The ink is spread, not lost: rounding keeps it within a few percent.
        assert!((sum(&out) - sum(&mask)).abs() < sum(&mask) * 0.05);
        // The middle is no longer solid, and the border has room for the tail.
        let c = (h / 2 * w + w / 2) as usize;
        assert!(out[c] < 255 && out[c] > 0);
        assert_eq!(out[0], 0);
    }

    #[test]
    fn a_text_shadow_is_one_quad_a_glyph() {
        let mut engine = TextEngine::new();
        let layout = engine.layout("Files", &TextStyle::new(34.0));
        let blurred = layout
            .glyphs
            .iter()
            .filter_map(|g| engine.blurred_glyph(g, 34.0 * 3.5 / 2.0, vec2(10.0, 40.0), 6.0))
            .count();
        assert_eq!(blurred, layout.glyphs.len());
        let before = engine.atlas.len();
        for g in &layout.glyphs {
            engine.blurred_glyph(g, 34.0 * 3.5 / 2.0, vec2(10.0, 40.0), 6.0);
        }
        assert_eq!(engine.atlas.len(), before, "blurred glyphs are cached");
    }

    #[test]
    fn caret_and_hit_agree() {
        let mut t = TextEngine::new();
        let l = t.layout("Hello glass", &TextStyle::new(16.0));
        for i in 0..=11 {
            let (x, top, h) = l.caret(i);
            assert_eq!(l.hit(vec2(x, top + h * 0.5)), i);
        }
    }

    #[test]
    fn multi_line_offsets() {
        let mut t = TextEngine::new();
        let l = t.layout("ab\ncd", &TextStyle::new(16.0));
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.caret(3).1, l.lines[1].top);
        assert_eq!(l.hit(vec2(0.0, l.lines[1].top + 1.0)), 3);
    }

    #[test]
    fn caret_after_a_final_newline_sits_on_the_next_line() {
        let mut t = TextEngine::new();
        let l = t.layout("ab\n", &TextStyle::new(16.0));
        assert_eq!(l.lines.len(), 2);
        let typed = t.layout("ab\nc", &TextStyle::new(16.0));
        assert_eq!(l.caret(3).1, typed.caret(3).1);
        assert_eq!(l.size.y, typed.size.y);
    }

    #[test]
    fn truncate_cuts_with_an_ellipsis_and_leaves_short_text_alone() {
        let mut t = TextEngine::new();
        let long = "A very long title that cannot possibly fit";
        let plain = t.layout(long, &TextStyle::new(14.0));
        let cut = t.layout(long, &TextStyle::new(14.0).truncate(90.0));
        assert!(plain.size.x > 150.0, "{}", plain.size.x);
        assert!(cut.size.x <= 90.5 && cut.size.x > 60.0, "cut to {}", cut.size.x);
        assert_eq!(cut.lines.len(), 1);
        assert!(cut.glyphs.len() < plain.glyphs.len());
        // The same request is the same layout.
        let again = t.layout(long, &TextStyle::new(14.0).truncate(90.0));
        assert!(Rc::ptr_eq(&cut, &again));
        // Text that fits keeps all its glyphs.
        let fits = t.layout("Short", &TextStyle::new(14.0).truncate(90.0));
        assert_eq!(fits.glyphs.len(), t.layout("Short", &TextStyle::new(14.0)).glyphs.len());
        // A box too small for anything shows the ellipsis alone.
        let none = t.layout(long, &TextStyle::new(14.0).truncate(2.0));
        assert_eq!(none.glyphs.len(), 1);
    }

    #[test]
    fn max_lines_keeps_wrapped_text_to_its_lines() {
        let mut t = TextEngine::new();
        let long = "Saved to the library, together with every photo that was taken on the trip to the coast";
        let wrapped = t.layout(long, &TextStyle::new(14.0).wrap(140.0));
        assert!(wrapped.lines.len() > 2, "{}", wrapped.lines.len());
        let cut = t.layout(long, &TextStyle::new(14.0).wrap(140.0).max_lines(2));
        assert_eq!(cut.lines.len(), 2);
        assert!(cut.size.x <= 140.5);
    }

    #[test]
    fn weights_have_their_numbers() {
        assert_eq!(Weight::Light.value(), 300);
        assert_eq!(Weight::default().value(), 400);
        assert_eq!(Weight::ExtraBold.value(), 800);
        assert_eq!(Weight::Black.value(), 900);
        assert_eq!(Weight::Custom(650).value(), 650);
        assert_eq!(Weight::Custom(0).value(), 1);
        assert_eq!(Weight::Custom(5000).value(), 1000);
    }

    #[test]
    fn a_family_by_name_sets_text_in_that_font() {
        let mut t = TextEngine::new();
        let text = "Family 0123";
        // Naming the interface font is the same as naming none.
        let sans: &'static str = Box::leak(t.sans.clone().into_boxed_str());
        let plain = t.layout(text, &TextStyle::new(16.0));
        let named = t.layout(text, &TextStyle::new(16.0).family(sans));
        assert!(!Rc::ptr_eq(&plain, &named), "the family is part of the cache key");
        let x = |l: &TextLayout| l.glyphs.iter().map(|g| (g.pos.x, g.glyph)).collect::<Vec<_>>();
        assert_eq!(x(&plain), x(&named));
        // Another family is another font, as `mono` is.
        let mono: &'static str = Box::leak(t.mono.clone().into_boxed_str());
        let by_name = t.layout(text, &TextStyle::new(16.0).family(mono));
        let by_flag = t.layout(text, &TextStyle::new(16.0).mono());
        assert_eq!(x(&by_name), x(&by_flag));
        if t.mono != t.sans {
            assert_ne!(by_name.glyphs[0].font, plain.glyphs[0].font);
        }
        // The family wins over `mono`.
        let both = t.layout(text, &TextStyle::new(16.0).mono().family(sans));
        assert_eq!(x(&both), x(&plain));
    }

    #[test]
    fn italic_is_its_own_layout_and_slants_an_upright_face() {
        let mut t = TextEngine::new();
        let plain = t.layout("Slant", &TextStyle::new(16.0));
        let italic = t.layout("Slant", &TextStyle::new(16.0).italic());
        assert!(!Rc::ptr_eq(&plain, &italic));
        // An italic face of its own, or the upright one drawn slanted.
        let own_face = italic.glyphs[0].font != plain.glyphs[0].font;
        let slanted = italic.glyphs[0].flags.contains(CacheKeyFlags::FAKE_ITALIC);
        assert!(own_face || slanted);
    }

    #[test]
    fn custom_weights_are_cached_apart() {
        let mut t = TextEngine::new();
        let a = t.layout("weight", &TextStyle::new(16.0).weight(Weight::Custom(650)));
        let b = t.layout("weight", &TextStyle::new(16.0).weight(Weight::Custom(650)));
        let c = t.layout("weight", &TextStyle::new(16.0).weight(Weight::Bold));
        assert!(Rc::ptr_eq(&a, &b));
        assert!(!Rc::ptr_eq(&a, &c));
        assert_eq!(a.glyphs[0].weight, CtWeight(650));
    }

    #[test]
    fn layout_is_cached() {
        let mut t = TextEngine::new();
        let a = t.layout("same", &TextStyle::new(14.0));
        let b = t.layout("same", &TextStyle::new(14.0));
        assert!(Rc::ptr_eq(&a, &b));
    }
}
