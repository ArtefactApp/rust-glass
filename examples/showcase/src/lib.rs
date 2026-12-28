//! Every widget of rust-glass in one app.
//!
//! ```text
//! cargo run --release -p showcase
//! cargo run --release -p showcase -- --capture captures
//! cargo run --release -p showcase -- --preview captures/preview
//! ```
//!
//! `--capture DIR` renders every page to PNG without a window and prints
//! timings. `--preview DIR` renders the pictures and clips of the preview
//! folder. `--motion DIR` renders drops, presses and the album view frame by
//! frame. `--quality full|reduced|low` renders them at that quality step.
//! `--bench FILE` writes the frame budget, and `--compare BASE HEAD`
//! fails when HEAD is more than 15 percent over the budget of BASE.
//! `--phone DIR` renders the phone layout, its home screen and every page.
//! `--glass NAME` renders in that glass style (default, frosted, crystal,
//! lite). `--size WxH@PPP` renders `--capture` and `--bench` at that size, such as
//! the safe area of a phone.

mod art;
mod bench;
mod glassref;
mod soak;
mod capture;
mod pages;
mod phone;

use rust_glass::prelude::*;

use pages::Page;

/// Width of the sidebar, in points.
const SIDEBAR_WIDTH: f32 = 232.0;
/// Gap between the window edge, the sidebar and the page.
const MARGIN: f32 = 14.0;

/// Light, dark, or following the wallpaper.
#[derive(Clone, Copy, PartialEq)]
enum Appearance {
    Auto,
    Light,
    Dark,
}

pub struct Showcase {
    pub page: Page,
    /// Index into [`art::WALLPAPERS`], or `art::WALLPAPERS.len()` for an
    /// image dropped on the window.
    pub wallpaper: usize,
    wallpaper_shown: Option<usize>,
    wallpaper_image: Option<ImageId>,
    wallpaper_aspect: f32,
    dropped_image: Option<(Vec<u8>, u32, u32)>,
    /// The image dropped on the window is dark where the titles are.
    dropped_dark: bool,
    appearance: usize,
    pub covers: Vec<ImageId>,
    pub pages: pages::State,
    /// Where the phone layout is.
    pub(crate) nav: phone::Nav,
    /// A wallpaper being drawn on another thread: its index and the pixels
    /// once done.
    pending: Option<(usize, std::sync::mpsc::Receiver<Vec<u8>>)>,
    /// Draw wallpapers on the UI thread, for renders that must not change
    /// from run to run.
    sync_wallpaper: bool,
}

impl Default for Showcase {
    fn default() -> Self {
        Self::new()
    }
}

impl Showcase {
    /// The showcase on its first page.
    pub fn new() -> Self {
        Self {
            page: Page::Player,
            wallpaper: 0,
            wallpaper_shown: None,
            wallpaper_image: None,
            wallpaper_aspect: 1.5,
            dropped_image: None,
            dropped_dark: false,
            appearance: 0,
            covers: Vec::new(),
            pages: pages::State::default(),
            nav: phone::Nav::default(),
            pending: None,
            sync_wallpaper: false,
        }
    }

    fn appearance(&self) -> Appearance {
        [Appearance::Auto, Appearance::Light, Appearance::Dark][self.appearance.min(2)]
    }

    /// Draws the wallpaper behind everything, covering the window.
    fn wallpaper(&mut self, ctx: &mut Context) {
        const SIZE: (u32, u32) = (1800, 1200);
        // The image to show now, and whether it is the full one.
        let mut new_image = None;
        if let Some((pixels, width, height)) = self.dropped_image.take() {
            self.wallpaper = art::WALLPAPERS.len();
            self.pending = None;
            new_image = Some((pixels, width, height, true));
        } else if self.wallpaper_shown != Some(self.wallpaper) && self.wallpaper < art::WALLPAPERS.len() {
            let index = self.wallpaper;
            let waker = ctx.waker();
            if self.sync_wallpaper || waker.is_none() {
                new_image = Some((art::WALLPAPERS[index].render(SIZE.0, SIZE.1), SIZE.0, SIZE.1, true));
            } else if let Some((i, rx)) = &self.pending
                && *i == index
            {
                if let Ok(pixels) = rx.try_recv() {
                    new_image = Some((pixels, SIZE.0, SIZE.1, true));
                    self.pending = None;
                }
            } else {
                // Drawn on another thread: it takes about a second on a
                // phone. The old wallpaper stays until the new one is done.
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(art::WALLPAPERS[index].render(SIZE.0, SIZE.1));
                    if let Some(w) = waker {
                        w.wake();
                    }
                });
                self.pending = Some((index, rx));
                // Nothing to show yet at the start: a small one, quickly.
                if self.wallpaper_image.is_none() {
                    new_image = Some((art::WALLPAPERS[index].render(360, 240), 360, 240, false));
                }
            }
        }
        if let Some((pixels, width, height, full)) = new_image {
            if let Some(old) = self.wallpaper_image.take() {
                ctx.remove_image(old);
            }
            self.wallpaper_image = Some(ctx.add_image(width, height, pixels));
            self.wallpaper_aspect = width as f32 / height as f32;
            if full {
                self.wallpaper_shown = Some(self.wallpaper);
            }
        }

        let wallpaper_is_dark = art::WALLPAPERS.get(self.wallpaper).is_some_and(|w| w.dark);
        ctx.theme.dark = match self.appearance() {
            Appearance::Auto => wallpaper_is_dark,
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        // Titles drawn straight on the picture follow the picture, not the
        // theme: a light theme over a dark wallpaper still needs light text.
        self.pages.backdrop_dark = match art::WALLPAPERS.get(self.wallpaper) {
            Some(w) => w.dark,
            None => self.dropped_dark,
        };

        let Some(image) = self.wallpaper_image else { return };
        // Cover the window and keep the proportions of the image.
        let size = ctx.screen.size();
        let aspect = size.x / size.y.max(1.0);
        let (u, v) = if aspect > self.wallpaper_aspect {
            (1.0, self.wallpaper_aspect / aspect)
        } else {
            (aspect / self.wallpaper_aspect, 1.0)
        };
        let uv = Rect::from_center_size(vec2(0.5, 0.5), vec2(u, v));
        // The scene is slightly larger than the window, so glass at the edge
        // has something to bend. Stretch the image into that border too.
        let border = vec2(64.0, 64.0);
        let rect = Rect { min: ctx.screen.min, max: ctx.screen.max + border };
        let grow = vec2(uv.width() * border.x / size.x.max(1.0), uv.height() * border.y / size.y.max(1.0));
        let uv = Rect { min: uv.min, max: uv.max + grow };
        ctx.background().image(rect, 0.0, image, uv, Color::WHITE);
    }

    fn sidebar(&mut self, ctx: &mut Context, rect: Rect) {
        Panel::new("sidebar", rect).corner(26.0).padding(12.0).show(ctx, |ui| {
            ui.padded(vec2(8.0, 4.0), |ui| ui.subheading("rust-glass"));
            let footer =
                Rect { min: vec2(ui.max_rect.min.x, ui.max_rect.max.y - 176.0), max: ui.max_rect.max };
            // In a low window the pages scroll above the footer.
            ui.spacing = 2.0;
            let height = footer.min.y - ui.next_pos().y;
            let mut index = self.page as usize;
            ScrollArea::new().height(height).fade(14.0, 14.0).show(ui, |ui| {
                if nav_list(ui, &mut index, &Page::NAVIGATION) {
                    self.page = Page::ALL[index];
                }
            });
            ui.in_rect("footer", footer, |ui| {
                ui.spacing = 4.0;
                ui.separator();
                ui.caption("Glass: clear to tinted");
                let mut tint = ui.ctx.theme.glass_tint;
                if ui.slider(&mut tint, 0.0..=1.0).changed() {
                    ui.ctx.theme.glass_tint = tint;
                }
                ui.caption("Appearance");
                let width = ui.available_width();
                ui.add(Segmented::new(&mut self.appearance, &["Auto", "Light", "Dark"]).width(width));
                ui.caption("Wallpaper");
                let mut names: Vec<&str> = art::WALLPAPERS.iter().map(|w| w.name).collect();
                if self.wallpaper == art::WALLPAPERS.len() {
                    names.push("Dropped image");
                }
                let at = Rect::from_min_size(ui.next_pos(), vec2(width, ui.ctx.theme.control_height));
                self.pages.marks.set("wallpaper picker", at);
                ComboBox::new(&mut self.wallpaper, &names).width(width).show(ui);
            });
        });
    }
}

impl App for Showcase {
    fn setup(&mut self, ctx: &mut Context) {
        // Variants for measuring what frames cost, named in SHOWCASE_MEASURE:
        // `lite` draws all glass as Lite, `low` at the low quality step.
        let measure = std::env::var("SHOWCASE_MEASURE").unwrap_or_default();
        for word in measure.split_whitespace() {
            match word {
                "lite" => ctx.theme.glass_style = GlassStyle::LITE,
                "low" => ctx.quality = Quality::Low,
                "full" => ctx.quality = Quality::Full,
                _ => {}
            }
        }
        self.covers = (0..12).map(|i| ctx.add_image(280, 280, art::cover(i, 280))).collect();
    }

    fn update(&mut self, ctx: &mut Context, info: &FrameInfo) {
        self.wallpaper(ctx);
        if phone::is_phone(ctx) {
            phone::show(self, ctx, info);
            return;
        }
        self.pages.phone = false;
        // The wallpaper fills the screen; the rest stays clear of system bars
        // and a display cutout.
        let safe = ctx.safe_area;
        let sidebar = Rect {
            min: safe.min + vec2(MARGIN, MARGIN),
            max: vec2(safe.min.x + MARGIN + SIDEBAR_WIDTH, safe.max.y - MARGIN),
        };
        // The page ends above the soft keyboard, so the field being typed
        // into scrolls into view; the sidebar stays where it is.
        let bottom = safe.max.y.min(ctx.screen.max.y - ctx.keyboard_height);
        let page = Rect { min: vec2(sidebar.max.x + MARGIN, safe.min.y), max: vec2(safe.max.x, bottom) };
        pages::show(self, ctx, info, page);
        self.sidebar(ctx, sidebar);
    }

    fn file_dropped(&mut self, ctx: &mut Context, path: &std::path::Path) {
        match image::open(path) {
            Ok(image) => {
                let image = image.resize(2400, 2400, image::imageops::FilterType::Triangle).to_rgba8();
                let (width, height) = image.dimensions();
                // Titles sit at the top: judge the picture by its top third.
                let (mut sum, mut count) = (0.0f32, 0u32);
                for y in (0..height / 3).step_by(8) {
                    for x in (0..width).step_by(8) {
                        let p = image.get_pixel(x, y).0;
                        sum += 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32;
                        count += 1;
                    }
                }
                self.dropped_dark = count > 0 && sum / count as f32 / 255.0 < 0.5;
                self.dropped_image = Some((image.into_raw(), width, height));
            }
            Err(e) => ctx.toast(Some(Icon::Warning), format!("Cannot open image: {e}")),
        }
        ctx.request_repaint();
    }
}

/// Counts heap allocations, for the frame budget.
struct Counting;

static ALLOCATIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { std::alloc::System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { std::alloc::System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Heap allocations and reallocations since the start.
pub(crate) fn allocations() -> u64 {
    ALLOCATIONS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Options of the showcase window.
pub fn options() -> Options {
    Options { title: "rust-glass showcase".into(), size: (1180.0, 800.0), ..Default::default() }
}

/// Renders the fold of the sidebar's wallpaper picker frame by frame at
/// `fps` frames per second into `dir` (PNG crops around the picker and a
/// `times.txt`), in the motion style `style` (Calm, Normal, Bouncy, Jelly),
/// for slow motion review. See `src/bin/fold.rs`.
pub fn fold_capture(dir: &str, fps: f64, style: &str) -> Result<(), String> {
    capture::fold(dir, fps, style)
}

/// Runs the showcase with command line `args`: a window, or one of the
/// renders and measurements described at the top of this file.
pub fn main_with_args(args: Vec<String>) {
    let folder = |flag: &str| {
        let i = args.iter().position(|a| a == flag)?;
        Some(args.get(i + 1).cloned().unwrap_or_else(|| "captures".into()))
    };
    if let Some(q) = folder("--quality") {
        let q = match q.as_str() {
            "full" => Quality::Full,
            "reduced" => Quality::Reduced,
            "low" => Quality::Low,
            _ => Quality::Auto,
        };
        let _ = capture::QUALITY.set(q);
    }
    if let Some(size) = folder("--size") {
        match capture::parse_size(&size) {
            Some(s) => {
                let _ = capture::SIZE.set(s);
            }
            None => {
                eprintln!("--size takes WIDTHxHEIGHT@PIXELS_PER_POINT, such as 2772x1240@1.77");
                std::process::exit(2);
            }
        }
    }
    if let Some(name) = folder("--glass") {
        match GlassStyle::PRESETS.iter().find(|p| p.0.eq_ignore_ascii_case(&name)) {
            Some(p) => {
                let _ = capture::GLASS.set(p.1);
            }
            None => {
                eprintln!("--glass takes default, frosted, crystal or lite");
                std::process::exit(2);
            }
        }
    }
    let compare = args.iter().position(|a| a == "--compare").map(|i| (args.get(i + 1), args.get(i + 2)));
    if let Some(dir) = folder("--morph") {
        if let Err(e) = capture::morph(&dir) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--breakdown") {
        if let Err(e) = soak::breakdown() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--transitions") {
        if let Err(e) = soak::transitions() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(file) = folder("--soak") {
        let rounds = folder("--rounds").and_then(|r| r.parse().ok()).unwrap_or(8);
        if let Err(e) = soak::run(&file, rounds) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(dir) = folder("--glassref") {
        if let Err(e) = glassref::run(&dir) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(dir) = folder("--wave") {
        if let Err(e) = capture::wave(&dir) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(dir) = folder("--search") {
        if let Err(e) = capture::search(&dir) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(dir) = folder("--audit") {
        let appearance = match folder("--appearance").as_deref() {
            Some("light") => 1,
            Some("dark") => 2,
            _ => 0,
        };
        let _ = capture::MODES.set((appearance, folder("--a11y").unwrap_or_default()));
        if let Err(e) = capture::audit(&dir) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(dir) = folder("--phone") {
        if let Err(e) = capture::phone(&dir) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let result = match (folder("--capture"), folder("--preview"), folder("--motion")) {
        _ if compare.is_some() => match compare {
            Some((Some(base), Some(head))) => bench::compare(base, head),
            _ => Err("usage: --compare BASE HEAD, each a file or a list of files separated by commas".into()),
        },
        _ if folder("--bench").is_some() => bench::run(&folder("--bench").unwrap_or_default()),
        (Some(dir), _, _) => capture::pages(&dir),
        (_, Some(dir), _) => capture::preview(&dir),
        (_, _, Some(dir)) => capture::motion(&dir),
        #[cfg(not(target_os = "android"))]
        _ => run(options(), Showcase::new()),
        #[cfg(target_os = "android")]
        _ => Err("on Android, the showcase starts from its activity".into()),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
