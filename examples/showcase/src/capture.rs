//! Renders the showcase without a window: every page with timings
//! (`--capture`), and the pictures and clips of the preview folder
//! (`--preview`). Widgets are found through the rectangles the pages mark,
//! so the scripts keep working when the layout changes.

use rust_glass::headless::Headless;
use rust_glass::input::{Event, Key};
use rust_glass::prelude::*;

use crate::Showcase;
use crate::pages::Page;

pub(crate) const DT: f32 = 1.0 / 60.0;

/// Wallpapers by index into `art::WALLPAPERS`.
pub(crate) const DUNES: usize = 0;
pub(crate) const PETALS: usize = 1;
pub(crate) const AURORA: usize = 2;
pub(crate) const RIBBONS: usize = 3;
pub(crate) const GRID: usize = 4;

/// The wallpaper each page is captured on.
pub(crate) fn wallpaper_for(page: Page) -> usize {
    match page {
        Page::Player | Page::Text => DUNES,
        Page::Buttons | Page::Menus | Page::Feedback | Page::Lists | Page::Motion => PETALS,
        Page::Controls | Page::Windows => AURORA,
        Page::Selection | Page::Settings | Page::Lab | Page::Waves => RIBBONS,
    }
}

/// A headless showcase with helpers to drive it.
pub(crate) struct Rig {
    pub(crate) host: Headless,
    pub(crate) app: Showcase,
}

/// The quality step of headless renders, from `--quality`.
pub(crate) static QUALITY: std::sync::OnceLock<Quality> = std::sync::OnceLock::new();

/// The glass style of headless renders, from `--glass`.
pub(crate) static GLASS: std::sync::OnceLock<GlassStyle> = std::sync::OnceLock::new();

/// The appearance and accessibility settings of `--audit`, from
/// `--appearance light|dark` and `--a11y` (a list of reduce-transparency,
/// increase-contrast, reduce-motion and no-adapt, separated by commas).
pub(crate) static MODES: std::sync::OnceLock<(usize, String)> = std::sync::OnceLock::new();

/// Pixel size and pixels per point of `--capture` and `--bench`, from
/// `--size WxH@PPP`, for example the safe area of a phone.
pub(crate) static SIZE: std::sync::OnceLock<(u32, u32, f32)> = std::sync::OnceLock::new();

/// The size of the page renders: 1770 x 1170 at 1.5 unless `--size` says else.
pub(crate) fn page_size() -> (u32, u32, f32) {
    SIZE.get().copied().unwrap_or((1770, 1170, 1.5))
}

/// Reads `WxH@PPP`.
pub(crate) fn parse_size(s: &str) -> Option<(u32, u32, f32)> {
    let (wh, ppp) = s.split_once('@')?;
    let (w, h) = wh.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?, ppp.parse().ok()?))
}

impl Rig {
    pub(crate) fn new(width: u32, height: u32, pixels_per_point: f32) -> Result<Self, String> {
        let mut host = Headless::new(width, height, pixels_per_point)?;
        if let Some(q) = QUALITY.get() {
            host.ctx.quality = *q;
        }
        if let Some(g) = GLASS.get() {
            host.ctx.theme.glass_style = *g;
        }
        let mut app = Showcase::new();
        app.sync_wallpaper = true;
        app.setup(&mut host.ctx);
        Ok(Self { host, app })
    }

    pub(crate) fn step(&mut self, events: &[Event]) {
        self.host.step(&mut self.app, DT as f64, events);
    }

    pub(crate) fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.step(&[]);
        }
    }

    pub(crate) fn settle(&mut self, seconds: f64) {
        self.host.settle(&mut self.app, seconds);
    }

    /// Opens `page` on `wallpaper` with the pointer outside the window.
    pub(crate) fn open(&mut self, page: Page, wallpaper: usize) {
        self.app.page = page;
        self.app.wallpaper = wallpaper;
        self.step(&[Event::PointerUp, Event::Key(Key::Escape)]);
        self.step(&[Event::PointerMoved(vec2(-50.0, -50.0))]);
        self.settle(1.5);
    }

    pub(crate) fn mark(&self, name: &str) -> Vec2 {
        self.rect(name).center()
    }

    pub(crate) fn rect(&self, name: &str) -> Rect {
        self.app.pages.marks.rect(name)
    }

    /// Where the thumb of the marked slider sits at `value`, from 0 to 1.
    pub(crate) fn slider_point(&self, name: &str, value: f32) -> Vec2 {
        let rect = self.rect(name);
        // The thumb is 37 points wide and travels inside the track.
        vec2(rect.min.x + 18.5 + (rect.width() - 37.0) * value, rect.center().y)
    }

    pub(crate) fn move_to(&mut self, at: Vec2) {
        self.step(&[Event::PointerMoved(at)]);
    }

    pub(crate) fn press(&mut self, at: Vec2) {
        self.move_to(at);
        self.step(&[Event::PointerDown]);
    }

    pub(crate) fn click(&mut self, at: Vec2) {
        self.press(at);
        self.step(&[Event::PointerUp]);
    }

    /// Moves the held pointer from `from` to `to` in `frames` eased steps.
    pub(crate) fn drag(&mut self, from: Vec2, to: Vec2, frames: usize) {
        for i in 1..=frames {
            let t = i as f32 / frames as f32;
            self.move_to(from.lerp(to, t * t * (3.0 - 2.0 * t)));
        }
    }

    /// Scrolls the page until the marked widget is in the upper part of the
    /// window.
    pub(crate) fn reveal(&mut self, name: &str) {
        let below = self.mark(name).y - self.host.ctx.screen.height() * 0.4;
        if below > 0.0 {
            let over = vec2(self.mark(name).x, self.host.ctx.screen.height() * 0.5);
            self.scroll(over, below);
        }
    }

    pub(crate) fn scroll(&mut self, over: Vec2, amount: f32) {
        self.move_to(over);
        self.step(&[Event::Scroll(vec2(0.0, -amount))]);
        self.settle(1.5);
    }

    pub(crate) fn save(&self, path: &str) -> Result<(), String> {
        let (width, height) = self.size();
        image::save_buffer(path, &self.host.pixels(), width, height, image::ColorType::Rgba8)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        let screen = self.host.ctx.screen.size() * self.host.ctx.pixels_per_point;
        (screen.x.round() as u32, screen.y.round() as u32)
    }
}

/// Renders every page and a set of interactions to `dir`, and writes the
/// timings to `report.txt`.
pub fn pages(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (w, h, ppp) = page_size();
    let mut rig = Rig::new(w, h, ppp)?;
    let mut report = format!("{} at {w} x {h}, {ppp} pixels per point\n", rig.host.describe());
    for (i, page) in Page::ALL.iter().enumerate() {
        rig.open(*page, wallpaper_for(*page));
        // Average over steady frames.
        let (mut ui_ms, mut encode_ms) = (0.0, 0.0);
        for _ in 0..30 {
            rig.step(&[]);
            ui_ms += rig.host.info.ui_ms / 30.0;
            encode_ms += rig.host.info.encode_ms / 30.0;
        }
        let gpu = rig.host.info.gpu;
        let gpu_ms = gpu.gpu_ms.map_or("n/a".to_string(), |ms| format!("{ms:.2}"));
        report += &format!(
            "{:<20} ui {ui_ms:.2} ms, encode {encode_ms:.2} ms, gpu {gpu_ms} ms, {} passes, {} glass, {} shapes, {} kpx captured, {} kpx redrawn\n",
            page.title(),
            gpu.passes,
            gpu.glasses,
            gpu.shapes,
            gpu.captured_px / 1000,
            gpu.redrawn_px / 1000
        );
        rig.save(&format!("{dir}/page_{i:02}.png"))?;
    }

    let shot = |rig: &mut Rig, name: &str| rig.save(&format!("{dir}/shot_{name}.png"));

    // A page coming into focus right after switching to it.
    rig.open(Page::Buttons, PETALS);
    rig.app.page = Page::Feedback;
    rig.wait(6);
    shot(&mut rig, "page_appear")?;

    rig.open(Page::Buttons, PETALS);
    rig.press(rig.mark("regular button"));
    rig.wait(30);
    shot(&mut rig, "press")?;

    rig.open(Page::Buttons, PETALS);
    rig.reveal("split button");
    rig.click(rig.mark("split button"));
    rig.wait(7);
    shot(&mut rig, "split")?;
    rig.wait(60);
    shot(&mut rig, "split_open")?;

    rig.open(Page::Menus, PETALS);
    rig.click(rig.mark("options menu"));
    rig.wait(8);
    shot(&mut rig, "menu")?;
    rig.wait(60);
    shot(&mut rig, "menu_open")?;

    rig.open(Page::Player, DUNES);
    rig.scroll(rig.mark("player content"), 260.0);
    shot(&mut rig, "scroll")?;

    // An album cover grows from the grid into the detail view.
    rig.open(Page::Player, DUNES);
    rig.scroll(rig.mark("player content"), -1000.0);
    rig.click(rig.mark("first album"));
    rig.wait(8);
    shot(&mut rig, "album_morph")?;
    rig.wait(60);
    shot(&mut rig, "album")?;
    rig.click(rig.mark("album back"));
    rig.settle(2.0);

    rig.open(Page::Selection, RIBBONS);
    let tabs = rig.mark("tab bar");
    rig.press(tabs - vec2(115.5, 0.0));
    rig.wait(16);
    rig.drag(tabs - vec2(115.5, 0.0), tabs - vec2(30.0, 0.0), 14);
    shot(&mut rig, "tabs")?;

    rig.open(Page::Controls, AURORA);
    let switch = rig.rect("wifi switch");
    let thumb = vec2(switch.max.x - 20.0, switch.center().y);
    rig.press(thumb);
    rig.wait(16);
    rig.drag(thumb, thumb - vec2(16.0, 0.0), 14);
    shot(&mut rig, "switch")?;

    rig.open(Page::Feedback, PETALS);
    rig.click(rig.mark("alert button"));
    rig.wait(9);
    shot(&mut rig, "alert_forming")?;
    rig.wait(51);
    shot(&mut rig, "alert")?;

    rig.open(Page::Feedback, PETALS);
    rig.click(rig.mark("toast button"));
    rig.wait(50);
    shot(&mut rig, "toast")?;
    // Let the toast leave before the next shot.
    rig.settle(3.0);

    rig.open(Page::Windows, AURORA);
    rig.click(rig.mark("sheet button"));
    rig.wait(10);
    shot(&mut rig, "sheet_forming")?;
    rig.wait(60);
    shot(&mut rig, "sheet")?;

    rig.open(Page::Lists, PETALS);
    rig.scroll(rig.mark("long list") + vec2(0.0, -150.0), 720.0);
    shot(&mut rig, "lists")?;
    let tasks = rig.rect("task list");
    let first = vec2(tasks.min.x + 60.0, tasks.min.y + 20.0);
    rig.press(first);
    rig.wait(16);
    rig.drag(first, first + vec2(10.0, 140.0), 14);
    rig.wait(20);
    shot(&mut rig, "reorder")?;

    rig.open(Page::Lists, PETALS);
    rig.scroll(rig.mark("long list") + vec2(0.0, -150.0), 720.0);
    let todo = rig.rect("todo list");
    let card = vec2(todo.min.x + 60.0, todo.min.y + 20.0);
    rig.press(card);
    rig.wait(16);
    rig.drag(card, rig.mark("done list"), 14);
    rig.wait(20);
    shot(&mut rig, "drop")?;

    // Light content over a dark wallpaper: small glass switches to dark.
    rig.app.appearance = 1;
    rig.open(Page::Buttons, AURORA);
    shot(&mut rig, "adapt")?;
    rig.app.appearance = 0;

    rig.host.ctx.theme.glass_tint = 1.0;
    rig.open(Page::Player, DUNES);
    shot(&mut rig, "tinted")?;
    rig.host.ctx.theme.glass_tint = Theme::DEFAULT_GLASS_TINT;

    rig.host.ctx.theme.reduce_transparency = true;
    rig.host.ctx.theme.increase_contrast = true;
    rig.open(Page::Player, DUNES);
    shot(&mut rig, "accessibility")?;

    std::fs::write(format!("{dir}/report.txt"), &report).map_err(|e| e.to_string())?;
    println!("{report}");
    Ok(())
}

/// Renders the pictures of the preview folder to `dir`, and the clips as
/// numbered frames in `dir/frames-NAME`, 30 per second.
pub fn preview(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut rig = Rig::new(2360, 1560, 2.0)?;
    let save = |rig: &Rig, name: &str| rig.save(&format!("{dir}/{name}.png"));

    // The material lab with each kind of glass. Lens positions are relative
    // to the page, which starts 260 points from the left here.
    let lab_shots = [
        ("lab-clear", Material::CLEAR, vec2(645.0, 190.0), 200.0, RIBBONS),
        ("lab-lens", Material::LENS.scaled(3.2), vec2(620.0, 195.0), 190.0, RIBBONS),
        ("lab-thick", Material::THICK, vec2(640.0, 190.0), 210.0, RIBBONS),
        ("lab-regular", Material::REGULAR, vec2(300.0, 130.0), 160.0, RIBBONS),
        ("lab-grid", Material::CLEAR, vec2(645.0, 190.0), 200.0, GRID),
    ];
    for (name, material, position, size, wallpaper) in lab_shots {
        rig.open(Page::Lab, wallpaper);
        let lab = &mut rig.app.pages.lab;
        (lab.material, lab.position, lab.size) = (material, position, size);
        rig.settle(2.0);
        save(&rig, name)?;
    }

    rig.open(Page::Player, DUNES);
    save(&rig, "player")?;
    let tabs = rig.mark("player tab bar");
    let tab = |i: usize| vec2(tabs.x - 115.5 + 77.0 * i as f32, tabs.y);
    rig.press(tab(0));
    rig.wait(20);
    rig.drag(tab(0), tab(2), 24);
    rig.wait(24);
    save(&rig, "player-blob")?;
    rig.open(Page::Player, AURORA);
    rig.scroll(rig.mark("player content"), 90.0);
    save(&rig, "player-dark")?;

    for (name, page) in [
        ("buttons", Page::Buttons),
        ("segments", Page::Selection),
        ("fields", Page::Text),
        ("feedback", Page::Feedback),
        ("windows", Page::Windows),
        ("lists", Page::Lists),
        ("settings", Page::Settings),
    ] {
        rig.open(page, wallpaper_for(page));
        save(&rig, name)?;
    }

    rig.open(Page::Buttons, PETALS);
    rig.reveal("split button");
    rig.click(rig.mark("split button"));
    rig.settle(2.0);
    save(&rig, "buttons-split")?;

    rig.open(Page::Controls, AURORA);
    rig.press(rig.slider_point("volume slider", 0.6));
    rig.wait(40);
    save(&rig, "sliders")?;

    rig.open(Page::Menus, PETALS);
    rig.click(rig.mark("options menu"));
    rig.settle(1.5);
    save(&rig, "menu")?;

    rig.open(Page::Player, DUNES);
    rig.scroll(rig.mark("player content"), -1000.0);
    rig.click(rig.mark("first album"));
    rig.settle(2.0);
    save(&rig, "player-album")?;
    rig.click(rig.mark("album back"));
    rig.settle(2.0);

    // Clips. Each also gets the rectangle to crop it to, in pixels, in
    // `crops.txt`: name, x, y, width and height.
    let mut crops = String::new();
    let mut crop = |rig: &Rig, name: &str, area: Rect| {
        let scale = rig.host.ctx.pixels_per_point;
        let (min, size) = (area.min * scale, area.size() * scale);
        let even = |v: f32| (v / 2.0).round() as i32 * 2;
        crops += &format!("{name} {} {} {} {}\n", even(min.x), even(min.y), even(size.x), even(size.y));
    };
    let clip = |rig: &mut Rig, name: &str, frames: usize, events: &mut dyn FnMut(usize) -> Vec<Event>| {
        let folder = format!("{dir}/frames-{name}");
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        for i in 0..frames {
            let list = events(i);
            rig.step(&list);
            if i % 2 == 0 {
                rig.save(&format!("{folder}/{:04}.png", i / 2))?;
            }
        }
        Ok::<(), String>(())
    };
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    // Moves through `keys` one every `per` frames after `start`.
    let along = |keys: &[Vec2], i: usize, start: usize, per: f32| {
        let t = (i as f32 - start as f32) / per;
        let k = (t.max(0.0) as usize).min(keys.len() - 2);
        keys[k].lerp(keys[k + 1], ease((t - k as f32).clamp(0.0, 1.0)))
    };

    rig.open(Page::Player, DUNES);
    let tabs = rig.mark("player tab bar");
    let tab = |i: usize| vec2(tabs.x - 115.5 + 77.0 * i as f32, tabs.y);
    let keys = [tab(0), tab(3), tab(1), tab(2)];
    crop(&rig, "tabs", rig.rect("player tab bar").expand2(vec2(40.0, 34.0)));
    clip(&mut rig, "tabs", 210, &mut |i| {
        let mut events = vec![Event::PointerMoved(along(&keys, i, 20, 34.0))];
        match i {
            4 => events.push(Event::PointerDown),
            176 => events.push(Event::PointerUp),
            _ => {}
        }
        events
    })?;

    rig.open(Page::Buttons, PETALS);
    rig.reveal("split button");
    let plus = rig.mark("split button");
    let button = rig.rect("split button");
    // The button and its four drops, which open to the right.
    let drops = Rect::from_min_size(button.min, vec2(button.width() * 5.0 + 48.0, button.height()));
    crop(&rig, "split", drops.expand2(vec2(24.0, 24.0)));
    clip(&mut rig, "split", 210, &mut |i| match i {
        0 => vec![Event::PointerMoved(plus)],
        12 | 86 | 140 | 158 => vec![Event::PointerDown],
        18 | 92 | 144 | 162 => vec![Event::PointerUp],
        _ => vec![],
    })?;

    rig.open(Page::Controls, AURORA);
    let keys: Vec<Vec2> =
        [0.6, 0.95, 0.15, 0.8, 0.4, 0.6].iter().map(|v| rig.slider_point("volume slider", *v)).collect();
    crop(&rig, "slider", rig.rect("volume slider").expand2(vec2(30.0, 22.0)));
    clip(&mut rig, "slider", 270, &mut |i| {
        let mut events = vec![Event::PointerMoved(along(&keys, i, 36, 32.0))];
        match i {
            10 => events.push(Event::PointerDown),
            222 => events.push(Event::PointerUp),
            _ => {}
        }
        events
    })?;
    std::fs::write(format!("{dir}/crops.txt"), crops).map_err(|e| e.to_string())
}

/// The fold of the wallpaper picker, frame by frame: see
/// [`crate::fold_capture`].
pub(crate) fn fold(dir: &str, fps: f64, style: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut rig = Rig::new(1770, 1170, 1.5)?;
    let m = MotionStyle::PRESETS.iter().find(|p| p.0.eq_ignore_ascii_case(style)).map(|p| p.1);
    rig.host.ctx.theme.motion = m;
    rig.open(Page::Menus, PETALS);
    let picker = rig.rect("wallpaper picker");
    // Open it, let it land, then dismiss it with a press beside it.
    rig.click(picker.center());
    rig.step(&[Event::PointerMoved(vec2(900.0, 300.0))]);
    rig.settle(1.5);
    let outside = vec2(picker.max.x + 420.0, picker.center().y + 260.0);
    let ppp = rig.host.ctx.pixels_per_point;
    // The picker and the menu above or below it, within the window.
    let (w, h) = rig.size();
    let (wp, hp) = (w as f32 / ppp, h as f32 / ppp);
    let top = (picker.center().y - 300.0).max(0.0);
    let bottom = (picker.center().y + 300.0).min(hp);
    let left = (picker.min.x - 20.0).max(0.0);
    let right = (picker.max.x + 20.0).min(wp);
    let (x0, y0) = ((left * ppp) as u32, (top * ppp) as u32);
    let (cw, ch) = (((right - left) * ppp) as u32 & !1, ((bottom - top) * ppp) as u32 & !1);
    let dt = 1.0 / fps;
    let mut times = String::new();
    let frames = (0.9 * fps) as usize;
    for i in 0..frames {
        let events = match i {
            0 => vec![Event::PointerMoved(outside), Event::PointerDown],
            1 => vec![Event::PointerUp],
            _ => vec![],
        };
        rig.host.step(&mut rig.app, dt, &events);
        let px = rig.host.pixels();
        let mut out = Vec::with_capacity((cw * ch * 4) as usize);
        for y in y0..y0 + ch {
            let a = ((y * w + x0) * 4) as usize;
            out.extend_from_slice(&px[a..a + (cw * 4) as usize]);
        }
        image::save_buffer(format!("{dir}/{i:04}.png"), &out, cw, ch, image::ColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        times += &format!("close {i:04} {:.5}\n", i as f64 * dt);
    }
    std::fs::write(format!("{dir}/times.txt"), times).map_err(|e| e.to_string())
}

/// Renders the opening of the wallpaper picker and of the options menu of
/// the Menus page, frame by frame at 120 per second, cropped round the
/// button: `dir/NAME/NNNN.png`.
pub(crate) fn open(dir: &str) -> Result<(), String> {
    for name in ["wallpaper picker", "options menu"] {
        let out_dir = format!("{dir}/{}", name.replace(' ', "_"));
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        let mut rig = Rig::new(1770, 1170, 1.5)?;
        rig.open(Page::Menus, PETALS);
        let button = rig.rect(name);
        let ppp = rig.host.ctx.pixels_per_point;
        let (w, h) = rig.size();
        let (wp, hp) = (w as f32 / ppp, h as f32 / ppp);
        let (left, right) = ((button.min.x - 40.0).max(0.0), (button.max.x + 160.0).min(wp));
        let (top, bottom) = ((button.center().y - 200.0).max(0.0), (button.center().y + 200.0).min(hp));
        let (x0, y0) = ((left * ppp) as u32, (top * ppp) as u32);
        let (cw, ch) = (((right - left) * ppp) as u32 & !1, ((bottom - top) * ppp) as u32 & !1);
        let away = vec2(button.max.x + 420.0, button.max.y + 300.0);
        rig.press(button.center());
        for i in 0..36 {
            let events = match i {
                0 => vec![Event::PointerUp],
                1 => vec![Event::PointerMoved(away)],
                _ => vec![],
            };
            rig.host.step(&mut rig.app, 1.0 / 120.0, &events);
            let px = rig.host.pixels();
            let mut out = Vec::with_capacity((cw * ch * 4) as usize);
            for y in y0..y0 + ch {
                let a = ((y * w + x0) * 4) as usize;
                out.extend_from_slice(&px[a..a + (cw * 4) as usize]);
            }
            image::save_buffer(format!("{out_dir}/{i:04}.png"), &out, cw, ch, image::ColorType::Rgba8)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Renders motion as numbered frames, 60 per second, in `dir/NAME/`: the
/// drops of the Lists page, button and tab presses in light and dark, and the
/// album view opening. Frame timings of the album go to `dir/album.txt`.
pub fn motion(dir: &str) -> Result<(), String> {
    let mut rig = Rig::new(1770, 1170, 1.5)?;
    let record = |rig: &mut Rig, name: &str, frames: usize, events: &mut dyn FnMut(usize) -> Vec<Event>| {
        let folder = format!("{dir}/{name}");
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        for i in 0..frames {
            let list = events(i);
            rig.step(&list);
            rig.save(&format!("{folder}/{i:04}.png"))?;
        }
        Ok::<(), String>(())
    };

    // Reorder: the first task goes down two places and is let go.
    rig.open(Page::Lists, PETALS);
    rig.scroll(rig.mark("long list") + vec2(0.0, -150.0), 720.0);
    let tasks = rig.rect("task list");
    let first = vec2(tasks.min.x + 60.0, tasks.min.y + 20.0);
    let to = first + vec2(14.0, 100.0);
    record(&mut rig, "reorder", 90, &mut |i| match i {
        0 => vec![Event::PointerMoved(first), Event::PointerDown],
        1..=10 => vec![],
        11..=24 => {
            let t = (i - 10) as f32 / 14.0;
            vec![Event::PointerMoved(first.lerp(to, t * t * (3.0 - 2.0 * t)))]
        }
        40 => vec![Event::PointerUp],
        _ => vec![],
    })?;

    // Between lists: a card from "To do" is let go over "Done", away from
    // where it will land.
    rig.open(Page::Lists, PETALS);
    rig.scroll(rig.mark("long list") + vec2(0.0, -150.0), 720.0);
    let todo = rig.rect("todo list");
    let done = rig.rect("done list");
    let card = vec2(todo.min.x + 60.0, todo.min.y + 50.0);
    let over = vec2(done.center().x + 40.0, done.max.y - 30.0);
    record(&mut rig, "between", 90, &mut |i| match i {
        0 => vec![Event::PointerMoved(card), Event::PointerDown],
        1..=10 => vec![],
        11..=30 => {
            let t = (i - 10) as f32 / 20.0;
            vec![Event::PointerMoved(card.lerp(over, t * t * (3.0 - 2.0 * t)))]
        }
        40 => vec![Event::PointerUp],
        _ => vec![],
    })?;

    // Presses held for half a second, in light and dark.
    for (name, appearance) in [("press_light", 1), ("press_dark", 2)] {
        rig.app.appearance = appearance;
        rig.open(Page::Buttons, PETALS);
        let at = rig.mark("regular button") + vec2(-20.0, 4.0);
        record(&mut rig, name, 70, &mut |i| match i {
            0 => vec![Event::PointerMoved(at), Event::PointerDown],
            30 => vec![Event::PointerUp],
            _ => vec![],
        })?;
    }
    for (name, appearance) in [("tabs_light", 1), ("tabs_dark", 2)] {
        rig.app.appearance = appearance;
        rig.open(Page::Selection, RIBBONS);
        let tabs = rig.mark("tab bar");
        let from = tabs - vec2(115.5, 0.0);
        let to = tabs - vec2(0.0, 0.0);
        record(&mut rig, name, 100, &mut |i| match i {
            0 => vec![Event::PointerMoved(from), Event::PointerDown],
            21..=40 => {
                let t = (i - 20) as f32 / 20.0;
                vec![Event::PointerMoved(from.lerp(to, t * t * (3.0 - 2.0 * t)))]
            }
            60 => vec![Event::PointerUp],
            _ => vec![],
        })?;
    }
    rig.app.appearance = 0;

    // The album view, opened and closed three times, with the time of each
    // frame.
    let mut report = String::new();
    rig.open(Page::Player, DUNES);
    rig.scroll(rig.mark("player content"), -1000.0);
    for round in 0..3 {
        rig.click(rig.mark("first album"));
        for i in 0..40 {
            let t = std::time::Instant::now();
            rig.step(&[]);
            let wall = t.elapsed().as_secs_f64() * 1000.0;
            let info = &rig.host.info;
            let gpu = info.gpu.gpu_ms_last.map_or("n/a".into(), |ms| format!("{ms:.2}"));
            report += &format!(
                "open {round} frame {i:02}: wall {wall:.2} ms, ui {:.2} ms, gpu {gpu} ms, {} passes, {} kpx captured
",
                info.ui_ms,
                info.gpu.passes,
                info.gpu.captured_px / 1000
            );
        }
        rig.click(rig.mark("album back"));
        rig.settle(2.0);
    }
    std::fs::write(format!("{dir}/album.txt"), report).map_err(|e| e.to_string())
}

/// Renders the phone layout: the home screen and every page, at the size of
/// `--size` or a 1240 x 2772 phone at 3.5 pixels per point, with the safe
/// area of its status and navigation bars.
pub fn phone(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (w, h, ppp) = SIZE.get().copied().unwrap_or((1240, 2772, 3.5));
    let mut rig = Rig::new(w, h, ppp)?;
    // Status bar on top, gesture bar at the bottom, as on a phone.
    rig.host.ctx.set_insets([0.0, 139.0 / ppp, 0.0, 56.0 / ppp, 0.0]);
    rig.app.wallpaper = DUNES;
    rig.step(&[Event::PointerMoved(vec2(-50.0, -50.0))]);
    rig.settle(1.5);
    rig.save(&format!("{dir}/home.png"))?;
    for (i, page) in Page::ALL.iter().enumerate() {
        rig.app.wallpaper = wallpaper_for(*page);
        rig.app.nav.open = Some(*page);
        rig.settle(1.5);
        rig.save(&format!("{dir}/page_{i:02}.png"))?;
        if *page == Page::Player {
            rig.click(rig.mark("first album"));
            rig.settle(1.5);
            rig.save(&format!("{dir}/album.png"))?;
            rig.step(&[Event::Key(Key::Escape)]);
            rig.settle(1.0);
        }
        if *page == Page::Buttons {
            rig.reveal("split button");
            rig.click(rig.mark("split button"));
            rig.wait(60);
            rig.save(&format!("{dir}/split.png"))?;
            rig.click(rig.mark("split button"));
            rig.settle(1.0);
        }
        rig.app.nav.open = None;
        rig.settle(1.0);
    }
    Ok(())
}

/// Renders the phone layout for a review of every screen: the home screen and
/// each page from top to bottom, a screen at a time, in the appearance and
/// accessibility settings of [`MODES`] and the glass style of `--glass`.
pub fn audit(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (w, h, ppp) = SIZE.get().copied().unwrap_or((1240, 2772, 3.5));
    let mut rig = Rig::new(w, h, ppp)?;
    rig.host.ctx.set_insets([0.0, 139.0 / ppp, 0.0, 56.0 / ppp, 0.0]);
    if let Some((appearance, a11y)) = MODES.get() {
        rig.app.appearance = *appearance;
        let t = &mut rig.host.ctx.theme;
        for word in a11y.split(',').map(str::trim) {
            match word {
                "reduce-transparency" => t.reduce_transparency = true,
                "increase-contrast" => t.increase_contrast = true,
                "reduce-motion" => t.reduce_motion = true,
                "no-adapt" => t.adaptive = false,
                "" => {}
                other => return Err(format!("--a11y does not know {other}")),
            }
        }
    }
    rig.app.wallpaper = DUNES;
    rig.step(&[Event::Touch(true), Event::PointerMoved(vec2(-50.0, -50.0))]);
    rig.settle(1.5);
    let screen = rig.host.ctx.screen;
    let over = vec2(screen.width() * 0.5, screen.height() * 0.55);
    let step = screen.height() * 0.7;
    // A screen at a time until it no longer moves, at most twelve.
    let shoot = |rig: &mut Rig, name: &str| -> Result<(), String> {
        let mut last = Vec::new();
        for k in 0..12 {
            let px = rig.host.pixels();
            if px == last {
                break;
            }
            rig.save(&format!("{dir}/{name}_{k:02}.png"))?;
            last = px;
            rig.scroll(over, step);
            // A finger leaves no hover behind.
            rig.step(&[Event::PointerLeft]);
        }
        Ok(())
    };
    shoot(&mut rig, "home")?;
    for (i, page) in Page::ALL.iter().enumerate() {
        rig.app.wallpaper = wallpaper_for(*page);
        rig.app.nav.open = Some(*page);
        rig.settle(1.5);
        let name = format!("page_{i:02}_{}", page.title().to_lowercase().replace([' ', '&'], "_").replace("__", "_"));
        shoot(&mut rig, &name)?;
        rig.app.nav.open = None;
        rig.settle(1.0);
    }
    // Menus, pickers, alerts, sheets and toasts, a second after they open.
    let opens = [
        (Page::Menus, "options menu", "open_options_menu"),
        (Page::Motion, "curve picker", "open_curve_picker"),
        (Page::Buttons, "split button", "open_split_button"),
        (Page::Buttons, "search button", "open_search_bar"),
        (Page::Feedback, "alert button", "open_alert"),
        (Page::Feedback, "toast button", "open_toast"),
        (Page::Windows, "sheet button", "open_sheet"),
    ];
    for (page, mark, name) in opens {
        rig.app.wallpaper = wallpaper_for(page);
        rig.app.nav.open = Some(page);
        rig.settle(1.5);
        rig.scroll(over, -20000.0);
        rig.reveal(mark);
        rig.click(rig.mark(mark));
        rig.step(&[Event::PointerLeft]);
        rig.wait(60);
        rig.save(&format!("{dir}/{name}.png"))?;
        rig.step(&[Event::Key(Key::Escape)]);
        rig.settle(1.0);
        rig.app.nav.open = None;
        rig.settle(1.0);
    }
    Ok(())
}

/// Renders the morph menu frame by frame at Bouncy and Jelly: opening,
/// dismissed, and closing on a chosen row. Frames are 1/60 s apart.
pub fn morph(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (name, style) in [("bouncy", MotionStyle::BOUNCY), ("jelly", MotionStyle::JELLY)] {
        let mut rig = Rig::new(1770, 1170, 1.5)?;
        rig.host.ctx.theme.motion = Some(style);
        rig.open(Page::Menus, PETALS);
        let button = rig.rect("options menu");
        let away = vec2(button.max.x + 420.0, button.max.y + 300.0);
        let shoot = |rig: &mut Rig, part: &str, frames: usize| -> Result<(), String> {
            for f in 0..frames {
                rig.save(&format!("{dir}/{name}_{part}_{f:02}.png"))?;
                rig.step(&[]);
            }
            Ok(())
        };
        rig.press(button.center());
        rig.step(&[Event::PointerUp]);
        rig.move_to(away);
        shoot(&mut rig, "open", 48)?;
        rig.click(away);
        // Two seconds: glass still settling after the menu folded shows.
        shoot(&mut rig, "dismiss", 120)?;
        rig.settle(1.0);
        rig.click(button.center());
        rig.move_to(away);
        rig.settle(1.5);
        rig.click(vec2(button.min.x + 60.0, button.min.y + 8.0 + 18.0));
        shoot(&mut rig, "chosen", 30)?;
    }
    Ok(())
}

/// Renders the search button opening into a bar and closing again, frame by
/// frame (1/60 s apart), on a phone-sized screen.
pub fn search(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (w, h, ppp) = (1240, 2772, 3.5);
    let mut rig = Rig::new(w, h, ppp)?;
    rig.host.ctx.set_insets([0.0, 139.0 / ppp, 0.0, 56.0 / ppp, 0.0]);
    rig.app.wallpaper = PETALS;
    rig.app.nav.open = Some(Page::Buttons);
    rig.settle(1.5);
    rig.reveal("search button");
    let at = rig.mark("search button");
    rig.step(&[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown]);
    rig.step(&[Event::PointerUp]);
    for f in 0..40 {
        rig.save(&format!("{dir}/open_{f:02}.png"))?;
        rig.step(&[]);
    }
    rig.settle(1.0);
    rig.step(&[Event::Text("glass".into())]);
    rig.settle(0.5);
    rig.save(&format!("{dir}/typed.png"))?;
    rig.step(&[Event::Key(Key::Escape)]);
    for f in 0..30 {
        rig.save(&format!("{dir}/close_{f:02}.png"))?;
        rig.step(&[]);
    }
    Ok(())
}

/// Renders the payment wave on a phone-sized screen: Confirm sends it up the
/// screen, then the avatar sends a ring. A frame every tenth of a second.
pub fn wave(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (w, h, ppp) = (1240, 2772, 3.5);
    let mut rig = Rig::new(w, h, ppp)?;
    rig.host.ctx.set_insets([0.0, 139.0 / ppp, 0.0, 56.0 / ppp, 0.0]);
    rig.app.nav.open = Some(Page::Waves);
    rig.settle(1.5);
    rig.save(&format!("{dir}/rest.png"))?;
    let screen = rig.host.ctx.screen;
    let confirm = vec2(screen.center().x + 60.0, screen.max.y - 56.0 / ppp - 30.0 - 29.0);
    rig.step(&[Event::Touch(true), Event::PointerMoved(confirm), Event::PointerDown]);
    rig.step(&[Event::PointerUp]);
    for f in 0..50 {
        rig.save(&format!("{dir}/send_{f:02}.png"))?;
        for _ in 0..6 {
            rig.step(&[]);
        }
    }
    rig.wait(180);
    // Ring out of the avatar: the switch under the card, then the avatar.
    let x = screen.center().x;
    let top = 139.0 / ppp + 56.0 + 16.0;
    rig.click(vec2(x + 60.0, top + 210.0 + 208.0 + 40.0));
    rig.settle(1.0);
    rig.click(vec2(x, top + 36.0));
    for f in 0..40 {
        rig.save(&format!("{dir}/ring_{f:02}.png"))?;
        for _ in 0..6 {
            rig.step(&[]);
        }
    }
    Ok(())
}
