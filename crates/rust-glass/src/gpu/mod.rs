//! wgpu renderer.
//!
//! A frame is split into passes. Before each pass that contains glass, the
//! region behind that glass is drawn from the scene into a backdrop and
//! blurred into a mip chain, which the glass samples. Glass can therefore refract everything below
//! it, including other glass. Commands that do not overlap are free to move to
//! an earlier pass, so a window full of controls needs only a few.
//!
//! The scene texture keeps the last frame. Each frame is compared with the
//! last one on a grid of tiles, and only the part that changed is drawn
//! again, grown to cover every glass element that sees it. A frame where only
//! a small meter moves redraws the meter. Set `RUST_GLASS_FULL_REDRAW=1` to
//! draw every frame in full.

#[cfg(target_vendor = "apple")]
mod metal;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bytemuck::{Pod, Zeroable};

use crate::paint::{Cmd, DrawData, GENIE, GShapeInst, GlassInst, ImageId, LAYER, LAYER_IMAGE, MaskInst, ShapeInst};
use crate::text::{ATLAS_SIZE, SPRITE_ATLAS_SIZE, TextEngine};

const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;
/// Format of the texture of a cached layer: premultiplied, with alpha.
const LAYER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Owner of a backdrop that no canvas has drawn into yet.
const NO_OWNER: u32 = u32::MAX;
const MIPS: u32 = 6;
const PAD: u32 = 32;
const MAX_PROBES: u64 = 512;
const INFO_STRIDE: u64 = 256;
const MAX_PASSES: u64 = 64;
/// Render passes of a frame timed one by one, at most.
const TIMED_PASSES: usize = 40;
/// Passes with glass whose backdrops are made with the targets: a screen of
/// glass with labels on it, and menus or sheets over that, needs three.
const READY_LEVELS: usize = 3;
/// Passes with glass whose backdrops are made while the window is idle,
/// one at a time: a menu over a screen needs five, and the first menu made
/// its own in the middle of opening.
const WARM_LEVELS: usize = 5;
/// Format of the half resolution target. It needs a real alpha channel.
const HALF_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Glass blurred by at least this many pixels has a smooth inside, drawn at
/// half resolution.
const HALF_BLUR: f32 = 6.0;
/// The inside must be at least this large in pixels on both axes.
const HALF_MIN: f32 = 64.0;
/// The least blur, in pixels, at which still glass may show a backdrop one
/// frame old while what is behind it moves: too soft for the lag to show.
const HOLD_BLUR: f32 = 12.0;
/// Shape kind of the inside of glass drawn at half resolution.
const HALF_SHAPE: u32 = 6;

/// Device and queue, shared by all windows.
pub struct Gpu {
    // Kept for as long as the device and its surfaces live.
    #[allow(dead_code)]
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

/// Where the compiled pipelines are kept between runs, see
/// [`set_pipeline_cache_dir`].
static PIPELINE_CACHE_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Keeps the GPU's compiled shaders in `dir`, so the next start does not
/// compile them again. Android's drivers leave this to the app: without it a
/// first start, or one after the app's cache was cleared, compiles every
/// pipeline before the first frame. Only Vulkan keeps one. Set it before the
/// window opens; the Android host sets it to the app's files.
pub fn set_pipeline_cache_dir(dir: std::path::PathBuf) {
    let _ = PIPELINE_CACHE_DIR.set(dir);
}

/// The pipeline cache of `gpu`, with what an earlier run kept, and the file
/// it is kept in.
fn open_pipeline_cache(gpu: &Gpu) -> Option<(wgpu::PipelineCache, std::path::PathBuf, usize)> {
    if !gpu.device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return None;
    }
    let dir = PIPELINE_CACHE_DIR
        .get()
        .cloned()
        .or_else(|| std::env::var_os("RUST_GLASS_PIPELINE_CACHE").map(std::path::PathBuf::from))?;
    let key = wgpu::util::pipeline_cache_key(&gpu.adapter.get_info())?;
    let file = dir.join(key);
    let data = std::fs::read(&file).ok();
    let len = data.as_ref().map_or(0, Vec::len);
    // SAFETY: the data is what `get_data` returned in an earlier run, for an
    // adapter with the same key; with `fallback` a stale or damaged file only
    // starts an empty cache.
    let cache = unsafe {
        gpu.device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
            label: Some("rust-glass"),
            data: data.as_deref(),
            fallback: true,
        })
    };
    Some((cache, file, len))
}

/// Writes what `cache` holds to `file` when it grew, off the drawing thread.
fn save_pipeline_cache(cache: &wgpu::PipelineCache, file: std::path::PathBuf, had: usize) {
    let Some(data) = cache.get_data() else { return };
    if data.len() == had {
        return;
    }
    std::thread::spawn(move || {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let temp = file.with_extension("temp");
        if std::fs::write(&temp, &data).and_then(|_| std::fs::rename(&temp, &file)).is_err() {
            log::warn!("could not keep the pipeline cache in {}", file.display());
        }
    });
}

impl Gpu {
    /// Backends tried first. Android prefers Vulkan; see [`Self::FALLBACK`].
    pub const BACKENDS: wgpu::Backends =
        if cfg!(target_os = "android") { wgpu::Backends::VULKAN } else { wgpu::Backends::PRIMARY };
    /// Backends tried when none of [`Self::BACKENDS`] has an adapter.
    pub const FALLBACK: wgpu::Backends =
        if cfg!(target_os = "android") { wgpu::Backends::GL } else { wgpu::Backends::empty() };

    pub fn instance() -> wgpu::Instance {
        Self::instance_with(Self::BACKENDS)
    }

    pub fn instance_with(backends: wgpu::Backends) -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        if cfg!(not(debug_assertions)) {
            desc.flags = wgpu::InstanceFlags::empty();
        }
        wgpu::Instance::new(desc.with_env())
    }

    pub fn new(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        low_power: bool,
    ) -> Result<Self, String> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: if low_power {
                wgpu::PowerPreference::LowPower
            } else {
                wgpu::PowerPreference::HighPerformance
            },
            compatible_surface: surface,
            ..Default::default()
        }))
        .map_err(|e| format!("no graphics adapter: {e}"))?;
        let features =
            adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::PIPELINE_CACHE);
        let adapter_limits = adapter.limits();
        let required_limits = if cfg!(target_os = "android") {
            // GLES devices do not all meet WebGPU's defaults for buffer
            // counts. The renderer fits within downlevel defaults; keep the
            // adapter's full texture dimensions for high-density displays.
            wgpu::Limits::downlevel_defaults().using_resolution(adapter_limits)
        } else {
            wgpu::Limits::default().using_resolution(adapter_limits)
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rust-glass"),
            required_features: features,
            required_limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|e| format!("no graphics device: {e}"))?;
        Ok(Self { instance, adapter, device, queue })
    }

    pub fn describe(&self) -> String {
        let i = self.adapter.get_info();
        format!("{} ({:?})", i.name, i.backend)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    size: [f32; 2],
    tex_size: [f32; 2],
    light: [f32; 2],
    time: f32,
    ppp: f32,
    /// The quality step: 0 full, 1 reduced, 2 low.
    quality: f32,
    pad: [f32; 3],
}

/// How far the renderer may simplify glass to keep up with the display.
///
/// Set it with [`Context::quality`](crate::Context::quality). The step in
/// effect is in [`FrameStats::quality`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Quality {
    /// Full quality, a step lower while large frames take longer than
    /// [`Quality::AUTO_BUDGET_MS`] on the GPU, and back up once there is room
    /// again. The default for windows. It needs a GPU that can time frames;
    /// elsewhere it stays at full quality.
    #[default]
    Auto,
    /// Always full quality. [`Headless`](crate::headless::Headless) starts
    /// with it, so renders are the same on every machine.
    Full,
    /// Glass casts no shadow, so it covers only its own body. This saves the
    /// most: glass costs by the pixels it covers.
    Reduced,
    /// The least work: no shadow, no rainbow edges, no light spilled onto
    /// edges, and blur read with plain filtering.
    Low,
}

impl Quality {
    /// GPU time per frame above which [`Quality::Auto`] steps down.
    pub const AUTO_BUDGET_MS: f32 = 14.0;

    fn step(self) -> u32 {
        match self {
            Quality::Auto | Quality::Full => 0,
            Quality::Reduced => 1,
            Quality::Low => 2,
        }
    }

    fn from_step(step: u32) -> Self {
        match step {
            0 => Quality::Full,
            1 => Quality::Reduced,
            _ => Quality::Low,
        }
    }
}

/// Frames in a row over the budget before [`Quality::Auto`] steps down.
const AUTO_OVER: u32 = 3;
/// Frames in a row with room to spare before it steps back up.
const AUTO_UNDER: u32 = 120;

/// The automatic quality step: follows the GPU time of frames that redraw a
/// large part of the window.
#[derive(Default)]
struct AutoQuality {
    step: u32,
    over: u32,
    under: u32,
}

impl AutoQuality {
    /// Takes the time of one frame. Returns true when the step changed.
    fn feed(&mut self, ms: f32) -> bool {
        let budget = Quality::AUTO_BUDGET_MS;
        if ms > budget {
            self.under = 0;
            self.over += 1;
            if self.over >= AUTO_OVER && self.step < 2 {
                self.step += 1;
                self.over = 0;
                return true;
            }
        } else if ms * 1.8 < budget {
            // A step up costs more than this frame did; only with room to spare.
            self.over = 0;
            self.under += 1;
            if self.under >= AUTO_UNDER && self.step > 0 {
                self.step -= 1;
                self.under = 0;
                return true;
            }
        } else {
            self.over = 0;
            self.under = 0;
        }
        false
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StatInfo {
    tex_size: [f32; 2],
    size: [f32; 2],
    first: u32,
    pad: [u32; 3],
}

#[derive(Clone, Copy, Debug)]
struct Px {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Px {
    const NONE: Px = Px { x0: 1e9, y0: 1e9, x1: -1e9, y1: -1e9 };
    fn new(a: [f32; 4]) -> Self {
        Self { x0: a[0], y0: a[1], x1: a[2], y1: a[3] }
    }
    fn union(&self, o: &Px) -> Px {
        Px { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    fn intersect(&self, o: &Px) -> Px {
        Px { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }
    fn grow(&self, v: f32) -> Px {
        Px { x0: self.x0 - v, y0: self.y0 - v, x1: self.x1 + v, y1: self.y1 + v }
    }
    fn empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    fn intersects(&self, o: &Px) -> bool {
        !self.intersect(o).empty()
    }
    fn area(&self) -> f32 {
        if self.empty() { 0.0 } else { (self.x1 - self.x0) * (self.y1 - self.y0) }
    }
    /// Grown outwards to multiples of `step`.
    fn align(&self, step: f32) -> Px {
        Px {
            x0: (self.x0 / step).floor() * step,
            y0: (self.y0 / step).floor() * step,
            x1: (self.x1 / step).ceil() * step,
            y1: (self.y1 / step).ceil() * step,
        }
    }
}

/// A rectangle of the scene captured for glass to read, and the first level
/// of the blur chain its glass reads. A capture that starts at level 1 skips
/// the full size copy: its first level is filtered from the scene directly.
#[derive(Clone, Copy, Debug)]
struct Capture {
    rect: Px,
    first: u32,
    /// The last level of the blur chain its glass reads.
    lod: u32,
}

/// Adds `c` to a list of captures, merged with the ones it touches. Glass far
/// apart gets separate captures, so two small controls in opposite corners do
/// not copy the whole window between them.
fn add_capture(list: &mut Vec<Capture>, c: Capture) {
    let mut c = c;
    while let Some(i) = list.iter().position(|o| o.rect.grow(PAD as f32).intersects(&c.rect)) {
        let o = list.swap_remove(i);
        c = Capture { rect: c.rect.union(&o.rect), first: c.first.min(o.first), lod: c.lod.max(o.lod) };
    }
    list.push(c);
}

/// The first level of the blur chain a glass element reads: 1 for glass
/// blurred by enough that the shader never reads the sharp backdrop, and 0
/// for clear glass. `probe` is the rectangle its backdrop is measured in, if
/// it is measured.
fn first_level(g: &GlassInst, probe: Option<[f32; 4]>) -> u32 {
    // A distortion wave reads the sharp screen where it does not blur.
    if g.shape_count == 0 {
        return 0;
    }
    // Every lookup of the shader blurs by at least 0.45 of the radius, at the
    // rim, and only a blur under 4 / 3 pixels reads the sharp level.
    if g.blur * 0.45 < 1.5 {
        return 0;
    }
    // The measurement reads the sharp level for rectangles under 16 pixels.
    match probe {
        Some(r) if (r[2] - r[0]).max(r[3] - r[1]) < 16.0 => 0,
        _ => 1,
    }
}

/// The mip level a glass element reads its blur from, and how far around its
/// body it reads the backdrop.
fn glass_reach(g: &GlassInst, b: &Px, probe: bool, ppp: f32) -> (u32, f32) {
    // A distortion wave covers the screen and blurs up to the last level.
    if g.shape_count == 0 {
        return (MIPS - 1, 0.0);
    }
    let half = (b.x1 - b.x0).min(b.y1 - b.y0) * 0.5;
    // How far the lens moves a sample away from the pixel: the outward bend,
    // the inner bend where its side flips, and the pinch, all spread by the
    // rainbow of dispersion.
    let bend = (g.outer_amount + g.inner_amount + 1.6 * g.pinch) * (1.0 + g.dispersion.abs());
    let mut r = g.blur;
    // Where the lens squeezes the backdrop the shader blurs by up to 6 pixels.
    if bend > 0.0 {
        r = r.max(6.0);
    }
    if g.light_spill > 0.0 {
        r = r.max(14.0 * ppp);
    }
    if g.shadow > 0.0 && g.shadow_tint > 0.0 {
        r = r.max((half * 1.6).max(10.0 * ppp));
    }
    if g.dark_edge > 0.0 {
        r = r.max((half * 0.85).max(6.0 * ppp));
    }
    let mut lod = (1.0 + r * 0.75).log2().ceil();
    if probe {
        lod = lod.max(((b.x1 - b.x0).max(b.y1 - b.y0) / 8.0).log2().ceil().min(4.0));
    }
    let lod = lod.clamp(0.0, (MIPS - 1) as f32) as u32;
    // Four texels of the blur level: the blur chain reads a little past the
    // edge of a capture, and glass must not see what lies beyond it.
    let reach = 4.0 * (1u32 << lod) as f32 + g.inner_height * 0.8 + bend + 6.0 * ppp;
    (lod, reach)
}

/// The inside of a glass element that can be drawn at half resolution, in
/// whole pixels: the part of its body where nothing changes faster than the
/// blur. The lens, rim, edge band and dark line all live in the margin left
/// around it.
fn interior(data: &DrawData, g: &GlassInst, ppp: f32) -> Option<Px> {
    // pad[0] set: the glass asked to be drawn at full resolution throughout.
    if g.shape_count != 1 || g.blur < HALF_BLUR || g.opacity <= 0.0 || g.pad[0] > 0.5 {
        return None;
    }
    let s = data.gshapes.get(g.shape_start as usize)?;
    let curve = g.inner_height.max(g.outer_height).max(g.pinch_width).max(2.0 * ppp);
    let inset = curve + 8.0 * g.rim_width.max(0.9) + 4.0 * ppp + 0.3 * s.radius[0].max(s.radius[1]);
    let r = Px {
        x0: (s.center[0] - s.half[0] + inset).ceil(),
        y0: (s.center[1] - s.half[1] + inset).ceil(),
        x1: (s.center[0] + s.half[0] - inset).floor(),
        y1: (s.center[1] + s.half[1] - inset).floor(),
    };
    (r.x1 - r.x0 >= HALF_MIN && r.y1 - r.y0 >= HALF_MIN).then_some(r)
}

/// The body of a glass element: the union of its shapes.
fn glass_body(data: &DrawData, g: &GlassInst) -> Px {
    // A distortion wave has no shapes: it covers its bounds.
    if g.shape_count == 0 {
        return Px::new(g.bounds);
    }
    let mut body = Px::NONE;
    for s in &data.gshapes[g.shape_start as usize..(g.shape_start + g.shape_count) as usize] {
        body = body.union(&Px {
            x0: s.center[0] - s.half[0],
            y0: s.center[1] - s.half[1],
            x1: s.center[0] + s.half[0],
            y1: s.center[1] + s.half[1],
        });
    }
    body
}

/// Where a shape can draw, before its clip.
fn shape_extent(s: &ShapeInst) -> Px {
    let e = s.soft * 2.5 + s.stroke + 1.0;
    Px {
        x0: s.rect[0].min(s.rect[2]) - e,
        y0: s.rect[1].min(s.rect[3]) - e,
        x1: s.rect[0].max(s.rect[2]) + e,
        y1: s.rect[1].max(s.rect[3]) + e,
    }
}

/// Where a shape replaces what is under it, pixel for pixel: the inside of
/// a solid fill (alpha exactly 1, no mask, no stroke or softness), away from
/// its corners and its antialiased edge, within its clip.
fn opaque_inside(s: &ShapeInst) -> Option<Px> {
    if s.kind != 0 || s.mask != 0 || s.stroke != 0.0 || s.soft != 0.0 || s.color[3] != 1.0 || s.color2[3] != 1.0 {
        return None;
    }
    let inset = s.radius[0].max(s.radius[1]).max(0.0) + 1.0;
    let r = Px {
        x0: s.rect[0].min(s.rect[2]) + inset,
        y0: s.rect[1].min(s.rect[3]) + inset,
        x1: s.rect[0].max(s.rect[2]) - inset,
        y1: s.rect[1].max(s.rect[3]) - inset,
    }
    .intersect(&Px::new(s.clip));
    (!r.empty()).then_some(r)
}

/// FNV-1a over 32 bit words.
fn hash_bytes(h: u64, bytes: &[u8]) -> u64 {
    let mut h = h;
    for w in bytes.chunks(4) {
        let mut v = [0u8; 4];
        v[..w.len()].copy_from_slice(w);
        h = (h ^ u32::from_le_bytes(v) as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

const DAMAGE_TILE: f32 = 32.0;

/// `RUST_GLASS_PASSES=1`: each canvas's passes, captures and the reason each
/// glass reads its backdrop again go to stderr, to see where a frame's work goes.
fn pass_log_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RUST_GLASS_PASSES").is_some_and(|v| v != "0"))
}

/// `RUST_GLASS_NO_HINT=1`: glass captures only what it reads now, to compare
/// with captures over the whole way a menu travels.
fn hints_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var_os("RUST_GLASS_NO_HINT").is_some_and(|v| v != "0"))
}

/// Still glass may keep a backdrop one frame old ([`HOLD_BLUR`]): on Android,
/// and elsewhere with `RUST_GLASS_HOLD=1`, to measure the phone's frames.
fn hold_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(target_os = "android") || std::env::var_os("RUST_GLASS_HOLD").is_some_and(|v| v != "0")
    })
}

/// Finds the part of the window that changed since the last frame, and the
/// glass that has to read its backdrop again.
///
/// Every tile of the window keeps a hash of what is drawn on it, in the order
/// of the passes. A glass element sees only the passes before its own, so
/// its input is the hash of the tiles it reads at that point. Glass whose
/// input and look are the same as in the last frame keeps the backdrop it
/// captured then, even when it is drawn again because something next to it
/// changed.
#[derive(Default)]
struct Damage {
    w: usize,
    h: usize,
    tiles: Vec<u64>,
    prev: Vec<u64>,
    masks: Vec<u64>,
    globals: u64,
    /// The scene texture holds the whole last frame, and the backdrops of
    /// the passes hold what their glass read.
    valid: bool,
    /// Per glass in plan order: its look, its input and its pass.
    inputs: Vec<(u64, u64, u32)>,
    prev_inputs: Vec<(u64, u64, u32)>,
    /// For each glass in plan order: it reads its backdrop again.
    dirty: Vec<bool>,
    looks: Vec<u64>,
    moved: Vec<Px>,
    /// Per glass in plan order: it kept last frame's backdrop though what is
    /// behind it had changed, so it captures again in this one.
    held: Vec<bool>,
    /// Per glass in plan order: what its backdrop was captured from.
    kept: Vec<Kept>,
    /// Per glass in plan order: where it reads and how it bends, without
    /// its shading, see [`reach_key`].
    reaches: Vec<u64>,
    prev_reaches: Vec<u64>,
    /// Per glass in plan order: the rectangle and level it reads, this frame
    /// and the last, to find it again when glass before it came or went.
    places: Vec<u64>,
    prev_places: Vec<u64>,
    /// Per pass: counts the times its backdrop was cleared.
    cleared: Vec<u32>,
    /// Probes of glass that reads the blurred wallpaper and whose input
    /// changed: measured from the wallpaper's own backdrop.
    wall_probes: Vec<u32>,
    /// Per glass in plan order: it keeps its backdrop but its look changed,
    /// so it is measured from the backdrop it kept.
    measure: Vec<bool>,
    /// With the trace on: the large shapes of this frame and the last.
    big: Vec<(u64, Px)>,
    prev_big: Vec<(u64, Px)>,
    cur_g: Vec<GlassInst>,
    prev_g: Vec<GlassInst>,
    /// Per glass: its look with the numbers of its shapes and mask, this
    /// frame and the last.
    numbered: Vec<u64>,
    next_numbered: Vec<u64>,
}

/// Whether every glass of `pass` that captures does so this frame, `dirty`
/// being its glass's flags: its backdrop is then cleared, not loaded. Glass
/// that reads the blurred wallpaper captures nothing and does not count.
fn fresh_pass(pass: &Pass, dirty: &[bool]) -> bool {
    let mut any = false;
    for (u, &d) in pass.glass.iter().zip(dirty) {
        if !u.wall {
            if !d {
                return false;
            }
            any = true;
        }
    }
    any
}

/// What a glass element's backdrop holds: the tiles it was captured from. The
/// capture stays good while the glass changes shape inside it over the same
/// content, as a menu does while it folds.
#[derive(Default, Clone)]
struct Kept {
    span: (usize, usize, usize, usize),
    tiles: Vec<u64>,
    lod: u32,
    /// The finest level the capture made: levels under it hold nothing of it.
    first: u32,
    level: u32,
    cleared: u32,
}

/// What decides which backdrop pixels a glass element reads: its shapes, its
/// lens, its blur and the rectangle and level it reads, but not how it
/// shades them. Glass whose darkness or shadow eases over moving content (as
/// small adaptive glass does over a scrolling page in the dark theme) may
/// hold its backdrop like glass that does not change at all.
fn reach_key(g: &GlassInst, shapes: &[GShapeInst], mask: u64, u: &GlassUse) -> u64 {
    let mut k = *g;
    (k.shape_start, k.mask) = (0, 0);
    k.tint[2] = 0.0;
    k.tint[3] = 0.0;
    (k.face_lo, k.face_hi, k.saturation, k.light_bend) = (0.0, 0.0, 0.0, 0.0);
    (k.rim, k.rim_base, k.inner_glow, k.inner_shadow, k.brightness) = (0.0, 0.0, 0.0, 0.0, 0.0);
    (k.shadow, k.glow, k.glow_pos, k.glow_radius, k.contrast, k.pad[1]) = (0.0, 0.0, [0.0; 2], 0.0, 0.0, 0.0);
    let h = hash_bytes(mask, bytemuck::bytes_of(&k));
    let h = hash_bytes(h, bytemuck::cast_slice(shapes));
    let r = [u.reads.x0, u.reads.y0, u.reads.x1, u.reads.y1, u.lod as f32];
    hash_bytes(h, bytemuck::bytes_of(&r))
}

/// The result of [`Damage::find`].
struct Found {
    /// The area to draw again, aligned to whole capture blocks.
    area: Px,
}

impl Damage {
    /// Tiles under `r`: first and last column and row, the last ones excluded.
    fn span(&self, r: &Px) -> (usize, usize, usize, usize) {
        let f = |v: f32, n: usize| ((v / DAMAGE_TILE).max(0.0) as usize).min(n);
        let c = |v: f32, n: usize| ((v / DAMAGE_TILE).ceil().max(0.0) as usize).min(n);
        (f(r.x0, self.w), f(r.y0, self.h), c(r.x1, self.w), c(r.y1, self.h))
    }

    fn mark(&mut self, r: &Px, item: u64) {
        let (x0, y0, x1, y1) = self.span(r);
        for y in y0..y1 {
            for t in &mut self.tiles[y * self.w + x0..y * self.w + x1] {
                *t = (t.rotate_left(7) ^ item).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            }
        }
    }

    /// Marks a shape that is opaque over `inner`: the tiles it covers whole
    /// show only it, whatever was drawn there before, so they forget what
    /// that was. A page's opaque background then hides a wallpaper that fades
    /// behind it, and what changes under it changes no tile.
    fn mark_opaque(&mut self, r: &Px, inner: &Px, item: u64) {
        let (x0, y0, x1, y1) = self.span(r);
        let cx0 = (inner.x0 / DAMAGE_TILE).ceil().max(0.0) as usize;
        let cy0 = (inner.y0 / DAMAGE_TILE).ceil().max(0.0) as usize;
        let cx1 = ((inner.x1 / DAMAGE_TILE).floor().max(0.0) as usize).min(self.w);
        let cy1 = ((inner.y1 / DAMAGE_TILE).floor().max(0.0) as usize).min(self.h);
        let covered = (item ^ 0x5bd1_e995_c3a5_c85c).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for y in y0..y1 {
            for x in x0..x1 {
                let t = &mut self.tiles[y * self.w + x];
                *t = if (cx0..cx1).contains(&x) && (cy0..cy1).contains(&y) {
                    covered
                } else {
                    (t.rotate_left(7) ^ item).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                };
            }
        }
    }

    /// Hash of the tiles under `r` as they are now.
    fn read(&self, r: &Px) -> u64 {
        let (x0, y0, x1, y1) = self.span(r);
        let mut h = hash_bytes(0, bytemuck::bytes_of(&[x0 as u32, y0 as u32, x1 as u32, y1 as u32]));
        for y in y0..y1 {
            for t in &self.tiles[y * self.w + x0..y * self.w + x1] {
                h = (h ^ t).wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    /// Returns what to draw again, or `None` when nothing changed. The first
    /// frame, and any after [`Self::valid`] was cleared, is drawn in full.
    /// The glass of passes marked in `stale` reads its backdrop again.
    /// Lines up what was kept for each glass in the last frame with this
    /// frame's glass. Glass is found again by where it reads and how it
    /// bends, else by the rectangle it reads (a menu moving inside the way
    /// it captured at once), else by its place in the list. Matched by its
    /// place alone, a glass that came or went (a button handing its glass to
    /// its menu, and taking it back) moved every later glass onto another's
    /// backdrop, and each captured again: a whole window at the start of
    /// every menu and at the end of every fold.
    fn rematch(&mut self, data: &DrawData, plan: &Plan, mask: &dyn Fn(&[u64], u32) -> u64) {
        let mut reach = Vec::new();
        self.places.clear();
        for pass in &plan.passes {
            for u in &pass.glass {
                let g = &data.glasses[u.index as usize];
                let shapes = &data.gshapes[g.shape_start as usize..(g.shape_start + g.shape_count) as usize];
                reach.push(reach_key(g, shapes, mask(&self.masks, g.mask), u));
                let r = [u.reads.x0, u.reads.y0, u.reads.x1, u.reads.y1, u.lod as f32];
                self.places.push(hash_bytes(0x706c_6163, bytemuck::bytes_of(&r)));
            }
        }
        let (n, before) = (reach.len(), self.prev_reaches.len());
        if !self.valid || (n == before && reach == self.prev_reaches) {
            return;
        }
        let mut from: Vec<Option<usize>> = vec![None; n];
        let mut taken = vec![false; before];
        let pick = |from: &mut [Option<usize>], taken: &mut [bool], test: &dyn Fn(usize, usize) -> bool| {
            for (i, f) in from.iter_mut().enumerate() {
                if f.is_some() {
                    continue;
                }
                if i < before && !taken[i] && test(i, i) {
                    *f = Some(i);
                    taken[i] = true;
                    continue;
                }
                if let Some(j) = (0..before).find(|&j| !taken[j] && test(i, j)) {
                    *f = Some(j);
                    taken[j] = true;
                }
            }
        };
        let prev_reaches = std::mem::take(&mut self.prev_reaches);
        let prev_places = std::mem::take(&mut self.prev_places);
        pick(&mut from, &mut taken, &|i, j| prev_reaches[j] == reach[i]);
        pick(&mut from, &mut taken, &|i, j| prev_places.get(j) == self.places.get(i));
        pick(&mut from, &mut taken, &|i, j| i == j);
        let take = |f: Option<usize>| f.filter(|&j| j < before);
        self.prev_reaches = from.iter().map(|&f| take(f).map_or(0, |j| prev_reaches[j])).collect();
        self.prev_places = from.iter().map(|&f| take(f).and_then(|j| prev_places.get(j).copied()).unwrap_or(0)).collect();
        self.prev_inputs = from
            .iter()
            .map(|&f| take(f).and_then(|j| self.prev_inputs.get(j).copied()).unwrap_or((0, 0, u32::MAX)))
            .collect();
        self.held = from.iter().map(|&f| take(f).and_then(|j| self.held.get(j).copied()).unwrap_or(false)).collect();
        self.numbered = from.iter().map(|&f| take(f).and_then(|j| self.numbered.get(j).copied()).unwrap_or(0)).collect();
        let mut kept = std::mem::take(&mut self.kept);
        self.kept = from
            .iter()
            .map(|&f| {
                take(f)
                    .and_then(|j| kept.get_mut(j).map(std::mem::take))
                    .unwrap_or(Kept { level: u32::MAX, ..Kept::default() })
            })
            .collect();
    }

    fn find(
        &mut self,
        data: &DrawData,
        plan: &Plan,
        screen: Px,
        stale: &[bool],
        gens: &HashMap<u32, u32>,
    ) -> Option<Found> {
        // An image's pixels by what it is now: one written again since is
        // another image to the shapes that show it.
        let img = |id: ImageId| id.0 as u64 ^ (u64::from(gens.get(&id.0).copied().unwrap_or(0)) << 40);
        let (w, h) = ((screen.x1 / DAMAGE_TILE).ceil() as usize, (screen.y1 / DAMAGE_TILE).ceil() as usize);
        if !self.valid {
            self.kept.clear();
        }
        if (w, h) != (self.w, self.h) {
            self.kept.clear();
            (self.w, self.h) = (w, h);
            self.valid = false;
        }
        // The light is not here: it shades only glass, so it goes into the
        // look of each glass it lights. A scroll moves the light a little on
        // every frame, and here it drew the whole window and made every glass
        // read its backdrop again for as long as it moved.
        let mut gh = hash_bytes(0, bytemuck::cast_slice(&data.clear));
        gh = hash_bytes(gh, bytemuck::bytes_of(&data.ppp));
        let lighting = hash_bytes(0x6c69_6768_74, bytemuck::cast_slice(&data.light));
        if gh != self.globals {
            crate::systrace::begin(c"invalid: clear colour or scale");
            crate::systrace::end();
            if pass_log_enabled() {
                eprintln!("  drawn in full: the clear colour or the scale changed");
            }
            self.globals = gh;
            self.valid = false;
        }
        self.tiles.clear();
        self.tiles.resize(w * h, 0);
        self.masks.clear();
        for m in &data.masks {
            let parent = if m.parent == 0 { 0 } else { self.masks[m.parent as usize - 1] };
            let mut plain = *m;
            plain.parent = 0;
            self.masks.push(hash_bytes(parent ^ 0xcbf2_9ce4_8422_2325, bytemuck::bytes_of(&plain)));
        }
        let mask =
            |masks: &[u64], i: u32| if i == 0 { 0 } else { masks.get(i as usize - 1).copied().unwrap_or(1) };
        self.rematch(data, plan, &mask);
        self.inputs.clear();
        self.reaches.clear();
        self.wall_probes.clear();
        let mut dirty = std::mem::take(&mut self.dirty);
        let mut looks = std::mem::take(&mut self.looks);
        // Glass that reads again may look different, which glass in later
        // passes that reads over it must see.
        let mut moved = std::mem::take(&mut self.moved);
        dirty.clear();
        moved.clear();
        // What a cached layer's glass sees under it, the wallpaper, comes
        // first. A change there reaches only the tiles where it shows.
        for (s, image) in &data.under {
            let r = shape_extent(s).intersect(&Px::new(s.clip)).intersect(&screen);
            if !r.empty() {
                self.mark(&r, hash_bytes(img(*image) ^ 0x75, bytemuck::bytes_of(s)));
            }
        }
        for (level, pass) in plan.passes.iter().enumerate() {
            // What the glass of this pass reads: the passes before it.
            looks.clear();
            for u in &pass.glass {
                let g = &data.glasses[u.index as usize];
                let shapes = &data.gshapes[g.shape_start as usize..(g.shape_start + g.shape_count) as usize];
                // Legacy glass (pad[2] = 2) is lit from fixed corners.
                let lit = if g.pad[2] < 1.5 { lighting } else { 0 };
                // Where its shapes and mask sit in the frame's lists is not its
                // look: glass painted before it with one shape more (a menu's
                // drip) moved every later glass's numbers, and each read again.
                let mut plain = *g;
                (plain.shape_start, plain.mask) = (0, 0);
                let look = hash_bytes(mask(&self.masks, g.mask) ^ lit, bytemuck::bytes_of(&plain));
                // Its numbers do decide when it is measured, as before.
                let numbered = hash_bytes(look, bytemuck::bytes_of(&[g.shape_start, g.mask]));
                let look = hash_bytes(look, bytemuck::cast_slice(shapes));
                let key = (look, self.read(&u.reads), level as u32);
                let i = self.inputs.len();
                if pass_log_enabled() && self.prev_inputs.get(i).is_some_and(|p| p.0 != look) {
                    let p = self.prev_g.get(i).copied();
                    let what = p.map(|p: GlassInst| {
                        let (a, b): (&[f32], &[f32]) = (bytemuck::cast_slice(bytemuck::bytes_of(&p)), bytemuck::cast_slice(bytemuck::bytes_of(g)));
                        a.iter().zip(b).enumerate().filter(|(_, (x, y))| x != y).map(|(k, (x, y))| format!("f{k}:{x}->{y}")).collect::<Vec<_>>().join(" ")
                    });
                    eprintln!("    glass {i} look changed {:?}: {}", Px::new(g.bounds), what.unwrap_or_default());
                }
                if pass_log_enabled() {
                    if self.cur_g.len() <= i {
                        self.cur_g.resize(i + 1, Zeroable::zeroed());
                    }
                    self.cur_g[i] = *g;
                }
                let reach = reach_key(g, shapes, mask(&self.masks, g.mask), u);
                self.reaches.push(reach);
                if self.next_numbered.len() <= i {
                    self.next_numbered.resize(i + 1, 0);
                }
                self.next_numbered[i] = numbered;
                let forced = !self.valid
                    || stale.get(level).copied().unwrap_or(false)
                    || moved.iter().any(|m| m.intersects(&u.reads));
                let prev = self.prev_inputs.get(i).copied();
                let span = self.span(&u.reads);
                let cleared = self.cleared.get(level).copied().unwrap_or(0);
                let good = self.kept.get(i).is_some_and(|k| {
                    let (x0, y0, x1, y1) = k.span;
                    k.level == level as u32
                        && k.cleared == cleared
                        && u.lod <= k.lod
                        && k.first <= u.first.min(u.lod)
                        && span.0 >= x0
                        && span.1 >= y0
                        && span.2 <= x1
                        && span.3 <= y1
                        && (span.1..span.3).all(|y| {
                            (span.0..span.2)
                                .all(|x| self.tiles[y * self.w + x] == k.tiles[(y - y0) * (x1 - x0) + x - x0])
                        })
                });
                if u.wall {
                    // It samples the wallpaper blurred once: no capture of its
                    // own. Its measurement follows its input, as a capture's
                    // would, and a later capture starts anew.
                    if (!self.valid || prev != Some(key)) && u.probe != u32::MAX {
                        self.wall_probes.push(u.probe);
                    }
                    if self.held.len() <= i {
                        self.held.resize(i + 1, false);
                    }
                    self.held[i] = false;
                    if let Some(k) = self.kept.get_mut(i) {
                        k.level = u32::MAX;
                    }
                    dirty.push(false);
                    if self.measure.len() <= i {
                        self.measure.resize(i + 1, false);
                    }
                    self.measure[i] = false;
                    self.inputs.push(key);
                    looks.push(look);
                    continue;
                }
                let again = forced || !good;
                if again && crate::systrace::enabled() {
                    let why = if !self.valid {
                        "invalid"
                    } else if stale.get(level).copied().unwrap_or(false) {
                        "stale"
                    } else if moved.iter().any(|m| m.intersects(&u.reads)) {
                        "moved"
                    } else if self.kept.get(i).is_none() {
                        "new"
                    } else {
                        "input"
                    };
                    let b = Px::new(g.bounds);
                    let r = u.reads;
                    // Where the input changed, for "input": the first tile that differs.
                    let mut at = String::new();
                    if why == "input"
                        && let Some(k) = self.kept.get(i)
                    {
                        let (x0, y0, x1, y1) = k.span;
                        'f: for y in span.1.max(y0)..span.3.min(y1) {
                            for x in span.0.max(x0)..span.2.min(x1) {
                                if self.tiles[y * self.w + x] != k.tiles[(y - y0) * (x1 - x0) + x - x0] {
                                    at = format!(" tile {},{}", x * DAMAGE_TILE as usize, y * DAMAGE_TILE as usize);
                                    break 'f;
                                }
                            }
                        }
                        if at.is_empty() {
                            at = format!(" span {:?} kept {:?} lod {}<={} lvl {}/{} clr {}/{}", span, k.span, u.lod, k.lod, k.level, level, k.cleared, cleared);
                        }
                    }
                    let name = format!(
                        "dirty g{i} p{level} {why}{at} body {:.0},{:.0} {:.0}x{:.0} reads {:.0}x{:.0}",
                        b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0, r.x1 - r.x0, r.y1 - r.y0
                    );
                    if let Ok(c) = std::ffi::CString::new(name) {
                        crate::systrace::begin(&c);
                        crate::systrace::end();
                    }
                }
                if again && pass_log_enabled() {
                    let why = if !self.valid {
                        "invalid"
                    } else if stale.get(level).copied().unwrap_or(false) {
                        "stale"
                    } else if moved.iter().any(|m| m.intersects(&u.reads)) {
                        "moved"
                    } else if self.kept.get(i).is_none() {
                        "new"
                    } else {
                        "input"
                    };
                    eprintln!("    glass {i} pass {level} {why} body {:?}", Px::new(g.bounds));
                }
                // Still glass over moving content captures every other frame.
                let hold = hold_enabled()
                    && again
                    && !forced
                    && g.blur >= HOLD_BLUR
                    && !self.held.get(i).copied().unwrap_or(false)
                    && self.prev_reaches.get(i) == Some(&reach)
                    && prev.is_some_and(|p| p.2 == key.2);
                if self.held.len() <= i {
                    self.held.resize(i + 1, false);
                }
                self.held[i] = hold;
                dirty.push(again && !hold);
                // Glass that keeps its backdrop while its look changes (a menu
                // growing over a still desk) is measured from what it kept, as
                // it would be from a new capture.
                if self.measure.len() <= i {
                    self.measure.resize(i + 1, false);
                }
                self.measure[i] = !again && u.probe != u32::MAX && (prev != Some(key) || self.numbered.get(i) != Some(&numbered));
                if again && !hold {
                    if self.kept.len() <= i {
                        self.kept.resize_with(i + 1, Kept::default);
                    }
                    let k = &mut self.kept[i];
                    (k.span, k.lod, k.level, k.cleared) = (span, u.lod, level as u32, cleared);
                    k.first = u.first.min(u.lod);
                    k.tiles.clear();
                    for y in span.1..span.3 {
                        k.tiles.extend_from_slice(&self.tiles[y * self.w + span.0..y * self.w + span.2]);
                    }
                }
                // A held glass keeps the old input, so it still differs next frame.
                self.inputs.push(if hold { prev.unwrap_or(key) } else { key });
                looks.push(look);
            }
            let first = dirty.len() - pass.glass.len();
            // A pass whose glass all captures again is cleared first, which
            // takes what others left in it.
            if fresh_pass(pass, &dirty[first..]) {
                if self.cleared.len() <= level {
                    self.cleared.resize(level + 1, 0);
                }
                self.cleared[level] = self.cleared[level].wrapping_add(1);
                for k in self.kept.iter_mut().skip(first).take(pass.glass.len()) {
                    k.cleared = self.cleared[level];
                }
            }
            for (k, u) in pass.glass.iter().enumerate() {
                if dirty[first + k] {
                    moved.push(u.drawn);
                }
            }
            let mut k = 0;
            for item in &pass.items {
                match *item {
                    Item::Shapes { start, end, image } => {
                        for s in &plan.shapes[start as usize..end as usize] {
                            let r = shape_extent(s).intersect(&Px::new(s.clip)).intersect(&screen);
                            if !r.empty() {
                                // Its mask by what it is, not by its number.
                                let mut plain = *s;
                                plain.mask = 0;
                                let item = hash_bytes(
                                    mask(&self.masks, s.mask) ^ img(image),
                                    bytemuck::bytes_of(&plain),
                                );
                                match opaque_inside(s) {
                                    Some(inner) => self.mark_opaque(&r, &inner.intersect(&screen), item),
                                    None => self.mark(&r, item),
                                }
                                if pass_log_enabled() {
                                    self.big.push((item ^ ((s.kind as u64) << 60), r));
                                }
                            }
                        }
                    }
                    Item::Glass(_) => {
                        self.mark(&pass.glass[k].drawn, looks[k]);
                        k += 1;
                    }
                }
            }
        }
        self.held.truncate(self.inputs.len());
        self.measure.truncate(self.inputs.len());
        self.kept.truncate(self.inputs.len());
        std::mem::swap(&mut self.inputs, &mut self.prev_inputs);
        std::mem::swap(&mut self.reaches, &mut self.prev_reaches);
        std::mem::swap(&mut self.places, &mut self.prev_places);
        std::mem::swap(&mut self.numbered, &mut self.next_numbered);
        self.next_numbered.clear();
        std::mem::swap(&mut self.tiles, &mut self.prev);
        self.looks = looks;
        self.moved = moved;
        if !self.valid {
            self.valid = true;
            self.dirty = dirty;
            return Some(Found { area: screen });
        }
        let mut area = Px::NONE;
        for y in 0..h {
            for x in 0..w {
                if self.tiles[y * w + x] != self.prev[y * w + x] {
                    let (fx, fy) = (x as f32 * DAMAGE_TILE, y as f32 * DAMAGE_TILE);
                    area = area.union(&Px { x0: fx, y0: fy, x1: fx + DAMAGE_TILE, y1: fy + DAMAGE_TILE });
                }
            }
        }
        if pass_log_enabled() {
            let before: std::collections::HashSet<u64> = self.prev_big.iter().map(|b| b.0).collect();
            let mut by_kind: std::collections::BTreeMap<u64, (u32, Px)> = Default::default();
            for (item, r) in &self.big {
                if !before.contains(item) {
                    let e = by_kind.entry(item >> 60).or_insert((0, Px::NONE));
                    e.0 += 1;
                    e.1 = e.1.union(r);
                }
            }
            for (kind, (n, r)) in by_kind {
                eprintln!("  new shapes of kind {kind}: {n} over {r:?}");
            }
            std::mem::swap(&mut self.big, &mut self.prev_big);
            std::mem::swap(&mut self.cur_g, &mut self.prev_g);
            self.big.clear();
            let forced: Vec<usize> = (0..dirty.len()).filter(|&i| dirty[i]).collect();
            eprintln!("  changed tiles {:?} dirty glass {:?}", area, forced);
        }
        // Glass that reads again needs everything it reads drawn this frame.
        let mut i = 0;
        for pass in &plan.passes {
            for u in &pass.glass {
                if dirty[i] {
                    area = area.union(&u.reads).union(&u.drawn);
                }
                i += 1;
            }
        }
        self.dirty = dirty;
        if area.empty() {
            return None;
        }
        Some(Found { area: area.align(PAD as f32).intersect(&screen) })
    }
}

#[derive(Clone, Copy, Debug)]
enum Item {
    Shapes { start: u32, end: u32, image: ImageId },
    Glass(u32),
}

/// A glass element in a pass.
#[derive(Clone, Copy, Debug)]
struct GlassUse {
    index: u32,
    /// Index into the probe list of the frame, or `u32::MAX`.
    probe: u32,
    /// What it draws over, its shadow included.
    drawn: Px,
    /// What it reads from the backdrop.
    reads: Px,
    lod: u32,
    /// The first level of the blur chain it reads, see [`first_level`].
    first: u32,
    /// All it reads is the window's wallpaper: it samples the wallpaper
    /// blurred once instead of a capture of its own.
    wall: bool,
}

#[derive(Default)]
struct Pass {
    items: Vec<Item>,
    /// The glass items of the pass, in the same order.
    glass: Vec<GlassUse>,
}

#[derive(Default)]
struct Plan {
    /// How many of the window's wallpaper shapes were placed: the first
    /// shapes of the first pass.
    background: u32,
    passes: Vec<Pass>,
    /// Shapes reordered by pass.
    shapes: Vec<ShapeInst>,
    /// The shapes of each pass while planning.
    pass_shapes: Vec<Vec<ShapeInst>>,
    /// Emptied passes of earlier frames, kept so planning allocates nothing.
    spare: Vec<Pass>,
}

const TILE: f32 = 8.0;

/// Highest pass that has drawn into each tile (plus one), and the pass whose
/// shadow covers it.
#[derive(Default)]
struct Grid {
    w: usize,
    h: usize,
    cells: Vec<[u8; 2]>,
    /// The first pass that draws anything other than the window's wallpaper
    /// into each tile, or 255.
    content: Vec<u8>,
}

impl Grid {
    fn reset(&mut self, screen: Px) {
        self.w = (screen.x1 / TILE).ceil() as usize;
        self.h = (screen.y1 / TILE).ceil() as usize;
        self.cells.clear();
        self.cells.resize(self.w * self.h, [0; 2]);
        self.content.clear();
        self.content.resize(self.w * self.h, u8::MAX);
    }
    /// Something other than the wallpaper is drawn over `r` in pass `level`.
    fn content_at(&mut self, r: &Px, level: u8) {
        let (x0, y0, x1, y1) = self.span(r);
        for y in y0..y1 {
            for c in &mut self.content[y * self.w + x0..y * self.w + x1] {
                *c = (*c).min(level);
            }
        }
    }
    /// The first pass that draws other than the wallpaper anywhere over `r`.
    fn first_content(&self, r: &Px) -> u8 {
        let (x0, y0, x1, y1) = self.span(r);
        let mut m = u8::MAX;
        for y in y0..y1 {
            for &c in &self.content[y * self.w + x0..y * self.w + x1] {
                m = m.min(c);
            }
        }
        m
    }
    fn span(&self, r: &Px) -> (usize, usize, usize, usize) {
        let f = |v: f32, n: usize| ((v / TILE).max(0.0) as usize).min(n);
        let c = |v: f32, n: usize| ((v / TILE).ceil().max(0.0) as usize).min(n);
        (f(r.x0, self.w), f(r.y0, self.h), c(r.x1, self.w), c(r.y1, self.h))
    }
    fn query(&self, r: &Px) -> (u8, u8) {
        let (x0, y0, x1, y1) = self.span(r);
        let mut m = (0, 0);
        for y in y0..y1 {
            for c in &self.cells[y * self.w + x0..y * self.w + x1] {
                m = (m.0.max(c[0]), m.1.max(c[1]));
            }
        }
        m
    }
    fn mark(&mut self, r: &Px, v: u8) {
        self.each(r, |c| c[0] = c[0].max(v));
    }
    fn shade(&mut self, r: &Px, v: u8) {
        if !r.empty() {
            self.each(r, |c| c[1] = c[1].max(v));
        }
    }
    fn each(&mut self, r: &Px, f: impl Fn(&mut [u8; 2])) {
        let (x0, y0, x1, y1) = self.span(r);
        for y in y0..y1 {
            for c in &mut self.cells[y * self.w + x0..y * self.w + x1] {
                f(c);
            }
        }
    }
}

/// What the renderer did in the last frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    /// Render passes. Glass needs a pass to read what is below it.
    pub passes: u32,
    /// GPU render passes of every kind: scene, capture, blur levels, half
    /// resolution insides and the copy to the screen.
    pub render_passes: u32,
    /// Pixels copied for glass to read, in total.
    pub captured_px: u64,
    /// Shapes, glyphs and images drawn.
    pub shapes: u32,
    /// Glass elements drawn.
    pub glasses: u32,
    /// GPU time in milliseconds, smoothed. `None` where the GPU cannot
    /// measure time, such as some virtual machines.
    pub gpu_ms: Option<f32>,
    /// GPU time of the last measured frame, not smoothed.
    pub gpu_ms_last: Option<f32>,
    /// That frame's GPU time by what its render passes did, in milliseconds:
    /// the blurred wallpaper, captures, blur levels, insides at half
    /// resolution, the scene, and the copy to the screen.
    pub gpu_parts: [f32; 6],
    /// The scene's share of that by the pass of the plan its render pass
    /// began at (the last one holds later passes too).
    pub gpu_levels: [f32; 8],
    /// Pixels drawn again. Only the part of the window that changed is drawn.
    pub redrawn_px: u64,
    /// The quality step the frame was drawn with: `Full`, `Reduced` or `Low`.
    pub quality: Quality,
    /// The window was drawn in full, every glass capturing again.
    pub whole: bool,
    /// Glass that sampled the blurred wallpaper instead of capturing.
    pub wall_glass: u32,
    /// Glass that kept a backdrop one frame old (Android's hold).
    pub held: u32,
}

/// Lists a frame fills, kept from frame to frame.
#[derive(Default)]
struct Scratch {
    /// The captures of every pass, and where each pass's start and end.
    captures: Vec<Capture>,
    capture_ranges: Vec<std::ops::Range<usize>>,
    caps: Vec<Capture>,
    lods: Vec<u32>,
    probe_list: Vec<u32>,
    probe_ranges: Vec<std::ops::Range<u32>>,
    rects: Vec<[f32; 4]>,
    infos: Vec<u8>,
    copied: Vec<(u32, u32, u32, u32, u32, u32)>,
    /// For each pass: all its glass captures this frame, so nothing else in
    /// its backdrop is read and the backdrop need not be loaded.
    fresh: Vec<bool>,
}

struct Readback {
    buffer: wgpu::Buffer,
    keys: Vec<u64>,
    /// 0 free, 1 pending, 2 ready, 3 failed
    state: Arc<AtomicU8>,
}

struct Timing {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
    period: f32,
    /// Whether the timed frame redrew enough of the window to judge the
    /// quality step by.
    large: bool,
    /// What each timed render pass of the frame did, see [`GpuPart`].
    parts: Vec<u8>,
}

/// What a render pass does, for the GPU time of each in [`FrameStats::gpu_parts`].
#[derive(Clone, Copy)]
#[repr(u8)]
enum GpuPart {
    Wallpaper = 0,
    Capture = 1,
    Blur = 2,
    Half = 3,
    Scene = 4,
    Present = 5,
}

struct Targets {
    size: (u32, u32),
    tex: (u32, u32),
    // The views keep it alive; kept for clarity of ownership.
    #[allow(dead_code)]
    scene: wgpu::Texture,
    scene_view: wgpu::TextureView,
    present_group: wgpu::BindGroup,
    /// The inside of large blurred glass, at half resolution. Glass of one
    /// pass never overlaps, and each pass draws its own before it is read, so
    /// every pass shares it.
    half_view: wgpu::TextureView,
    /// `half_view` bound as an image of the shape pipeline.
    half_group: wgpu::BindGroup,
    /// The backdrop of each pass with glass, by pass.
    levels: Vec<Option<Level>>,
    /// The window's wallpaper, blurred whole: glass that sees nothing else
    /// samples it instead of capturing (see [`Renderer::wall_key`]).
    wall: Option<Level>,
}

/// What the glass of one pass reads: the scene up to that pass, blurred into
/// a mip chain.
struct Level {
    #[allow(dead_code)]
    backdrop: wgpu::Texture,
    mip_views: Vec<wgpu::TextureView>,
    mip_groups: Vec<wgpu::BindGroup>,
    glass_group: wgpu::BindGroup,
    stats_group: wgpu::BindGroup,
    /// The canvas whose glass captured into it last: 0 the window, `i + 1`
    /// cached layer `i`. Another canvas's glass must capture again.
    owner: u32,
}

/// The texture a cached layer is drawn into, and what it keeps from frame
/// to frame.
struct LayerCanvas {
    /// The cached layer it holds.
    id: u64,
    // The views keep it alive.
    #[allow(dead_code)]
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    /// The texture as an image of the shape pipeline, for compositing.
    image_group: wgpu::BindGroup,
    /// The texture as the source of a copy, for captures.
    copy_group: wgpu::BindGroup,
    damage: Damage,
    /// The backdrops of its passes with glass. Its own: shared with the
    /// window, each canvas capturing into them made the other's glass all
    /// capture again, and a screen sliding back re-rendered in full.
    levels: Vec<Option<Level>>,
    /// Counts the frames that changed what it holds.
    generation: u32,
    /// The last frame it was drawn in.
    used: u64,
}

/// One frame across its canvases.
struct FrameRun {
    stats: FrameStats,
    /// The frame is timed.
    timed: bool,
    /// What each render pass timed so far in this frame did.
    parts: Vec<u8>,
    /// A canvas redrew a large part of the window.
    large: bool,
}

struct Growable {
    buffer: wgpu::Buffer,
    label: &'static str,
}

impl Growable {
    fn new(device: &wgpu::Device, label: &'static str, size: u64) -> Self {
        Self { buffer: Self::make(device, label, size), label }
    }
    fn make(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    /// Returns true when the buffer was reallocated.
    fn write<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[T]) -> bool {
        if data.is_empty() {
            return false;
        }
        let bytes: &[u8] = bytemuck::cast_slice(data);
        let grown = bytes.len() as u64 > self.buffer.size();
        if grown {
            self.buffer = Self::make(device, self.label, (bytes.len() as u64).next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
        grown
    }
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shape_pipe: wgpu::RenderPipeline,
    glass_pipe: wgpu::RenderPipeline,
    half_pipe: wgpu::RenderPipeline,
    wave_pipe: wgpu::RenderPipeline,
    wave_buf: wgpu::Buffer,
    wave_group: wgpu::BindGroup,
    blur_pipe: wgpu::RenderPipeline,
    /// Copies the scene into a backdrop, pixel for pixel.
    copy_pipe: wgpu::RenderPipeline,
    present_pipe: wgpu::RenderPipeline,
    /// The pipelines that draw into the texture of a cached layer.
    shape_pipe_l: wgpu::RenderPipeline,
    glass_pipe_l: wgpu::RenderPipeline,
    wave_pipe_l: wgpu::RenderPipeline,
    /// Clears part of a cached layer: a shape that replaces what is there.
    clear_pipe_l: wgpu::RenderPipeline,
    /// Draws a cached layer over its wallpaper into a backdrop.
    over_pipe: wgpu::RenderPipeline,
    /// Draws shapes straight into the window's surface, for frames drawn in
    /// full without glass.
    shape_pipe_out: wgpu::RenderPipeline,
    /// The last frame went straight to the surface, so the scene holds an
    /// older one and the next frame has to be drawn in full.
    scene_stale: bool,
    /// The next frame goes through the scene, to make it current again.
    refresh: bool,
    /// Some glass kept an old backdrop in the last frame.
    held: bool,
    /// The cached layers, kept while not used for the next ones.
    layer_canvases: Vec<LayerCanvas>,
    /// The canvas of each cached layer of the frame.
    group_slots: Vec<usize>,
    /// Passes whose backdrop another canvas captured into last.
    stale: Vec<bool>,
    frame: u64,
    stats_pipe: wgpu::ComputePipeline,
    shape_layout: wgpu::BindGroupLayout,
    glass_layout: wgpu::BindGroupLayout,
    backdrop_layout: wgpu::BindGroupLayout,
    blur_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    stats_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    globals: wgpu::Buffer,
    shapes: Growable,
    glasses: Growable,
    gshapes: Growable,
    masks: Growable,
    shape_group: wgpu::BindGroup,
    glass_group: wgpu::BindGroup,
    /// Each glass element of the canvas being drawn, at `glass_stride`
    /// bytes from the next: the glass shader reads its element from a
    /// uniform at a dynamic offset. Read from the storage buffer, the 240
    /// bytes of an element went through the texture unit on every pixel.
    glass_uniform: wgpu::Buffer,
    glass_stride: u64,
    glass_bytes: Vec<u8>,
    atlas: wgpu::Texture,
    atlas_size: u32,
    sprites: wgpu::Texture,
    atlas_layout: wgpu::BindGroupLayout,
    atlas_group: wgpu::BindGroup,
    images: HashMap<u32, (wgpu::Texture, wgpu::BindGroup)>,
    /// How many times each image was written again, see [`Self::update_image`].
    image_gen: HashMap<u32, u32>,
    next_image: u32,
    targets: Option<Targets>,
    probes: wgpu::Buffer,
    stats: wgpu::Buffer,
    infos: wgpu::Buffer,
    readbacks: Vec<Readback>,
    timing: Option<Timing>,
    /// Times frames where `timing` cannot.
    #[cfg(target_vendor = "apple")]
    metal_timer: metal::FrameTimer,
    grid: Grid,
    damage: Damage,
    full_redraw: bool,
    /// Writes each canvas's passes and captures to stderr
    /// (`RUST_GLASS_PASSES=1`), to see where a frame's work goes.
    pass_log: bool,
    /// What the blurred wallpaper holds, and what the wallpaper was in the
    /// last frame: it is used only while the wallpaper holds still.
    wall_key: u64,
    wall_seen: u64,
    /// `RUST_GLASS_NO_WALL=1`: every glass captures, to compare.
    no_wall: bool,
    /// Draws the inside of large blurred glass at half resolution.
    half: bool,
    /// The quality asked for, and the automatic step.
    quality: Quality,
    auto: AutoQuality,
    /// The glass of the frame with the insides chosen for half resolution.
    glass_scratch: Vec<GlassInst>,
    /// For each glass element, the shape that composites its inside, or
    /// `u32::MAX`.
    half_shapes: Vec<u32>,
    /// Lists of the last frame, kept so a frame allocates nothing.
    plan: Plan,
    scratch: Scratch,
    stats_out: Vec<(u64, f32, f32)>,
    pub frame_stats: FrameStats,
}

impl Renderer {
    pub fn new(gpu: &Gpu, output: wgpu::TextureFormat) -> Self {
        let device = gpu.device.clone();
        let queue = gpu.queue.clone();
        let started = std::time::Instant::now();
        let pipeline_cache = open_pipeline_cache(gpu);
        let cache = pipeline_cache.as_ref().map(|c| &c.0);

        let common = include_str!("common.wgsl");
        let module = |label: &str, src: String| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let shape_mod = module("shape", format!("{common}\n{}", include_str!("shape.wgsl")));
        let glass_mod = module(
            "glass",
            format!("{common}\n{}\n{}", include_str!("glass.wgsl"), include_str!("wave.wgsl")),
        );
        let blur_mod = module("blur", include_str!("blur.wgsl").into());
        let stats_mod = module("stats", include_str!("stats.wgsl").into());

        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let fr = wgpu::ShaderStages::FRAGMENT;
        let cs = wgpu::ShaderStages::COMPUTE;
        let uniform = |binding, vis, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = |binding, vis, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture = |binding, vis| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding, vis| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let shape_layout = layout(
            "shape",
            &[uniform(0, vf, false), storage(1, vf, true), sampler_entry(2, fr), storage(3, vf, true)],
        );
        let glass_layout = layout(
            "glass",
            &[
                uniform(0, vf, false),
                storage(1, vf, true),
                sampler_entry(2, fr),
                storage(3, vf, true),
                storage(4, vf, true),
                uniform(5, vf, true),
            ],
        );
        let atlas_layout = layout("atlas", &[texture(0, fr), texture(1, fr)]);
        let image_layout = layout("image", &[texture(0, fr)]);
        let backdrop_layout = layout("backdrop", &[texture(0, fr)]);
        let blur_layout = layout("blur", &[texture(0, fr), sampler_entry(1, fr)]);
        let stats_layout = layout(
            "stats",
            &[
                storage(0, cs, true),
                storage(1, cs, false),
                texture(2, cs),
                sampler_entry(3, cs),
                uniform(4, cs, true),
            ],
        );

        let pipe_layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let premultiplied = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let pipe = |label: &str,
                    layout: &wgpu::PipelineLayout,
                    m: &wgpu::ShaderModule,
                    (vs, fs): (&str, &str),
                    topo,
                    format,
                    blend,
                    constants: &[(&str, f64)]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: m,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState { topology: topo, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: m,
                    entry_point: Some(fs),
                    compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        // The scene keeps no alpha; the half target and
                        // cached layers need it.
                        write_mask: if format == HALF_FORMAT || format == LAYER_FORMAT {
                            wgpu::ColorWrites::ALL
                        } else {
                            wgpu::ColorWrites::COLOR
                        },
                    })],
                }),
                multiview_mask: None,
                cache,
            })
        };
        use wgpu::PrimitiveTopology::{TriangleList, TriangleStrip};
        let shape_pipe = pipe(
            "shape",
            &pipe_layout(&[Some(&shape_layout), Some(&atlas_layout), Some(&image_layout)]),
            &shape_mod,
            ("vs", "fs"),
            TriangleStrip,
            SCENE_FORMAT,
            Some(premultiplied),
            &[],
        );
        let glass_pl = pipe_layout(&[Some(&glass_layout), Some(&backdrop_layout)]);
        let glass_pipe = pipe(
            "glass",
            &glass_pl,
            &glass_mod,
            ("vs", "fs"),
            TriangleStrip,
            SCENE_FORMAT,
            Some(premultiplied),
            &[],
        );
        let half_pipe = pipe(
            "glass half",
            &glass_pl,
            &glass_mod,
            ("vs_half", "fs_half"),
            TriangleStrip,
            HALF_FORMAT,
            None,
            &[],
        );
        // A distortion wave: drawn like glass, its numbers in a uniform.
        let wave_layout = layout("wave", &[uniform(0, fr, false)]);
        let wave_pipe = pipe(
            "wave",
            &pipe_layout(&[Some(&glass_layout), Some(&backdrop_layout), Some(&wave_layout)]),
            &glass_mod,
            ("vs", "fs_wave"),
            TriangleStrip,
            SCENE_FORMAT,
            Some(premultiplied),
            &[],
        );
        let blur_pl = pipe_layout(&[Some(&blur_layout)]);
        let blur_pipe =
            pipe("blur", &blur_pl, &blur_mod, ("vs", "fs"), TriangleList, SCENE_FORMAT, None, &[]);
        let copy_pipe =
            pipe("copy", &blur_pl, &blur_mod, ("vs", "copy"), TriangleList, SCENE_FORMAT, None, &[]);
        let present_pipe =
            pipe("present", &blur_pl, &blur_mod, ("vs", "present"), TriangleList, output, None, &[]);
        let shape_pl = pipe_layout(&[Some(&shape_layout), Some(&atlas_layout), Some(&image_layout)]);
        let shape_pipe_l = pipe(
            "shape layer",
            &shape_pl,
            &shape_mod,
            ("vs", "fs"),
            TriangleStrip,
            LAYER_FORMAT,
            Some(premultiplied),
            &[],
        );
        let clear_pipe_l =
            pipe("clear layer", &shape_pl, &shape_mod, ("vs", "fs"), TriangleStrip, LAYER_FORMAT, None, &[]);
        let glass_pipe_l = pipe(
            "glass layer",
            &glass_pl,
            &glass_mod,
            ("vs", "fs"),
            TriangleStrip,
            LAYER_FORMAT,
            Some(premultiplied),
            &[],
        );
        let wave_pipe_l = pipe(
            "wave layer",
            &pipe_layout(&[Some(&glass_layout), Some(&backdrop_layout), Some(&wave_layout)]),
            &glass_mod,
            ("vs", "fs_wave"),
            TriangleStrip,
            LAYER_FORMAT,
            Some(premultiplied),
            &[],
        );
        let shape_pipe_out =
            pipe("shape out", &shape_pl, &shape_mod, ("vs", "fs"), TriangleStrip, output, Some(premultiplied), &[]);
        let over_pipe = pipe(
            "over",
            &blur_pl,
            &blur_mod,
            ("vs", "copy"),
            TriangleList,
            SCENE_FORMAT,
            Some(premultiplied),
            &[],
        );
        let stats_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("stats"),
            layout: Some(&pipe_layout(&[Some(&stats_layout)])),
            module: &stats_mod,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache,
        });
        log::info!(
            "pipelines made in {:.0} ms{}",
            started.elapsed().as_secs_f64() * 1000.0,
            match &pipeline_cache {
                Some((_, _, 0)) => ", the pipeline cache was empty",
                Some(_) => ", from the pipeline cache",
                None => "",
            }
        );
        if let Some((c, file, had)) = pipeline_cache {
            save_pipeline_cache(&c, file, had);
        }

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let globals = buffer("globals", std::mem::size_of::<Globals>() as u64, U::UNIFORM | U::COPY_DST);
        let wave_buf =
            buffer("wave", std::mem::size_of::<crate::paint::WaveUniform>() as u64, U::UNIFORM | U::COPY_DST);
        let wave_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wave"),
            layout: &wave_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wave_buf.as_entire_binding() }],
        });
        let shapes = Growable::new(&device, "shapes", 2048 * std::mem::size_of::<ShapeInst>() as u64);
        let glasses = Growable::new(&device, "glasses", 128 * std::mem::size_of::<GlassInst>() as u64);
        let gshapes = Growable::new(&device, "gshapes", 256 * std::mem::size_of::<GShapeInst>() as u64);
        let masks = Growable::new(&device, "masks", 64 * std::mem::size_of::<MaskInst>() as u64);
        let probes = buffer("probes", MAX_PROBES * 16, U::STORAGE | U::COPY_DST);
        let stats = buffer("stats", MAX_PROBES * 8, U::STORAGE | U::COPY_SRC);
        let infos = buffer("infos", MAX_PASSES * INFO_STRIDE, U::UNIFORM | U::COPY_DST);

        let tex2d = |label: &str, size: u32, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let atlas = tex2d("glyphs", ATLAS_SIZE, wgpu::TextureFormat::R8Unorm);
        let sprites = tex2d("sprites", SPRITE_ATLAS_SIZE, wgpu::TextureFormat::Rgba8Unorm);
        let atlas_group = Self::atlas_group(&device, &atlas_layout, &atlas, &sprites);

        let shape_group = Self::group4(&device, &shape_layout, &globals, &masks, &sampler, &[&shapes]);
        let glass_stride = (std::mem::size_of::<GlassInst>() as u64)
            .next_multiple_of(device.limits().min_uniform_buffer_offset_alignment as u64);
        let glass_uniform = Self::make_glass_uniform(&device, 64 * glass_stride);
        let glass_group = Self::glass_group(
            &device,
            &glass_layout,
            &globals,
            &masks,
            &sampler,
            &[&glasses, &gshapes],
            &glass_uniform,
        );

        let readbacks = (0..3)
            .map(|_| Readback {
                buffer: buffer("stats readback", MAX_PROBES * 8, U::COPY_DST | U::MAP_READ),
                keys: Vec::new(),
                state: Arc::new(AtomicU8::new(0)),
            })
            .collect();

        let timing = device.features().contains(wgpu::Features::TIMESTAMP_QUERY).then(|| Timing {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("timing"),
                ty: wgpu::QueryType::Timestamp,
                count: 2 * TIMED_PASSES as u32,
            }),
            resolve: buffer("timing", 16 * TIMED_PASSES as u64, U::QUERY_RESOLVE | U::COPY_SRC),
            read: buffer("timing read", 16 * TIMED_PASSES as u64, U::COPY_DST | U::MAP_READ),
            state: Arc::new(AtomicU8::new(0)),
            period: queue.get_timestamp_period(),
            large: false,
            parts: Vec::new(),
        });

        let mut r = Self {
            device,
            queue,
            shape_pipe,
            glass_pipe,
            half_pipe,
            wave_pipe,
            wave_buf,
            wave_group,
            blur_pipe,
            copy_pipe,
            present_pipe,
            shape_pipe_l,
            glass_pipe_l,
            wave_pipe_l,
            clear_pipe_l,
            over_pipe,
            shape_pipe_out,
            scene_stale: false,
            refresh: false,
            held: false,
            layer_canvases: Vec::new(),
            group_slots: Vec::new(),
            stale: Vec::new(),
            frame: 0,
            stats_pipe,
            shape_layout,
            glass_layout,
            backdrop_layout,
            blur_layout,
            image_layout,
            stats_layout,
            sampler,
            globals,
            shapes,
            glasses,
            gshapes,
            masks,
            shape_group,
            glass_group,
            glass_uniform,
            glass_stride,
            glass_bytes: Vec::new(),
            atlas,
            atlas_size: ATLAS_SIZE,
            sprites,
            atlas_layout,
            atlas_group,
            images: HashMap::new(),
            image_gen: HashMap::new(),
            next_image: 0,
            targets: None,
            probes,
            stats,
            infos,
            readbacks,
            timing,
            #[cfg(target_vendor = "apple")]
            metal_timer: Default::default(),
            grid: Grid::default(),
            damage: Damage::default(),
            full_redraw: std::env::var_os("RUST_GLASS_FULL_REDRAW").is_some_and(|v| v != "0"),
            pass_log: pass_log_enabled(),
            wall_key: 0,
            wall_seen: 0,
            no_wall: std::env::var_os("RUST_GLASS_NO_WALL").is_some_and(|v| v != "0"),
            half: !std::env::var_os("RUST_GLASS_NO_HALF").is_some_and(|v| v != "0"),
            glass_scratch: Vec::new(),
            half_shapes: Vec::new(),
            plan: Plan::default(),
            scratch: Scratch::default(),
            stats_out: Vec::new(),
            quality: Quality::Auto,
            auto: AutoQuality::default(),
            frame_stats: FrameStats::default(),
        };
        r.add_image(1, 1, &[255; 4]);
        r
    }

    fn atlas_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        atlas: &wgpu::Texture,
        sprites: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atlas"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&sprites.create_view(&Default::default())),
                },
            ],
        })
    }

    fn make_glass_uniform(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass uniform"),
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// The bind group of the glass pipelines: [`Self::group4`] and the glass
    /// of the draw, as a uniform at a dynamic offset.
    fn glass_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        masks: &Growable,
        sampler: &wgpu::Sampler,
        rest: &[&Growable],
        uniform: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: masks.buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ];
        for (i, b) in rest.iter().enumerate() {
            entries
                .push(wgpu::BindGroupEntry { binding: 3 + i as u32, resource: b.buffer.as_entire_binding() });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: 5,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: uniform,
                offset: 0,
                size: std::num::NonZeroU64::new(std::mem::size_of::<GlassInst>() as u64),
            }),
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
    }

    fn group4(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        masks: &Growable,
        sampler: &wgpu::Sampler,
        rest: &[&Growable],
    ) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: masks.buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ];
        for (i, b) in rest.iter().enumerate() {
            entries
                .push(wgpu::BindGroupEntry { binding: 3 + i as u32, resource: b.buffer.as_entire_binding() });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
    }

    /// Upload an RGBA8 image (not premultiplied).
    pub fn add_image(&mut self, w: u32, h: u32, rgba: &[u8]) -> ImageId {
        self.add_image_with_mipmaps(w, h, rgba, true)
    }

    /// Upload a dynamic RGBA8 image without CPU mipmaps.
    pub fn add_dynamic_image(&mut self, w: u32, h: u32, rgba: &[u8]) -> ImageId {
        self.add_image_with_mipmaps(w, h, rgba, false)
    }

    /// Update an existing GPU image in place, recreating only if dimensions changed.
    pub fn update_image(&mut self, id: ImageId, w: u32, h: u32, rgba: &[u8]) {
        if id.0 == 0 {
            return;
        }
        assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4, "image data does not match its size");
        let Some((tex, _)) = self.images.get(&id.0) else {
            return;
        };
        let size = tex.size();
        let mip_count = tex.mip_level_count();
        if size.width == w && size.height == h {
            self.write_texture(tex, 0, 0, 0, w, h, 4, rgba);
            if mip_count > 1 {
                let (mut lw, mut lh) = (w, h);
                let mut level: Vec<u8> = Vec::new();
                for m in 1..mip_count {
                    let src: &[u8] = if m == 1 { rgba } else { &level };
                    let (nw, nh, next) = halve(src, lw, lh);
                    self.write_texture(tex, m, 0, 0, nw, nh, 4, &next);
                    (lw, lh, level) = (nw, nh, next);
                }
            }
        } else {
            let entry = self.create_image_entry(w, h, rgba, mip_count > 1);
            self.images.insert(id.0, entry);
        }
        // What shows it is drawn again, as the damage tracker sees the
        // image as a new one; the rest of the window stays. Drawing it all
        // again made every frame of a live camera or a photo being adjusted
        // a whole window with every glass capturing again.
        let g = self.image_gen.entry(id.0).or_insert(0);
        *g = g.wrapping_add(1);
    }

    fn add_image_with_mipmaps(&mut self, w: u32, h: u32, rgba: &[u8], mipmaps: bool) -> ImageId {
        let entry = self.create_image_entry(w, h, rgba, mipmaps);
        let id = self.next_image;
        self.next_image += 1;
        self.images.insert(id, entry);
        ImageId(id)
    }

    fn create_image_entry(
        &self,
        w: u32,
        h: u32,
        rgba: &[u8],
        mipmaps: bool,
    ) -> (wgpu::Texture, wgpu::BindGroup) {
        assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4, "image data does not match its size");
        let levels = if mipmaps { 32 - w.max(h).max(1).leading_zeros() } else { 1 };
        let t = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.write_texture(&t, 0, 0, 0, w, h, 4, rgba);
        // Smaller versions, so scaled down images stay smooth.
        if levels > 1 {
            let (mut lw, mut lh) = (w, h);
            let mut level: Vec<u8> = Vec::new();
            for m in 1..levels {
                let src: &[u8] = if m == 1 { rgba } else { &level };
                let (nw, nh, next) = halve(src, lw, lh);
                self.write_texture(&t, m, 0, 0, nw, nh, 4, &next);
                (lw, lh, level) = (nw, nh, next);
            }
        }
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("image"),
            layout: &self.image_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&t.create_view(&Default::default())),
            }],
        });
        (t, group)
    }

    pub fn remove_image(&mut self, id: ImageId) {
        if id.0 != 0 {
            self.images.remove(&id.0);
            self.image_gen.remove(&id.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_texture(
        &self,
        t: &wgpu::Texture,
        mip: u32,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        bpp: u32,
        data: &[u8],
    ) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: t,
                mip_level: mip,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * bpp), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    /// Uploads new glyphs, and follows the atlas when it grew or was emptied.
    ///
    /// An emptied atlas does not draw the window again: what is drawn this
    /// frame is rasterized again and its shapes carry their new places in the
    /// atlas, which the damage tracker sees, while what was drawn before
    /// stays in the scene as it was. Drawing it all again made every frame of
    /// a menu whose rows scale and sharpen (each step a new size of each
    /// glyph and icon, which filled the room of paths every few frames) a
    /// whole window with every glass capturing again.
    pub fn upload_atlas(&mut self, text: &mut TextEngine) {
        if std::mem::take(&mut text.atlas_reset) {
            crate::systrace::begin(c"atlas reset");
            crate::systrace::end();
            if pass_log_enabled() {
                eprintln!("  atlas reset");
            }
        }
        if text.atlas_size != self.atlas_size {
            self.grow_atlas(text.atlas_size);
        }
        for u in text.uploads.drain(..) {
            let (t, bpp) = if u.color { (&self.sprites, 4) } else { (&self.atlas, 1) };
            let mut data = u.data;
            if u.color {
                // The sampler interpolates, so store premultiplied.
                for p in data.as_chunks_mut::<4>().0 {
                    let a = p[3] as u32;
                    for c in &mut p[..3] {
                        *c = (*c as u32 * a / 255) as u8;
                    }
                }
            }
            self.write_texture(t, 0, u.x, u.y, u.w, u.h, bpp, &data);
        }
    }

    /// Makes a larger glyph atlas that keeps the glyphs of the old one.
    fn grow_atlas(&mut self, size: u32) {
        let atlas = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyphs"),
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let old = self.atlas_size.min(size);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_texture(
            self.atlas.as_image_copy(),
            atlas.as_image_copy(),
            wgpu::Extent3d { width: old, height: old, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        self.atlas_group = Self::atlas_group(&self.device, &self.atlas_layout, &atlas, &self.sprites);
        self.atlas = atlas;
        self.atlas_size = size;
        log::debug!("glyph atlas grown to {size} x {size}");
    }

    fn ensure_targets(&mut self, w: u32, h: u32) {
        if self.targets.as_ref().is_some_and(|t| t.size == (w, h)) {
            return;
        }
        let tex = (w.next_multiple_of(PAD), h.next_multiple_of(PAD));
        let scene = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene"),
            size: wgpu::Extent3d { width: tex.0, height: tex.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let scene_view = scene.create_view(&Default::default());
        let present_group = self.blur_group(&scene_view);
        let half = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("half"),
            size: wgpu::Extent3d { width: tex.0 / 2, height: tex.1 / 2, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HALF_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let half_view = half.create_view(&Default::default());
        let half_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("half"),
            layout: &self.image_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&half_view),
            }],
        });
        // New textures hold nothing yet, and cached layers are made again at
        // the new size.
        self.layer_canvases.clear();
        self.invalidate(c"new targets");
        self.targets = Some(Targets {
            size: (w, h),
            tex,
            scene,
            scene_view,
            present_group,
            half_view,
            half_group,
            levels: Vec::new(),
            wall: None,
        });
        // The backdrops of the first passes with glass, made now rather than
        // the first time a screen needs one: made in the middle of a page
        // sliding in, one stalled that frame by 30 ms on a desktop.
        for pass in 1..=READY_LEVELS {
            self.ensure_level(None, pass);
        }
        // And two cached layers with theirs: the first page that slides in
        // would otherwise make them mid-transition.
        for _ in 0..2 {
            let canvas = self.make_canvas(u64::MAX, 0);
            self.layer_canvases.push(canvas);
        }
    }

    fn blur_group(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.blur_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    /// Makes the backdrop of pass `pass` of the window (`None`) or of a
    /// cached layer. Each pass with glass keeps its own, so glass that reads
    /// nothing new keeps what it captured before.
    fn ensure_level(&mut self, canvas: Option<usize>, pass: usize) {
        let levels = match canvas {
            Some(c) => &self.layer_canvases[c].levels,
            None => &self.targets.as_ref().expect("targets exist").levels,
        };
        if levels.get(pass).is_some_and(Option::is_some) {
            return;
        }
        let tex = self.targets.as_ref().expect("targets exist").tex;
        let level = self.make_level(tex.0, tex.1);
        let levels = match canvas {
            Some(c) => &mut self.layer_canvases[c].levels,
            None => &mut self.targets.as_mut().expect("targets exist").levels,
        };
        while levels.len() <= pass {
            levels.push(None);
        }
        // The new backdrop holds nothing: it has no owner, so its glass
        // captures.
        levels[pass] = Some(level);
    }

    /// A backdrop `w` by `h` pixels with its blur chain.
    fn make_level(&self, w: u32, h: u32) -> Level {
        let d = &self.device;
        let backdrop = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("backdrop"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let full = backdrop.create_view(&Default::default());
        let mip_views: Vec<_> = (0..MIPS)
            .map(|i| {
                backdrop.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: i,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let mip_groups = mip_views.iter().map(|v| self.blur_group(v)).collect();
        let glass_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop"),
            layout: &self.backdrop_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&full),
            }],
        });
        let stats_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stats"),
            layout: &self.stats_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.probes.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.stats.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&full) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.infos,
                        offset: 0,
                        size: std::num::NonZeroU64::new(std::mem::size_of::<StatInfo>() as u64),
                    }),
                },
            ],
        });
        Level { backdrop, mip_views, mip_groups, glass_group, stats_group, owner: NO_OWNER }
    }

    /// Split the command list into passes, see the module docs.
    ///
    /// Every command gets the earliest pass that still draws it after everything
    /// it overlaps. Glass additionally needs a pass after the content it covers,
    /// so that content is part of its capture. Overlap is tracked on a coarse
    /// tile grid, which keeps planning linear in the painted area.
    #[cfg(test)]
    fn plan(data: &DrawData, screen: Px, grid: &mut Grid) -> Plan {
        let mut plan = Plan::default();
        Self::plan_into(data, screen, grid, &mut plan);
        // As in a frame where the wallpaper changes: every glass captures.
        for p in &mut plan.passes {
            for u in &mut p.glass {
                u.wall = false;
            }
        }
        plan
    }

    /// What the blurred wallpaper holds: the clear colour, the scale, the
    /// size and the wallpaper's shapes with their images.
    fn wall_key(data: &DrawData, plan: &Plan, tex: (u32, u32), gens: &HashMap<u32, u32>) -> u64 {
        let mut h = hash_bytes(0x7761_6c6c, bytemuck::cast_slice(&data.clear));
        h = hash_bytes(h, bytemuck::bytes_of(&[data.ppp, tex.0 as f32, tex.1 as f32]));
        if let Some(p0) = plan.passes.first() {
            for item in &p0.items {
                if let Item::Shapes { start, end, image } = *item {
                    let end = end.min(plan.background);
                    if start < end {
                        let g = u64::from(gens.get(&image.0).copied().unwrap_or(0)) << 40;
                        h = hash_bytes(h ^ image.0 as u64 ^ g, bytemuck::cast_slice(&plan.shapes[start as usize..end as usize]));
                    }
                }
            }
        }
        h | 1
    }

    /// Plans into `plan`, reusing what it holds from the last frame.
    fn plan_into(data: &DrawData, screen: Px, grid: &mut Grid, plan: &mut Plan) {
        grid.reset(screen);
        let Plan { background, passes, shapes, pass_shapes, spare } = plan;
        *background = 0;
        for mut p in passes.drain(..) {
            p.items.clear();
            p.glass.clear();
            spare.push(p);
        }
        shapes.clear();
        for s in pass_shapes.iter_mut() {
            s.clear();
        }
        let grow = |n: usize,
                    passes: &mut Vec<Pass>,
                    spare: &mut Vec<Pass>,
                    pass_shapes: &mut Vec<Vec<ShapeInst>>| {
            while passes.len() <= n {
                passes.push(spare.pop().unwrap_or_default());
            }
            while pass_shapes.len() <= n {
                pass_shapes.push(Vec::new());
            }
        };
        grow(0, passes, spare, pass_shapes);
        for cmd in &data.cmds {
            match *cmd {
                Cmd::Shapes { start, end, image } => {
                    for (i, s) in data.shapes[start as usize..end as usize].iter().enumerate() {
                        let r = shape_extent(s).intersect(&Px::new(s.clip)).intersect(&screen);
                        if r.empty() {
                            continue;
                        }
                        let (drawn, shade) = grid.query(&r);
                        let level = drawn.saturating_sub(1).max(shade);
                        grid.mark(&r, level + 1);
                        if start + i as u32 >= data.background {
                            grid.content_at(&r, level);
                        } else {
                            *background += 1;
                        }
                        grow(level as usize, passes, spare, pass_shapes);
                        let list = &mut pass_shapes[level as usize];
                        let at = list.len() as u32;
                        list.push(*s);
                        let pass = &mut passes[level as usize];
                        match pass.items.last_mut() {
                            Some(Item::Shapes { end, image: im, .. }) if *im == image => *end = at + 1,
                            _ => pass.items.push(Item::Shapes { start: at, end: at + 1, image }),
                        }
                    }
                }
                Cmd::Glass { index, probe } => {
                    let g = &data.glasses[index as usize];
                    let body = glass_body(data, g);
                    let clip = Px::new(g.clip).intersect(&screen);
                    let b = body.grow(1.0).intersect(&clip);
                    let drawn = Px::new(g.bounds).intersect(&clip);
                    if b.empty() || drawn.empty() {
                        continue;
                    }
                    let (drawn_level, shade) = grid.query(&b);
                    let level = drawn_level.max(shade).max(1).min(MAX_PASSES as u8 - 1);
                    // Later shapes stay on top of the visible part of the shadow.
                    let mut sh = body.grow(g.shadow_radius * 0.55);
                    sh.y1 += g.shadow_y;
                    grid.shade(&sh.intersect(&clip), level);
                    grid.mark(&b, level + 1);
                    grid.content_at(&drawn, level);
                    grow(level as usize, passes, spare, pass_shapes);
                    let pass = &mut passes[level as usize];
                    pass.items.push(Item::Glass(index));
                    let (mut lod, reach) = glass_reach(g, &b, probe != u32::MAX, data.ppp);
                    let mut reads = b.grow(reach).intersect(&screen);
                    // Glass that will move over `hint` captures all of it at
                    // once, blurred to the last level, and keeps it while what
                    // is under it holds still.
                    let hint = data.hints.get(index as usize).map_or(Px::NONE, |h| Px::new(*h));
                    if !hint.empty() && hints_enabled() {
                        let most = reach - 4.0 * (1u32 << lod) as f32 + 4.0 * (1u32 << (MIPS - 1)) as f32;
                        reads = reads.union(&hint.grow(most).intersect(&clip)).intersect(&screen);
                        lod = MIPS - 1;
                    }
                    let first = first_level(g, data.probes.get(probe as usize).map(|p| p.1));
                    pass.glass.push(GlassUse { index, probe, drawn, reads, lod, first, wall: false });
                }
            }
        }
        // Glass that sees only the wallpaper, nothing drawn before its own
        // pass, reads the wallpaper blurred once ([`Renderer::wall`]).
        for (level, pass) in passes.iter_mut().enumerate() {
            for u in &mut pass.glass {
                let g = &data.glasses[u.index as usize];
                // With a margin for the blur chain, which pulls in a little of
                // what lies past a capture: what is there must be wallpaper too.
                let near = u.reads.grow(3.0 * (1u32 << u.lod) as f32);
                u.wall = g.shape_count > 0 && grid.first_content(&near) as usize >= level;
            }
        }
        for (pass, list) in passes.iter_mut().zip(pass_shapes.iter()) {
            let base = shapes.len() as u32;
            shapes.extend_from_slice(list);
            for i in &mut pass.items {
                if let Item::Shapes { start, end, .. } = i {
                    *start += base;
                    *end += base;
                }
            }
        }
    }

    /// Collect finished backdrop measurements: (key, mean, deviation).
    pub fn poll_stats(&mut self) -> &[(u64, f32, f32)] {
        let _ = self.device.poll(wgpu::PollType::Poll);
        let mut out = std::mem::take(&mut self.stats_out);
        out.clear();
        for r in &mut self.readbacks {
            match r.state.load(Ordering::Acquire) {
                2 => {
                    if let Ok(view) = r.buffer.slice(..).get_mapped_range() {
                        let v: &[[f32; 2]] = bytemuck::cast_slice(&view);
                        out.extend(r.keys.iter().zip(v).map(|(k, s)| (*k, s[0], s[1])));
                    }
                    r.buffer.unmap();
                    r.state.store(0, Ordering::Release);
                }
                3 => r.state.store(0, Ordering::Release),
                _ => {}
            }
        }
        let mut timed = None;
        if let Some(t) = &self.timing
            && t.state.load(Ordering::Acquire) == 2
        {
            if let Ok(view) = t.read.slice(..).get_mapped_range() {
                let v: &[u64] = bytemuck::cast_slice(&view);
                let (mut first, mut last) = (u64::MAX, 0u64);
                let mut parts = [0.0f32; 6];
                let mut levels = [0.0f32; 8];
                for (k, &part) in t.parts.iter().enumerate() {
                    let (b, e) = (v[2 * k], v[2 * k + 1]);
                    if e > b {
                        first = first.min(b);
                        last = last.max(e);
                        let ms = (e - b) as f32 * t.period / 1e6;
                        parts[(part & 7) as usize] += ms;
                        if part & 7 == GpuPart::Scene as u8 {
                            levels[(part >> 3) as usize] += ms;
                        }
                    }
                }
                if last > first {
                    timed = Some(((last - first) as f32 * t.period / 1e6, t.large));
                    self.frame_stats.gpu_parts = parts;
                    self.frame_stats.gpu_levels = levels;
                }
            }
            t.read.unmap();
            t.state.store(0, Ordering::Release);
        }
        #[cfg(target_vendor = "apple")]
        if self.timing.is_none() {
            timed = self.metal_timer.take();
        }
        if let Some((ms, large)) = timed {
            let s = &mut self.frame_stats.gpu_ms;
            *s = Some(s.map_or(ms, |old| old * 0.9 + ms * 0.1));
            self.frame_stats.gpu_ms_last = Some(ms);
            // A frame that redrew a small part says little about the rest.
            if self.quality == Quality::Auto && large && self.auto.feed(ms) {
                for c in &mut self.layer_canvases {
                    c.damage.valid = false;
                }
                self.damage.valid = false;
                log::debug!("quality step {} after a frame of {ms:.1} ms", self.auto.step);
            }
        }
        self.stats_out = out;
        &self.stats_out
    }

    /// Draws every frame in full when `on`, as `RUST_GLASS_FULL_REDRAW=1`
    /// does, so frame timings measure the whole window.
    pub fn set_full_redraw(&mut self, on: bool) {
        self.full_redraw = on;
    }

    /// Measurements are still in flight.
    /// Draws the inside of large blurred glass at half resolution when `on`,
    /// the default.
    pub fn set_half_resolution(&mut self, on: bool) {
        if self.half != on {
            self.half = on;
            self.invalidate(c"half resolution");
        }
    }

    /// Returns `true` when the last frame went straight to the surface, so
    /// the next one would be drawn in full. A window that is about to go idle
    /// calls [`Self::refresh_scene`] and draws one more frame, so a tap that
    /// follows changes only what it touches.
    pub fn scene_stale(&self) -> bool {
        self.scene_stale
    }

    /// Draws the next frame through the scene, making it current again.
    pub fn refresh_scene(&mut self) {
        self.refresh = true;
    }

    /// Sets how far glass may be simplified to keep up.
    pub fn set_quality(&mut self, quality: Quality) {
        if self.quality != quality {
            if self.quality.step() != quality.step() || quality == Quality::Auto {
                self.invalidate(c"quality");
            }
            self.quality = quality;
            self.auto = AutoQuality::default();
        }
    }

    /// The quality step in use: 0 full, 1 reduced, 2 low.
    fn quality_step(&self) -> u32 {
        if self.quality == Quality::Auto { self.auto.step } else { self.quality.step() }
    }

    pub fn stats_pending(&self) -> bool {
        self.readbacks.iter().any(|r| r.state.load(Ordering::Acquire) != 0)
    }

    pub fn render(&mut self, data: &mut DrawData, target: &wgpu::TextureView, w: u32, h: u32) {
        // On Vulkan (seen on an AMD RX 6800M; DX12 is fine) the first frame
        // drawn into newly made targets loses its scene draws when no glass
        // reads the scene before it: the clear shows, the shapes do not. Every
        // later frame is fine, so a new target is drawn twice. This costs one
        // frame's work at start and on resize. The cause is not found yet.
        if self.targets.as_ref().is_none_or(|t| t.size != (w, h)) {
            self.render_frame(data, target, w, h);
            self.invalidate(c"new size");
        }
        self.render_frame(data, target, w, h);
    }

    /// Whether the last frame left a backdrop to be captured in another.
    pub(crate) fn take_held(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    /// Makes one backdrop the window will want, while nothing is drawn.
    /// Returns `true` when it made one, so the host calls it again later.
    pub(crate) fn warm_up(&mut self) -> bool {
        let Some(t) = &self.targets else { return false };
        let Some(pass) = (1..=WARM_LEVELS).find(|&p| t.levels.get(p).is_none_or(Option::is_none)) else {
            return false;
        };
        self.ensure_level(None, pass);
        true
    }

    /// Makes every canvas draw its next frame in full.
    fn invalidate(&mut self, why: &std::ffi::CStr) {
        crate::systrace::begin(why);
        crate::systrace::end();
        self.wall_key = 0;
        self.damage.valid = false;
        for c in &mut self.layer_canvases {
            c.damage.valid = false;
        }
    }

    /// The canvas that holds cached layer `id`: its own from the last time,
    /// else one no layer used in the last frame, else a new one.
    fn canvas_for(&mut self, id: u64) -> usize {
        let frame = self.frame;
        if let Some(i) = self.layer_canvases.iter().position(|c| c.id == id) {
            self.layer_canvases[i].used = frame;
            return i;
        }
        let i = match self.layer_canvases.iter().position(|c| c.used + 1 < frame) {
            Some(i) => i,
            None => {
                let canvas = self.make_canvas(id, frame);
                self.layer_canvases.push(canvas);
                self.layer_canvases.len() - 1
            }
        };
        let c = &mut self.layer_canvases[i];
        c.id = id;
        c.used = frame;
        c.damage.valid = false;
        i
    }

    /// A cached layer's texture, with the backdrops of its first passes.
    fn make_canvas(&self, id: u64, frame: u64) -> LayerCanvas {
        let tex = self.targets.as_ref().expect("targets exist").tex;
        let t = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cached layer"),
            size: wgpu::Extent3d { width: tex.0, height: tex.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LAYER_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = t.create_view(&Default::default());
        let image_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cached layer"),
            layout: &self.image_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let copy_group = self.blur_group(&view);
        let mut levels: Vec<Option<Level>> = (0..=READY_LEVELS).map(|_| None).collect();
        for level in levels.iter_mut().skip(1) {
            *level = Some(self.make_level(tex.0, tex.1));
        }
        LayerCanvas {
            id,
            tex: t,
            view,
            image_group,
            copy_group,
            damage: Damage::default(),
            levels,
            generation: 0,
            used: frame,
        }
    }

    fn render_frame(&mut self, data: &mut DrawData, target: &wgpu::TextureView, w: u32, h: u32) {
        self.set_quality(data.quality);
        self.ensure_targets(w, h);
        self.frame += 1;
        let tex = self.targets.as_ref().unwrap().tex;
        let timed = self.timing.as_ref().is_some_and(|t| t.state.load(Ordering::Acquire) == 0);
        let mut run = FrameRun {
            stats: FrameStats {
                gpu_ms: self.frame_stats.gpu_ms,
                gpu_ms_last: self.frame_stats.gpu_ms_last,
                gpu_parts: self.frame_stats.gpu_parts,
                gpu_levels: self.frame_stats.gpu_levels,
                quality: Quality::from_step(self.quality_step()),
                glasses: data.glasses.len() as u32,
                ..Default::default()
            },
            timed,
            parts: Vec::new(),
            large: false,
        };
        // The cached layers first, each into its texture where it changed.
        let mut slots = std::mem::take(&mut self.group_slots);
        slots.clear();
        for g in &data.groups {
            slots.push(self.canvas_for(g.id));
        }
        for (g, &slot) in data.groups.iter().zip(&slots) {
            run.stats.glasses += g.data.glasses.len() as u32;
            if self.render_canvas(Some(slot), &g.data, &slots, &mut run, None) {
                let c = &mut self.layer_canvases[slot];
                c.generation = c.generation.wrapping_add(1);
            }
        }
        // Each is composited by one shape the size of its texture. The shape
        // changes with what the layer holds, so the window sees it change.
        for s in data.shapes.iter_mut().filter(|s| s.kind == LAYER || s.kind == GENIE) {
            let Some(&slot) = slots.get(s.stroke as usize) else { continue };
            if s.kind == GENIE {
                s.pad = (self.layer_canvases[slot].generation % 1_000_000) as f32;
                continue;
            }
            let (x, y) = (s.rect[0], s.rect[1]);
            let k = if s.radius[0] > 0.0 { s.radius[0] } else { 1.0 };
            let c = s.uv;
            if c[2] > c[0] && c[3] > c[1] {
                // Only the part asked for, where it lands once scaled.
                s.rect = [x + c[0] * k, y + c[1] * k, x + c[2] * k, y + c[3] * k];
                let (tw, th) = (tex.0 as f32, tex.1 as f32);
                s.uv = [c[0] / tw, c[1] / th, c[2] / tw, c[3] / th];
            } else {
                s.rect = [x, y, x + tex.0 as f32 * k, y + tex.1 as f32 * k];
                s.uv = [0.0, 0.0, 1.0, 1.0];
            }
            s.pad = (self.layer_canvases[slot].generation % 1_000_000) as f32;
        }
        self.render_canvas(None, data, &slots, &mut run, Some(target));
        self.group_slots = slots;
        self.frame_stats = run.stats;
    }

    /// Draws `data` into a canvas: the window's scene, presented to `target`,
    /// or with `canvas` the texture of that cached layer. Only what changed
    /// is drawn. Returns `true` when it drew anything.
    fn render_canvas(
        &mut self,
        canvas: Option<usize>,
        data: &DrawData,
        slots: &[usize],
        run: &mut FrameRun,
        target: Option<&wgpu::TextureView>,
    ) -> bool {
        let layer = canvas.is_some();
        let owner = canvas.map_or(0, |c| c as u32 + 1);
        let (dev, q) = (self.device.clone(), self.queue.clone());
        let (w, h) = self.targets.as_ref().unwrap().size;
        let tex = self.targets.as_ref().unwrap().tex;
        let screen = Px { x0: 0.0, y0: 0.0, x1: tex.0 as f32, y1: tex.1 as f32 };
        let mut grid = std::mem::take(&mut self.grid);
        let mut plan = std::mem::take(&mut self.plan);
        crate::systrace::begin(c"rg plan");
        Self::plan_into(data, screen, &mut grid, &mut plan);
        crate::systrace::end();
        self.grid = grid;
        // Glass that sees only the wallpaper samples it blurred once, made
        // when the wallpaper changes and used while it holds still. While it
        // changes (it fades during a page move) every glass captures.
        let mut wall_draw = false;
        let wall_key = if layer || self.no_wall { 0 } else { Self::wall_key(data, &plan, tex, &self.image_gen) };
        if !layer && !self.no_wall {
            let stable = wall_key == self.wall_seen;
            self.wall_seen = wall_key;
            let wanted = stable && plan.passes.iter().any(|p| p.glass.iter().any(|u| u.wall));
            if wanted && self.wall_key != wall_key {
                wall_draw = true;
                self.wall_key = wall_key;
            }
            if !wanted {
                for p in &mut plan.passes {
                    for u in &mut p.glass {
                        u.wall = false;
                    }
                }
            }
        } else {
            for p in &mut plan.passes {
                for u in &mut p.glass {
                    u.wall = false;
                }
            }
        }
        if wall_draw && self.targets.as_ref().is_some_and(|t| t.wall.is_none()) {
            let level = self.make_level(tex.0, tex.1);
            self.targets.as_mut().unwrap().wall = Some(level);
        }
        // Backdrops for the passes with glass. A new one has no owner, so
        // its glass captures.
        for (pi, pass) in plan.passes.iter().enumerate() {
            if !pass.glass.is_empty() {
                self.ensure_level(canvas, pi);
            }
        }
        let mut damage = match canvas {
            Some(c) => std::mem::take(&mut self.layer_canvases[c].damage),
            None => std::mem::take(&mut self.damage),
        };
        if self.full_redraw {
            damage.valid = false;
        }
        if self.pass_log {
            eprintln!(
                "{} valid {} slot-id {:x}",
                canvas.map_or("window".to_string(), |c| format!("layer{c}")),
                damage.valid,
                canvas.map_or(0, |c| self.layer_canvases[c].id)
            );
        }
        // A backdrop made since the last frame holds nothing: its glass
        // captures.
        let mut stale = std::mem::take(&mut self.stale);
        stale.clear();
        {
            let levels = match canvas {
                Some(c) => &self.layer_canvases[c].levels,
                None => &self.targets.as_ref().unwrap().levels,
            };
            stale.extend(
                (0..plan.passes.len())
                    .map(|pi| levels.get(pi).and_then(Option::as_ref).is_some_and(|l| l.owner != owner)),
            );
        }
        crate::systrace::begin(c"rg damage");
        let area = match damage.find(data, &plan, screen, &stale, &self.image_gen) {
            Some(f) => f.area,
            None => Px { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 },
        };
        crate::systrace::end();
        if crate::systrace::enabled()
            && let Ok(c) = std::ffi::CString::new(format!(
                "{} area {:.0}x{:.0}+{:.0}+{:.0} passes {}",
                canvas.map_or("window".to_string(), |c| format!("layer{c}")),
                area.x1 - area.x0,
                area.y1 - area.y0,
                area.x0,
                area.y0,
                plan.passes.len()
            ))
        {
            crate::systrace::begin(&c);
            crate::systrace::end();
        }
        self.stale = stale;
        let dirty = std::mem::take(&mut damage.dirty);
        self.held |= damage.held.iter().any(|&h| h);
        run.stats.held += damage.held.iter().filter(|&&h| h).count() as u32;
        let nothing = area.empty();
        // A cached layer where nothing changed keeps its texture as it is.
        if nothing && layer {
            damage.dirty = dirty;
            if let Some(c) = canvas {
                self.layer_canvases[c].damage = damage;
            }
            self.plan = plan;
            return false;
        }
        let mut sc = std::mem::take(&mut self.scratch);
        let whole =
            !nothing && area.x0 <= 0.0 && area.y0 <= 0.0 && area.x1 >= screen.x1 && area.y1 >= screen.y1;
        let rect_shape = |r: Px, c: [f32; 4]| ShapeInst {
            rect: [r.x0, r.y0, r.x1, r.y1],
            uv: [0.0; 4],
            color: c,
            color2: c,
            radius: [0.0; 2],
            stroke: 0.0,
            soft: 0.0,
            clip: [r.x0, r.y0, r.x1, r.y1],
            kind: 0,
            mask: 0,
            power: 2.0,
            pad: 0.0,
        };
        let opaque = [data.clear[0], data.clear[1], data.clear[2], 1.0];
        // A part of the window is cleared by a rectangle in the clear color,
        // drawn first in the first pass. A cached layer is cleared to nothing.
        let clear = (!whole && !nothing).then(|| {
            plan.shapes.push(rect_shape(area.grow(4.0), if layer { [0.0; 4] } else { opaque }));
            plan.shapes.len() as u32 - 1
        });
        // What the glass of a cached layer sees under it: the clear color
        // and the wallpaper, drawn into its captures before the layer.
        let under = plan.shapes.len() as u32;
        if layer {
            plan.shapes.push(rect_shape(screen, opaque));
            plan.shapes.extend(data.under.iter().map(|u| u.0));
        }

        // The insides drawn at half resolution, each composited by a shape.
        let mut glasses = std::mem::take(&mut self.glass_scratch);
        glasses.clear();
        glasses.extend_from_slice(&data.glasses);
        let mut half_shapes = std::mem::take(&mut self.half_shapes);
        half_shapes.clear();
        half_shapes.resize(glasses.len(), u32::MAX);
        // Below full quality glass casts no shadow, so each element covers
        // only its body. On integrated GPUs glass costs by the pixels it
        // covers more than by its math.
        if self.quality_step() >= 1 {
            for g in glasses.iter_mut() {
                if g.shadow > 0.0 {
                    let body = glass_body(data, g).grow(2.0 + g.fuse * 0.3);
                    let b = Px::new(g.bounds).intersect(&body);
                    g.bounds = [b.x0, b.y0, b.x1, b.y1];
                    g.shadow = 0.0;
                }
            }
        }
        for p in &plan.passes {
            for u in &p.glass {
                let g = &mut glasses[u.index as usize];
                let Some(r) = self.half.then(|| interior(data, g, data.ppp)).flatten() else { continue };
                g.interior = [r.x0, r.y0, r.x1, r.y1];
                half_shapes[u.index as usize] = plan.shapes.len() as u32;
                plan.shapes.push(ShapeInst {
                    rect: [r.x0, r.y0, r.x1, r.y1],
                    uv: [r.x0 / screen.x1, r.y0 / screen.y1, r.x1 / screen.x1, r.y1 / screen.y1],
                    color: [1.0; 4],
                    color2: [1.0; 4],
                    radius: [0.0; 2],
                    stroke: 0.0,
                    soft: 0.0,
                    clip: g.clip,
                    kind: HALF_SHAPE,
                    mask: g.mask,
                    power: 2.0,
                    pad: 0.0,
                });
            }
        }

        // What each pass captures: the reads of its glass that reads again,
        // with the measurements of that glass.
        sc.captures.clear();
        sc.capture_ranges.clear();
        sc.lods.clear();
        sc.probe_list.clear();
        sc.probe_ranges.clear();
        sc.fresh.clear();
        let Scratch { captures, capture_ranges, caps, lods, probe_list, probe_ranges, rects, infos, copied, fresh } =
            &mut sc;
        let mut gi = 0;
        for p in &plan.passes {
            caps.clear();
            let mut lod = 0;
            let first = probe_list.len() as u32;
            for u in &p.glass {
                let again = dirty.get(gi).copied().unwrap_or(false);
                let measure = damage.measure.get(gi).copied().unwrap_or(false);
                gi += 1;
                if nothing {
                    continue;
                }
                if !again {
                    if measure && probe_list.len() < MAX_PROBES as usize {
                        probe_list.push(u.probe);
                    }
                    continue;
                }
                // A cached layer's capture is put together with its
                // wallpaper, so its glass reads from the full size level.
                let first = if layer { 0 } else { u.first.min(u.lod) };
                add_capture(caps, Capture { rect: u.reads.intersect(&area), first, lod: u.lod });
                lod = lod.max(u.lod);
                if u.probe != u32::MAX && probe_list.len() < MAX_PROBES as usize {
                    probe_list.push(u.probe);
                }
            }
            let start = captures.len();
            captures.extend_from_slice(caps);
            let n = p.glass.len();
            fresh.push(!nothing && dirty.get(gi - n..gi).is_some_and(|d| fresh_pass(p, d)));
            capture_ranges.push(start..captures.len());
            lods.push(lod);
            probe_ranges.push(first..probe_list.len() as u32);
        }
        // The measurements of glass on the blurred wallpaper, after those of
        // the passes, read from the wallpaper's own backdrop.
        let wall_probes = {
            let first = probe_list.len() as u32;
            if !nothing {
                for &pr in &damage.wall_probes {
                    if probe_list.len() < MAX_PROBES as usize {
                        probe_list.push(pr);
                    }
                }
            }
            first..probe_list.len() as u32
        };

        if self.pass_log && !nothing && std::env::var_os("RUST_GLASS_OVERDRAW").is_some() {
            // How much each pass draws inside the changed area: shapes by
            // kind and glass, in kilopixels.
            let mut line = String::from("  overdraw");
            for (pi, p) in plan.passes.iter().enumerate() {
                let mut by_kind = [0f32; 16];
                let mut n = 0;
                let mut images = String::new();
                for item in &p.items {
                    if let Item::Shapes { start, end, image } = *item {
                        for sh in &plan.shapes[start as usize..end as usize] {
                            let r = shape_extent(sh).intersect(&Px::new(sh.clip)).intersect(&area);
                            if !r.empty() {
                                by_kind[(sh.kind as usize).min(15)] += r.area() / 1000.0;
                                n += 1;
                                if sh.kind == 3 && r.area() > 100_000.0 {
                                    images += &format!(" img{}:{:.0}x{:.0}", image.0, r.x1 - r.x0, r.y1 - r.y0);
                                }
                            }
                        }
                    }
                }
                let mut gl = 0.0;
                for u in &p.glass {
                    let g = &data.glasses[u.index as usize];
                    let r = Px::new(g.bounds).intersect(&Px::new(g.clip)).intersect(&area);
                    if !r.empty() {
                        gl += r.area() / 1000.0;
                    }
                }
                let kinds: Vec<String> =
                    by_kind.iter().enumerate().filter(|(_, v)| **v > 0.5).map(|(k, v)| format!("k{k}:{v:.0}")).collect();
                line += &format!(" | p{pi} n{n} {} glass{}:{gl:.0}{images}", kinds.join(","), p.glass.len());
            }
            eprintln!("{line}");
        }
        if self.pass_log && !nothing {
            let mut line = format!(
                "{} light {:.4},{:.4} area {:.0}x{:.0}+{:.0}+{:.0}:",
                canvas.map_or("window".to_string(), |c| format!("layer{c}")),
                data.light[0],
                data.light[1],
                area.x1 - area.x0,
                area.y1 - area.y0,
                area.x0,
                area.y0
            );
            let mut gi = 0;
            for (pi, p) in plan.passes.iter().enumerate() {
                let n = p.glass.len();
                let again = dirty.get(gi..gi + n).map_or(0, |d| d.iter().filter(|&&x| x).count());
                gi += n;
                let walls = p.glass.iter().filter(|u| u.wall).count();
                line += &format!(" | p{pi} g{n} w{walls} d{again} lod{}", lods[pi]);
                for c in &captures[capture_ranges[pi].clone()] {
                    line += &format!(" c{:.0}x{:.0}@{}", c.rect.x1 - c.rect.x0, c.rect.y1 - c.rect.y0, c.first);
                }
            }
            eprintln!("{line}");
        }
        let masks_new = self.masks.write(&dev, &q, &data.masks);
        if self.shapes.write(&dev, &q, &plan.shapes) | masks_new {
            self.shape_group = Self::group4(
                &dev,
                &self.shape_layout,
                &self.globals,
                &self.masks,
                &self.sampler,
                &[&self.shapes],
            );
        }
        // Each glass element at its own offset of the uniform buffer.
        let stride = self.glass_stride as usize;
        let mut bytes = std::mem::take(&mut self.glass_bytes);
        bytes.clear();
        bytes.resize(glasses.len() * stride, 0);
        for (i, g) in glasses.iter().enumerate() {
            let b = bytemuck::bytes_of(g);
            bytes[i * stride..i * stride + b.len()].copy_from_slice(b);
        }
        let uniform_grown = bytes.len() as u64 > self.glass_uniform.size();
        if uniform_grown {
            self.glass_uniform = Self::make_glass_uniform(&dev, (bytes.len() as u64).next_power_of_two());
        }
        if !bytes.is_empty() {
            q.write_buffer(&self.glass_uniform, 0, &bytes);
        }
        self.glass_bytes = bytes;
        if self.glasses.write(&dev, &q, &glasses)
            | self.gshapes.write(&dev, &q, &data.gshapes)
            | masks_new
            | uniform_grown
        {
            self.glass_group = Self::glass_group(
                &dev,
                &self.glass_layout,
                &self.globals,
                &self.masks,
                &self.sampler,
                &[&self.glasses, &self.gshapes],
                &self.glass_uniform,
            );
        }
        let glass_at = |index: u32| (index as u64 * self.glass_stride) as u32;
        let t = self.targets.as_ref().unwrap();
        let size = [w as f32, h as f32];
        let tex_size = [t.tex.0 as f32, t.tex.1 as f32];
        // A frame of the window drawn in full without glass, such as one that
        // only composites cached layers, goes straight to the surface: one
        // pass, where the scene and the copy to the surface take two. The
        // scene keeps an older frame, so the next frame is drawn in full.
        let direct = target.filter(|_| {
            !layer && !self.refresh && whole && plan.passes.len() == 1 && plan.passes[0].glass.is_empty()
        });
        q.write_buffer(
            &self.globals,
            0,
            bytemuck::bytes_of(&Globals {
                size,
                // Positions map onto the surface, which is not padded.
                tex_size: if direct.is_some() { size } else { tex_size },
                light: data.light,
                time: data.time,
                ppp: data.ppp,
                quality: self.quality_step() as f32,
                pad: [0.0; 3],
            }),
        );
        if let Some(w) = &data.wave {
            q.write_buffer(&self.wave_buf, 0, bytemuck::bytes_of(w));
        }
        let n_probes = probe_list.len();
        if n_probes > 0 {
            rects.clear();
            rects.extend(probe_list.iter().map(|p| data.probes[*p as usize].1));
            q.write_buffer(&self.probes, 0, bytemuck::cast_slice(rects));
        }

        let passes = if nothing { &[][..] } else { &plan.passes[..] };
        infos.clear();
        // One slot a pass, and one after them for the blurred wallpaper.
        let wall_slot = passes.len().min(MAX_PASSES as usize - 1);
        infos.resize((wall_slot + 1) * INFO_STRIDE as usize, 0);
        for (i, r) in probe_ranges.iter().take(wall_slot).enumerate() {
            let info = StatInfo { tex_size, size, first: r.start, pad: [0; 3] };
            let at = i * INFO_STRIDE as usize;
            infos[at..at + std::mem::size_of::<StatInfo>()].copy_from_slice(bytemuck::bytes_of(&info));
        }
        {
            let info = StatInfo { tex_size, size, first: wall_probes.start, pad: [0; 3] };
            let at = wall_slot * INFO_STRIDE as usize;
            infos[at..at + std::mem::size_of::<StatInfo>()].copy_from_slice(bytemuck::bytes_of(&info));
        }
        if !infos.is_empty() {
            q.write_buffer(&self.infos, 0, infos);
        }

        let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let time_this = self.timing.as_ref().filter(|_| run.timed);
        let fs = &mut run.stats;
        fs.passes += passes.len() as u32;
        fs.shapes += if nothing { 0 } else { plan.shapes.len() as u32 };
        fs.redrawn_px += if nothing { 0 } else { area.area() as u64 };
        run.large |= area.area() >= screen.area() * 0.25;
        fs.whole |= whole && !layer;
        // Everything is drawn inside the changed area only.
        let scissor = {
            let x0 = (area.x0.max(0.0) as u32).min(t.tex.0);
            let y0 = (area.y0.max(0.0) as u32).min(t.tex.1);
            let x1 = (area.x1.max(0.0).ceil() as u32).min(t.tex.0);
            let y1 = (area.y1.max(0.0).ceil() as u32).min(t.tex.1);
            (x0, y0, x1.saturating_sub(x0).max(1), y1.saturating_sub(y0).max(1))
        };
        let lc = canvas.map(|c| &self.layer_canvases[c]);
        let (shape_pipe, glass_pipe, wave_pipe) = if layer {
            (&self.shape_pipe_l, &self.glass_pipe_l, &self.wave_pipe_l)
        } else if direct.is_some() {
            (&self.shape_pipe_out, &self.glass_pipe, &self.wave_pipe)
        } else {
            (&self.shape_pipe, &self.glass_pipe, &self.wave_pipe)
        };
        let scene_view = direct.unwrap_or_else(|| lc.map_or(&t.scene_view, |c| &c.view));
        // The image a shape command binds: an uploaded image, or the texture
        // of a cached layer.
        let image_group = |image: ImageId| -> Option<&wgpu::BindGroup> {
            let g = if image.0 >= LAYER_IMAGE {
                slots.get((image.0 - LAYER_IMAGE) as usize).map(|&s| &self.layer_canvases[s].image_group)
            } else {
                self.images.get(&image.0).map(|e| &e.1)
            };
            g.or_else(|| self.images.get(&0).map(|e| &e.1))
        };
        let wall = t.wall.as_ref();
        fs.wall_glass += plan.passes.iter().map(|p| p.glass.iter().filter(|u| u.wall).count() as u32).sum::<u32>();
        // The wallpaper blurred whole: drawn as the first pass draws it, over
        // the clear colour, and blurred level by level as captures are.
        if let Some(wl) = wall.filter(|_| wall_draw) {
            fs.render_passes += 1;
            let c = data.clear;
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wallpaper"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &wl.mip_views[0],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: c[0] as f64, g: c[1] as f64, b: c[2] as f64, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: stamp(time_this, &mut run.parts, GpuPart::Wallpaper),
                ..Default::default()
            });
            rp.set_pipeline(&self.shape_pipe);
            rp.set_bind_group(0, &self.shape_group, &[]);
            rp.set_bind_group(1, &self.atlas_group, &[]);
            if let Some(p0) = plan.passes.first() {
                for item in &p0.items {
                    if let Item::Shapes { start, end, image } = *item {
                        let end = end.min(plan.background);
                        if start < end
                            && let Some(g) = image_group(image)
                        {
                            rp.set_bind_group(2, g, &[]);
                            rp.draw(0..4, start..end);
                        }
                    }
                }
            }
            drop(rp);
            for lod in 1..MIPS {
                fs.render_passes += 1;
                let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("wallpaper blur"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &wl.mip_views[lod as usize],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    timestamp_writes: stamp(time_this, &mut run.parts, GpuPart::Wallpaper),
                    ..Default::default()
                });
                rp.set_pipeline(&self.blur_pipe);
                rp.set_bind_group(0, &wl.mip_groups[lod as usize - 1], &[]);
                rp.draw(0..3, 0..1);
            }
        }
        if let Some(wl) = wall.filter(|_| !wall_probes.is_empty()) {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.stats_pipe);
            cp.set_bind_group(0, &wl.stats_group, &[(wall_slot as u64 * INFO_STRIDE) as u32]);
            cp.dispatch_workgroups(wall_probes.len() as u32, 1, 1);
        }

        // Pass boundaries are there so that glass can capture what the passes
        // before it drew. A pass whose glass captures nothing this frame (it
        // keeps its backdrop) goes on in the render pass of the one before:
        // the same draws in the same order into the same target, so the same
        // pixels, without the load and store of the whole scene that every
        // render pass costs a tiled GPU, whatever its scissor. Its
        // measurements and its insides at half resolution read only its own
        // backdrop, which this frame leaves as it is, so they are made first.
        let levels_of = lc.map_or(&t.levels, |c| &c.levels);
        let has_caps: Vec<bool> = (0..passes.len())
            .map(|pi| {
                levels_of.get(pi).and_then(Option::as_ref).is_some()
                    && captures[capture_ranges[pi].clone()].iter().any(|c| capture_box(c.rect, t.tex).is_some())
            })
            .collect();
        let half_box = {
            let (hw, hh) = (t.tex.0 / 2, t.tex.1 / 2);
            let x0 = ((area.x0 - 6.0).max(0.0) as u32 / 2).min(hw);
            let y0 = ((area.y0 - 6.0).max(0.0) as u32 / 2).min(hh);
            let x1 = ((area.x1 + 6.0).max(0.0) as u32).div_ceil(2).min(hw);
            let y1 = ((area.y1 + 6.0).max(0.0) as u32).div_ceil(2).min(hh);
            (x1 > x0 && y1 > y0).then_some((x0, y0, x1 - x0, y1 - y0))
        };
        let halves_of: Vec<bool> = passes
            .iter()
            .enumerate()
            .map(|(pi, p)| {
                levels_of.get(pi).and_then(Option::as_ref).is_some()
                    && p.glass.iter().any(|u| half_shapes[u.index as usize] != u32::MAX)
            })
            .collect();
        // When no pass with insides captures, they share the one texture
        // where they do not overlap (with room for the filter that scales
        // them up); else each is made just before its pass, as before.
        let early_halves = {
            let mut seen: Vec<(usize, Px)> = Vec::new();
            let mut ok = merge_passes_enabled() && half_box.is_some();
            for (pi, p) in passes.iter().enumerate() {
                if !ok || !halves_of[pi] {
                    continue;
                }
                // One made in its place clears the texture.
                if has_caps[pi] {
                    ok = false;
                    continue;
                }
                for u in &p.glass {
                    if half_shapes[u.index as usize] == u32::MAX {
                        continue;
                    }
                    let r = Px::new(glasses[u.index as usize].interior).grow(8.0);
                    if seen.iter().any(|(sp, o)| *sp != pi && o.intersects(&r)) {
                        ok = false;
                    }
                    seen.push((pi, r));
                }
            }
            ok
        };
        let hoisted: Vec<bool> = (0..passes.len()).map(|pi| early_halves && halves_of[pi] && !has_caps[pi]).collect();
        if let Some((x0, y0, bw, bh)) = half_box.filter(|_| hoisted.iter().any(|&h| h)) {
            fs.render_passes += 1;
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("half"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.half_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: stamp(time_this, &mut run.parts, GpuPart::Half),
                ..Default::default()
            });
            rp.set_scissor_rect(x0, y0, bw, bh);
            rp.set_pipeline(&self.half_pipe);
            for (pi, p) in passes.iter().enumerate().filter(|(pi, _)| hoisted[*pi]) {
                let level = levels_of.get(pi).and_then(Option::as_ref);
                let mut bound = None;
                for u in &p.glass {
                    if half_shapes[u.index as usize] != u32::MAX {
                        let src = if u.wall { wall } else { level };
                        if bound != Some(u.wall)
                            && let Some(lv) = src
                        {
                            rp.set_bind_group(1, &lv.glass_group, &[]);
                            bound = Some(u.wall);
                        }
                        rp.set_bind_group(0, &self.glass_group, &[glass_at(u.index)]);
                        rp.draw(0..4, u.index..u.index + 1);
                    }
                }
            }
        }
        let merge = merge_passes_enabled();
        if merge {
            let early: Vec<usize> = (0..passes.len())
                .filter(|&pi| {
                    !has_caps[pi]
                        && !probe_ranges[pi].is_empty()
                        && pi < MAX_PASSES as usize
                        && levels_of.get(pi).and_then(Option::as_ref).is_some()
                })
                .collect();
            if !early.is_empty() {
                let mut cp = enc.begin_compute_pass(&Default::default());
                cp.set_pipeline(&self.stats_pipe);
                for pi in early {
                    let lv = levels_of[pi].as_ref().unwrap();
                    cp.set_bind_group(0, &lv.stats_group, &[(pi as u64 * INFO_STRIDE) as u32]);
                    cp.dispatch_workgroups(probe_ranges[pi].len() as u32, 1, 1);
                }
            }
        }
        // Glass at full presence and without a mask is opaque inside (its
        // coverage and opacity are exactly 1 there, in every mode, its inside
        // at half resolution included), so what the passes
        // before it draw there never shows. In a frame where nothing captures
        // (so nothing reads the scene between passes) those passes leave its
        // inside out. The scene there is then stale under the glass, and is
        // drawn in full again wherever it shows or is captured: either place
        // is in a later frame's changed area, and a frame with captures leaves
        // nothing out.
        let holes: Option<(usize, [(u32, u32, u32, u32); 4])> = (|| {
            if layer || direct.is_some() || has_caps.iter().any(|&c| c) || !occlusion_enabled() {
                return None;
            }
            let mut best: Option<(usize, Px)> = None;
            for (pi, p) in passes.iter().enumerate().skip(1) {
                for u in &p.glass {
                    let g = &data.glasses[u.index as usize];
                    if u.wall || g.mask != 0 || g.opacity < 0.25 || g.shape_count == 0 {
                        continue;
                    }
                    let shapes = &data.gshapes[g.shape_start as usize..(g.shape_start + g.shape_count) as usize];
                    for sh in shapes {
                        let r = sh.radius[0].max(sh.radius[1]) + 2.0;
                        let inner = Px {
                            x0: sh.center[0] - sh.half[0] + r,
                            y0: sh.center[1] - sh.half[1] + r,
                            x1: sh.center[0] + sh.half[0] - r,
                            y1: sh.center[1] + sh.half[1] - r,
                        }
                        .intersect(&Px::new(g.clip).grow(-1.0))
                        .intersect(&area);
                        if !inner.empty() && best.is_none_or(|(_, b)| inner.area() > b.area()) {
                            best = Some((pi, inner));
                        }
                    }
                }
            }
            let (pi, inner) = best?;
            if inner.area() < 64.0 * 64.0 {
                return None;
            }
            let (ax0, ay0, ax1, ay1) = (scissor.0, scissor.1, scissor.0 + scissor.2, scissor.1 + scissor.3);
            let ix0 = (inner.x0.ceil().max(0.0) as u32).clamp(ax0, ax1);
            let iy0 = (inner.y0.ceil().max(0.0) as u32).clamp(ay0, ay1);
            let ix1 = (inner.x1.floor().max(0.0) as u32).clamp(ix0, ax1);
            let iy1 = (inner.y1.floor().max(0.0) as u32).clamp(iy0, ay1);
            Some((
                pi,
                [
                    (ax0, ay0, ax1 - ax0, iy0 - ay0),
                    (ax0, iy1, ax1 - ax0, ay1 - iy1),
                    (ax0, iy0, ix0 - ax0, iy1 - iy0),
                    (ix1, iy0, ax1 - ix1, iy1 - iy0),
                ],
            ))
        })();
        let mut scene: Option<wgpu::RenderPass<'static>> = None;
        for (pi, p) in passes.iter().enumerate() {
            let level = lc.map_or(&t.levels, |c| &c.levels).get(pi).and_then(Option::as_ref);
            let halves = halves_of[pi] && !hoisted[pi];
            if !merge || has_caps[pi] || halves {
                drop(scene.take());
            }
            copied.clear();
            // A backdrop whose glass all captures again is cleared, not
            // loaded: on a tiled GPU a load reads the whole texture back in,
            // whatever the scissor.
            let keep = if fresh.get(pi).copied().unwrap_or(false) {
                wgpu::LoadOp::Clear(wgpu::Color::BLACK)
            } else {
                wgpu::LoadOp::Load
            };
            if let Some(lv) = level {
                for cap in &captures[capture_ranges[pi].clone()] {
                    let c = cap.rect;
                    let align = |v: f32| (v.max(0.0) as u32) / PAD * PAD;
                    let x0 = align(c.x0).min(t.tex.0);
                    let y0 = align(c.y0).min(t.tex.1);
                    let x1 = (c.x1.max(0.0).ceil() as u32).next_multiple_of(PAD).min(t.tex.0);
                    let y1 = (c.y1.max(0.0).ceil() as u32).next_multiple_of(PAD).min(t.tex.1);
                    if x1 > x0 && y1 > y0 && cap.first > 0 {
                        // Filtered from the scene in the first blur step.
                        fs.captured_px += ((x1 - x0) as u64 * (y1 - y0) as u64) >> (2 * cap.first);
                        copied.push((x0, y0, x1, y1, cap.first, cap.lod));
                    } else if x1 > x0 && y1 > y0 {
                        fs.captured_px += (x1 - x0) as u64 * (y1 - y0) as u64;
                        copied.push((x0, y0, x1, y1, 0, cap.lod));
                    }
                }
                // The sharp captures, drawn from the scene in one pass. A
                // texture copy per capture costs far more on tiled mobile
                // GPUs, where it breaks the work into separate passes.
                if copied.iter().any(|c| c.4 == 0) {
                    fs.render_passes += 1;
                    let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("capture"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &lv.mip_views[0],
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: keep, store: wgpu::StoreOp::Store },
                        })],
                        timestamp_writes: stamp(time_this, &mut run.parts, GpuPart::Capture),
                        ..Default::default()
                    });
                    match lc {
                        None => {
                            rp.set_pipeline(&self.copy_pipe);
                            rp.set_bind_group(0, &t.present_group, &[]);
                            for &(x0, y0, x1, y1, ..) in copied.iter().filter(|c| c.4 == 0) {
                                rp.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                                rp.draw(0..3, 0..1);
                            }
                        }
                        Some(c) => {
                            // The wallpaper, then the layer over it.
                            for &(x0, y0, x1, y1, ..) in copied.iter().filter(|c| c.4 == 0) {
                                rp.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                                rp.set_pipeline(&self.shape_pipe);
                                rp.set_bind_group(0, &self.shape_group, &[]);
                                rp.set_bind_group(1, &self.atlas_group, &[]);
                                for k in 0..=data.under.len() {
                                    let image = if k == 0 { ImageId(0) } else { data.under[k - 1].1 };
                                    if let Some(g) = image_group(image) {
                                        rp.set_bind_group(2, g, &[]);
                                        let i = under + k as u32;
                                        rp.draw(0..4, i..i + 1);
                                    }
                                }
                                rp.set_pipeline(&self.over_pipe);
                                rp.set_bind_group(0, &c.copy_group, &[]);
                                rp.draw(0..3, 0..1);
                            }
                        }
                    }
                }
                if !copied.is_empty() {
                    for lod in 1..=lods[pi] {
                        fs.render_passes += 1;
                    let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("blur"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &lv.mip_views[lod as usize],
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations { load: keep, store: wgpu::StoreOp::Store },
                            })],
                            timestamp_writes: stamp(time_this, &mut run.parts, GpuPart::Blur),
                            ..Default::default()
                        });
                        rp.set_pipeline(&self.blur_pipe);
                        let mut from_scene = None;
                        // Each capture only as far as its own glass reads.
                        for &(x0, y0, x1, y1, first, _) in copied.iter().filter(|c| c.5 >= lod) {
                            // A capture without the full size copy reads the
                            // scene for its first level.
                            let scene = lod == 1 && first == 1;
                            if from_scene != Some(scene) {
                                from_scene = Some(scene);
                                let src =
                                    if scene { &t.present_group } else { &lv.mip_groups[lod as usize - 1] };
                                rp.set_bind_group(0, src, &[]);
                            }
                            rp.set_scissor_rect(
                                x0 >> lod,
                                y0 >> lod,
                                ((x1 - x0) >> lod).max(1),
                                ((y1 - y0) >> lod).max(1),
                            );
                            rp.draw(0..3, 0..1);
                        }
                    }
                }
                // Measured after its captures, or from what it kept.
                let probes = probe_ranges[pi].clone();
                if !probes.is_empty() && pi < MAX_PASSES as usize && (has_caps[pi] || !merge) {
                    let mut cp = enc.begin_compute_pass(&Default::default());
                    cp.set_pipeline(&self.stats_pipe);
                    cp.set_bind_group(0, &lv.stats_group, &[(pi as u64 * INFO_STRIDE) as u32]);
                    cp.dispatch_workgroups(probes.len() as u32, 1, 1);
                }
            }
            // The insides of this pass at half resolution, inside the changed
            // area grown by the reach of the filter that scales them up.
            if halves {
                if let Some((x0, y0, bw, bh)) = half_box {
                    fs.render_passes += 1;
                    let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("half"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &t.half_view,
                            depth_slice: None,
                            resolve_target: None,
                            // Only what this pass draws is read: no load.
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        timestamp_writes: stamp(time_this, &mut run.parts, GpuPart::Half),
                        ..Default::default()
                    });
                    rp.set_scissor_rect(x0, y0, bw, bh);
                    rp.set_pipeline(&self.half_pipe);
                    let mut bound = None;
                    for u in &p.glass {
                        if half_shapes[u.index as usize] != u32::MAX {
                            let src = if u.wall { wall } else { level };
                            if bound != Some(u.wall)
                                && let Some(lv) = src
                            {
                                rp.set_bind_group(1, &lv.glass_group, &[]);
                                bound = Some(u.wall);
                            }
                            rp.set_bind_group(0, &self.glass_group, &[glass_at(u.index)]);
                            rp.draw(0..4, u.index..u.index + 1);
                        }
                    }
                }
            }
            if scene.is_none() {
                let load = match (pi == 0 && whole, layer) {
                    (true, false) => {
                        let c = data.clear;
                        wgpu::LoadOp::Clear(wgpu::Color {
                            r: c[0] as f64,
                            g: c[1] as f64,
                            b: c[2] as f64,
                            a: 1.0,
                        })
                    }
                    (true, true) => wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    _ => wgpu::LoadOp::Load,
                };
                fs.render_passes += 1;
                let rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(if layer { "cached layer" } else { "scene" }),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                    })],
                    timestamp_writes: stamp_level(time_this, &mut run.parts, GpuPart::Scene, pi),
                    ..Default::default()
                });
                let mut rp = rp.forget_lifetime();
                if direct.is_some() {
                    // The surface is the window's size; the scene is padded.
                    rp.set_scissor_rect(0, 0, w, h);
                } else {
                    rp.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                }
                scene = Some(rp);
            }
            let rp = scene.as_mut().expect("a scene pass is open");
            let below = holes.as_ref().filter(|(op, _)| pi < *op).map(|(_, r)| *r);
            let one = [(scissor.0, scissor.1, scissor.2, scissor.3)];
            let rects: &[(u32, u32, u32, u32)] = match &below {
                Some(r) => r,
                None => &one,
            };
            for &(rx, ry, rw, rh) in rects {
            if rw == 0 || rh == 0 {
                continue;
            }
            if below.is_some() {
                rp.set_scissor_rect(rx, ry, rw, rh);
            }
            let mut mode = 0;
            if let (0, Some(c)) = (pi, clear)
                && let Some(g) = image_group(ImageId(0))
            {
                // A cached layer is cleared by a shape that replaces.
                rp.set_pipeline(if layer { &self.clear_pipe_l } else { shape_pipe });
                rp.set_bind_group(0, &self.shape_group, &[]);
                rp.set_bind_group(1, &self.atlas_group, &[]);
                rp.set_bind_group(2, g, &[]);
                rp.draw(0..4, c..c + 1);
                mode = if layer { 0 } else { 1 };
            }
            // The glass of this pass, in item order, and the backdrop bound.
            let mut gk = 0;
            let mut bound_wall = false;
            for item in &p.items {
                match *item {
                    Item::Shapes { start, end, image } => {
                        if exp_skip(pi, 1) {
                            continue;
                        }
                        if mode != 1 {
                            mode = 1;
                            rp.set_pipeline(shape_pipe);
                            rp.set_bind_group(0, &self.shape_group, &[]);
                            rp.set_bind_group(1, &self.atlas_group, &[]);
                        }
                        if let Some(g) = image_group(image) {
                            rp.set_bind_group(2, g, &[]);
                            rp.draw(0..4, start..end);
                        }
                    }
                    Item::Glass(index) => {
                        let on_wall = p.glass.get(gk).is_some_and(|u| u.wall);
                        gk += 1;
                        if exp_skip(pi, 2) {
                            continue;
                        }
                        let g = &data.glasses[index as usize];
                        let vis = Px::new(g.bounds).intersect(&Px::new(g.clip)).intersect(&area);
                        let Some(lv) = (if on_wall { wall } else { level }) else { continue };
                        if vis.empty() {
                            continue;
                        }
                        if g.shape_count == 0 {
                            if mode != 3 {
                                mode = 3;
                                rp.set_pipeline(wave_pipe);
                                rp.set_bind_group(1, &lv.glass_group, &[]);
                                rp.set_bind_group(2, &self.wave_group, &[]);
                            }
                            rp.set_bind_group(0, &self.glass_group, &[glass_at(index)]);
                            rp.draw(0..4, index..index + 1);
                            continue;
                        }
                        let half = half_shapes[index as usize];
                        if half != u32::MAX {
                            if mode != 1 {
                                rp.set_pipeline(shape_pipe);
                                rp.set_bind_group(0, &self.shape_group, &[]);
                                rp.set_bind_group(1, &self.atlas_group, &[]);
                            }
                            rp.set_bind_group(2, &t.half_group, &[]);
                            rp.draw(0..4, half..half + 1);
                            mode = 1;
                        }
                        if mode != 2 || bound_wall != on_wall {
                            if mode != 2 {
                                rp.set_pipeline(glass_pipe);
                            }
                            mode = 2;
                            rp.set_bind_group(1, &lv.glass_group, &[]);
                            bound_wall = on_wall;
                        }
                        rp.set_bind_group(0, &self.glass_group, &[glass_at(index)]);
                        rp.draw(0..10, index..index + 1);
                    }
                }
            }
            }
            if below.is_some() {
                rp.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
            }
        }

        drop(scene);
        if let Some(target) = target.filter(|_| direct.is_none()) {
            run.stats.render_passes += 1;
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: stamp(time_this, &mut run.parts, GpuPart::Present),
                ..Default::default()
            });
            rp.set_pipeline(&self.present_pipe);
            rp.set_bind_group(0, &t.present_group, &[]);
            rp.draw(0..3, 0..1);
        }

        let timed = target.is_some() && time_this.is_some() && !run.parts.is_empty();
        if timed && let Some(tm) = time_this {
            let n = run.parts.len() as u32;
            enc.resolve_query_set(&tm.set, 0..2 * n, &tm.resolve, 0);
            enc.copy_buffer_to_buffer(&tm.resolve, 0, &tm.read, 0, 16 * u64::from(n));
        }
        let slot = (n_probes > 0)
            .then(|| self.readbacks.iter().position(|r| r.state.load(Ordering::Acquire) == 0))
            .flatten();
        if let Some(i) = slot {
            enc.copy_buffer_to_buffer(&self.stats, 0, &self.readbacks[i].buffer, 0, n_probes as u64 * 8);
        }
        let frame = enc.finish();
        crate::systrace::begin(c"rg submit");
        #[cfg(target_vendor = "apple")]
        if self.timing.is_none() {
            self.metal_timer.before_submit(&q, target.is_some());
        }
        q.submit([frame]);
        crate::systrace::end();
        #[cfg(target_vendor = "apple")]
        if self.timing.is_none() && target.is_some() {
            self.metal_timer.after_submit(&q, run.large);
        }

        let arm = |buffer: &wgpu::Buffer, state: &Arc<AtomicU8>| {
            state.store(1, Ordering::Release);
            let s = state.clone();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                s.store(if r.is_ok() { 2 } else { 3 }, Ordering::Release);
            });
        };
        if let Some(i) = slot {
            let r = &mut self.readbacks[i];
            r.keys.clear();
            r.keys.extend(probe_list.iter().map(|p| data.probes[*p as usize].0));
            arm(&r.buffer, &r.state);
        }
        if timed && let Some(tm) = &mut self.timing {
            tm.large = run.large;
            tm.parts.clone_from(&run.parts);
            arm(&tm.read, &tm.state);
        }
        // The backdrops this canvas's glass captured into now hold it.
        if !nothing {
            let levels = match canvas {
                Some(c) => Some(&mut self.layer_canvases[c].levels),
                None => self.targets.as_mut().map(|t| &mut t.levels),
            };
            if let Some(levels) = levels {
                for (pi, p) in plan.passes.iter().enumerate() {
                    if !p.glass.is_empty()
                        && let Some(Some(l)) = levels.get_mut(pi)
                    {
                        l.owner = owner;
                    }
                }
            }
        }
        damage.dirty = dirty;
        if direct.is_some() {
            crate::systrace::begin(c"invalid: drawn straight to the surface");
            crate::systrace::end();
            damage.valid = false;
        }
        if target.is_some() && !nothing {
            self.scene_stale = direct.is_some();
            self.refresh = false;
        }
        match canvas {
            Some(c) => self.layer_canvases[c].damage = damage,
            None => self.damage = damage,
        }
        self.glass_scratch = glasses;
        self.half_shapes = half_shapes;
        self.plan = plan;
        self.scratch = sc;
        !nothing
    }
}

/// Where render pass `part` writes when it begins and ends, if the frame is
/// timed and room is left.
/// Measuring only: `RUST_GLASS_EXP=shapes0,glass1,...` leaves out the
/// shapes or the glass of the named passes (`shapes*` every pass), to see on a
/// phone what a pass's drawing costs. Wrong pictures; never set otherwise.
fn exp_skip(pass: usize, what: u8) -> bool {
    static SET: std::sync::OnceLock<Vec<(u8, Option<usize>)>> = std::sync::OnceLock::new();
    let set = SET.get_or_init(|| {
        std::env::var("RUST_GLASS_EXP")
            .unwrap_or_default()
            .split(',')
            .filter_map(|w| {
                let (k, rest) = if let Some(r) = w.strip_prefix("shapes") {
                    (1, r)
                } else if let Some(r) = w.strip_prefix("glass") {
                    (2, r)
                } else {
                    return None;
                };
                Some((k, if rest == "*" { None } else { rest.parse().ok() }))
            })
            .collect()
    });
    set.iter().any(|&(k, p)| k == what && p.is_none_or(|p| p == pass))
}

fn stamp<'a>(tm: Option<&'a Timing>, parts: &mut Vec<u8>, part: GpuPart) -> Option<wgpu::RenderPassTimestampWrites<'a>> {
    stamp_level(tm, parts, part, 0)
}

/// [`stamp`] for a render pass that begins at pass `level` of the plan.
fn stamp_level<'a>(
    tm: Option<&'a Timing>,
    parts: &mut Vec<u8>,
    part: GpuPart,
    level: usize,
) -> Option<wgpu::RenderPassTimestampWrites<'a>> {
    let tm = tm?;
    let k = parts.len();
    if k >= TIMED_PASSES {
        return None;
    }
    parts.push(part as u8 | (level.min(7) as u8) << 3);
    Some(wgpu::RenderPassTimestampWrites {
        query_set: &tm.set,
        beginning_of_pass_write_index: Some(2 * k as u32),
        end_of_pass_write_index: Some(2 * k as u32 + 1),
    })
}

/// The pixels a capture of `c` copies: whole blocks of [`PAD`], inside the
/// texture of size `tex`. `None` when that is nothing.
fn capture_box(c: Px, tex: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let align = |v: f32| (v.max(0.0) as u32) / PAD * PAD;
    let x0 = align(c.x0).min(tex.0);
    let y0 = align(c.y0).min(tex.1);
    let x1 = (c.x1.max(0.0).ceil() as u32).next_multiple_of(PAD).min(tex.0);
    let y1 = (c.y1.max(0.0).ceil() as u32).next_multiple_of(PAD).min(tex.1);
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

/// Opaque glass leaves out what is under it in frames without captures (on
/// by default); `RUST_GLASS_NO_OCCLUSION=1` draws everything, for comparing.
fn occlusion_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RUST_GLASS_NO_OCCLUSION").is_none_or(|v| v == "0"))
}

/// Passes that capture nothing share a render pass (on by default);
/// `RUST_GLASS_NO_MERGE=1` draws each in its own, for comparing.
fn merge_passes_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RUST_GLASS_NO_MERGE").is_none_or(|v| v == "0"))
}

/// Box filtered half size image.
fn halve(src: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        for x in 0..nw {
            let (x0, y0) = ((x * 2).min(w - 1), (y * 2).min(h - 1));
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            for c in 0..4 {
                let at = |x: u32, y: u32| src[((y * w + x) * 4 + c) as usize] as u32;
                out.push(((at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1) + 2) / 4) as u8);
            }
        }
    }
    (nw, nh, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glass_at(data: &mut DrawData, x: f32, probe: bool) {
        let mut g: GlassInst = Zeroable::zeroed();
        g.clip = [-1e6, -1e6, 1e6, 1e6];
        g.shape_start = data.gshapes.len() as u32;
        g.shape_count = 1;
        let mut s: GShapeInst = Zeroable::zeroed();
        s.center = [x, 50.0];
        s.half = [20.0, 20.0];
        g.bounds = [x - 20.0, 30.0, x + 20.0, 70.0];
        data.gshapes.push(s);
        let p = if probe {
            data.probes.push((1, [0.0; 4]));
            data.probes.len() as u32 - 1
        } else {
            u32::MAX
        };
        data.cmds.push(Cmd::Glass { index: data.glasses.len() as u32, probe: p });
        data.glasses.push(g);
    }

    const SCREEN: Px = Px { x0: 0.0, y0: 0.0, x1: 400.0, y1: 400.0 };

    #[test]
    fn only_large_blurred_glass_has_an_inside_at_half_resolution() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 200.0, false);
        let sized = |d: &mut DrawData, half: f32, blur: f32| {
            d.gshapes[0].half = [half, half];
            d.gshapes[0].radius = [12.0, 12.0];
            d.glasses[0].blur = blur;
            d.glasses[0].opacity = 1.0;
            d.glasses[0].inner_height = 10.0;
            d.glasses[0].rim_width = 1.0;
        };
        sized(&mut d, 150.0, 10.0);
        let r = interior(&d, &d.glasses[0], 1.0).expect("a large blurred panel has an inside");
        // Whole pixels, inside the body by the curved edge and the rim.
        assert_eq!(r.x0, r.x0.round());
        assert!(r.x0 >= 50.0 + 10.0 + 8.0 && r.x1 <= 350.0 - 18.0, "{r:?}");
        // Clear glass shows sharp content through its middle.
        sized(&mut d, 150.0, 1.0);
        assert!(interior(&d, &d.glasses[0], 1.0).is_none());
        // A button is too small to gain from it.
        sized(&mut d, 30.0, 10.0);
        assert!(interior(&d, &d.glasses[0], 1.0).is_none());
    }

    #[test]
    fn automatic_quality_steps_down_on_slow_frames_and_back_up_with_room() {
        let mut q = AutoQuality::default();
        let over = Quality::AUTO_BUDGET_MS + 4.0;
        // One slow frame is not enough.
        assert!(!q.feed(over) && !q.feed(over));
        assert!(q.feed(over));
        assert_eq!(q.step, 1);
        // A frame within the budget restarts the count.
        q.feed(over);
        q.feed(over);
        q.feed(Quality::AUTO_BUDGET_MS - 1.0);
        assert!(!q.feed(over));
        // Frames with little room keep the step; plenty of room brings it back.
        for _ in 0..500 {
            q.feed(Quality::AUTO_BUDGET_MS * 0.8);
        }
        assert_eq!(q.step, 1);
        let fast = Quality::AUTO_BUDGET_MS * 0.3;
        let ups = (0..AUTO_UNDER).filter(|_| q.feed(fast)).count();
        assert_eq!((ups, q.step), (1, 0));
    }

    fn plan(d: &DrawData) -> Plan {
        Renderer::plan(d, SCREEN, &mut Grid::default())
    }

    fn probes(p: &Pass) -> Vec<u32> {
        p.glass.iter().filter(|u| u.probe != u32::MAX).map(|u| u.probe).collect()
    }

    fn shape_at(data: &mut DrawData, x: f32, w: f32) {
        let mut s: ShapeInst = Zeroable::zeroed();
        s.rect = [x, 45.0, x + w, 55.0];
        s.clip = [-1e6, -1e6, 1e6, 1e6];
        let at = data.shapes.len() as u32;
        data.shapes.push(s);
        data.cmds.push(Cmd::Shapes { start: at, end: at + 1, image: ImageId(0) });
    }

    #[test]
    fn halving_averages_and_stops_at_one_pixel() {
        let (w, h, px) = halve(&[0, 0, 0, 255, 200, 100, 50, 255], 2, 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(px, [100, 50, 25, 255]);
    }

    #[test]
    fn separate_glass_shares_one_capture() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        glass_at(&mut d, 150.0, true);
        let p = plan(&d);
        assert_eq!(p.passes.len(), 2);
        assert_eq!(probes(&p.passes[1]), [0, 1]);
    }

    #[test]
    fn stacked_glass_gets_its_own_capture() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        glass_at(&mut d, 55.0, true);
        let p = plan(&d);
        assert_eq!(p.passes.len(), 3);
        assert_eq!(probes(&p.passes[1]), [0]);
        assert_eq!(probes(&p.passes[2]), [1]);
    }

    #[test]
    fn offscreen_glass_costs_nothing() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, -500.0, true);
        glass_at(&mut d, 50.0, true);
        let p = plan(&d);
        assert_eq!(p.passes.len(), 2);
        assert_eq!(probes(&p.passes[1]), [1]);
    }

    #[test]
    fn track_and_thumb_pairs_do_not_chain() {
        // Track, thumb, track, thumb: later tracks move before all thumbs.
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        for x in [60.0, 200.0, 340.0] {
            shape_at(&mut d, x - 40.0, 80.0);
            glass_at(&mut d, x, true);
        }
        assert_eq!(plan(&d).passes.len(), 2);
    }

    #[test]
    fn label_stays_above_its_glass() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        shape_at(&mut d, 45.0, 10.0);
        let p = plan(&d);
        assert!(matches!(p.passes[1].items[..], [Item::Glass(0), Item::Shapes { .. }]));
    }

    #[test]
    fn far_apart_glass_gets_separate_captures() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        glass_at(&mut d, 350.0, true);
        let p = plan(&d);
        let mut caps = Vec::new();
        for u in &p.passes[1].glass {
            add_capture(&mut caps, Capture { rect: u.reads, first: u.first, lod: u.lod });
        }
        assert_eq!(caps.len(), 2);
    }

    /// What [`Damage::find`] found, with the glass that reads again.
    struct Seen {
        area: Px,
        dirty: Vec<bool>,
    }

    #[test]
    fn damage_covers_what_changed_and_the_glass_that_sees_it() {
        let screen = Px { x0: 0.0, y0: 0.0, x1: 1024.0, y1: 512.0 };
        let frame = |x: f32| {
            let mut d = DrawData { ppp: 1.0, ..Default::default() };
            shape_at(&mut d, x, 10.0);
            glass_at(&mut d, 600.0, true);
            d
        };
        let mut damage = Damage::default();
        let mut find = |d: &DrawData| {
            let found = damage.find(d, &Renderer::plan(d, screen, &mut Grid::default()), screen, &[], &HashMap::new());
            found.map(|f| Seen { area: f.area, dirty: damage.dirty.clone() })
        };
        // The first frame is drawn in full.
        let first = find(&frame(100.0)).unwrap();
        assert_eq!(first.area.area(), screen.area());
        assert_eq!(first.dirty, [true]);
        // Nothing changed.
        assert!(find(&frame(100.0)).is_none());
        // The shape moved, far from the glass: only its tiles, and the glass
        // keeps its backdrop.
        let far = find(&frame(110.0)).unwrap();
        assert!(far.area.x0 <= 100.0 && far.area.x1 >= 121.0 && far.area.x1 < 400.0, "{:?}", far.area);
        assert_eq!(far.dirty, [false]);
        // It moved under what the glass reads: the glass reads again, and all
        // it reads is drawn again.
        let near = find(&frame(570.0)).unwrap();
        assert_eq!(near.dirty, [true]);
        assert!(near.area.x0 <= 570.0 && near.area.x1 >= 620.0, "{:?}", near.area);
    }

    #[test]
    fn glass_over_nothing_but_the_wallpaper_reads_it_blurred_once() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        // The wallpaper, then a label far from the first glass and next to
        // the second.
        shape_at(&mut d, 0.0, 400.0);
        d.background = 1;
        shape_at(&mut d, 360.0, 10.0);
        glass_at(&mut d, 50.0, false);
        glass_at(&mut d, 340.0, false);
        let mut plan = Plan::default();
        Renderer::plan_into(&d, SCREEN, &mut Grid::default(), &mut plan);
        let walls: Vec<bool> = plan.passes[1].glass.iter().map(|u| u.wall).collect();
        assert_eq!(walls, [true, false]);
        assert_eq!(plan.background, 1);
    }

    #[test]
    fn what_an_opaque_fill_covers_changes_nothing() {
        let screen = Px { x0: 0.0, y0: 0.0, x1: 512.0, y1: 512.0 };
        let frame = |x: f32, alpha: f32| {
            let mut d = DrawData { ppp: 1.0, ..Default::default() };
            shape_at(&mut d, x, 10.0);
            let mut s: ShapeInst = Zeroable::zeroed();
            s.rect = [0.0, 0.0, 512.0, 512.0];
            s.clip = [-1e6, -1e6, 1e6, 1e6];
            s.color = [1.0, 1.0, 1.0, alpha];
            s.color2 = s.color;
            let at = d.shapes.len() as u32;
            d.shapes.push(s);
            d.cmds.push(Cmd::Shapes { start: at, end: at + 1, image: ImageId(0) });
            d
        };
        let mut damage = Damage::default();
        let mut find = |d: &DrawData| damage.find(d, &Renderer::plan(d, screen, &mut Grid::default()), screen, &[], &HashMap::new());
        assert!(find(&frame(100.0, 1.0)).is_some());
        // Under an opaque fill the shape moves unseen.
        assert!(find(&frame(140.0, 1.0)).is_none());
        // Under a translucent one it shows.
        find(&frame(100.0, 0.9));
        assert!(find(&frame(140.0, 0.9)).is_some());
    }

    #[test]
    fn a_label_on_glass_does_not_make_it_read_again() {
        let screen = Px { x0: 0.0, y0: 0.0, x1: 1024.0, y1: 512.0 };
        // Glass with a label drawn over it, in a later pass.
        let frame = |shade: f32| {
            let mut d = DrawData { ppp: 1.0, ..Default::default() };
            glass_at(&mut d, 600.0, true);
            shape_at(&mut d, 595.0, 10.0);
            d.shapes.last_mut().unwrap().color = [shade, 0.0, 0.0, 1.0];
            d
        };
        let mut damage = Damage::default();
        let mut find = |d: &DrawData| {
            let found = damage.find(d, &Renderer::plan(d, screen, &mut Grid::default()), screen, &[], &HashMap::new());
            found.map(|f| Seen { area: f.area, dirty: damage.dirty.clone() })
        };
        find(&frame(0.0));
        let changed = find(&frame(1.0)).unwrap();
        assert_eq!(changed.dirty, [false]);
    }

    #[test]
    fn blurred_glass_skips_the_sharp_copy() {
        let mut g: GlassInst = Zeroable::zeroed();
        // Glass has shapes; one without is a distortion wave.
        g.shape_count = 1;
        // Clear glass reads the sharp backdrop.
        g.blur = 1.0;
        assert_eq!(first_level(&g, None), 0);
        // Blurred glass does not, even with a lens.
        g.blur = 6.0;
        g.inner_amount = 4.0;
        assert_eq!(first_level(&g, None), 1);
        assert_eq!(first_level(&g, Some([0.0, 0.0, 40.0, 40.0])), 1);
        // A small measured rectangle reads the sharp level.
        assert_eq!(first_level(&g, Some([0.0, 0.0, 10.0, 10.0])), 0);
        // A capture shared with clear glass keeps the copy.
        let mut caps = Vec::new();
        add_capture(&mut caps, Capture { rect: Px::new([0.0, 0.0, 100.0, 100.0]), first: 1, lod: 3 });
        add_capture(&mut caps, Capture { rect: Px::new([90.0, 0.0, 200.0, 100.0]), first: 0, lod: 3 });
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].first, 0);
    }

    #[test]
    fn shape_between_two_glasses_is_refracted() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        shape_at(&mut d, 45.0, 10.0);
        glass_at(&mut d, 50.0, true);
        let p = plan(&d);
        assert_eq!(p.passes.len(), 3);
        assert!(matches!(p.passes[2].items[..], [Item::Glass(1)]));
    }
}
