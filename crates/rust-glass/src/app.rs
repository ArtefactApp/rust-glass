//! Window host: event loop, surface, clipboard, input method and the bridge
//! to screen readers. Draws only when something changes; an idle window uses
//! no CPU or GPU time.

use std::collections::VecDeque;
use std::io::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::Theme as WinitTheme;
use winit::window::{CursorIcon, Window, WindowId};

use crate::color::Color;
use crate::context::{Context, Cursor, HostCommand, Waker};
use crate::geometry::{Rect, Vec2, vec2};
pub use crate::gpu::{FrameStats, Quality};
use crate::gpu::{Gpu, Renderer};
use crate::input::{Event, Key, Modifiers, TouchPhase};

/// Timings of recent frames, passed to [`App::update`].
///
/// `ui_ms`, `encode_ms`, `interval_ms` and `gpu.gpu_ms` are smoothed over
/// many frames, which suits a readout. To find a hitch, look at [`Self::last`]
/// and [`Self::peak`], or set the environment variable `RUST_GLASS_TRACE` to a
/// file name to have every frame written there.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInfo {
    /// Time spent in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time spent sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// What the renderer did.
    pub gpu: FrameStats,
    /// Time between frames while animating, in milliseconds.
    pub interval_ms: f32,
    /// The last frame, not smoothed.
    pub last: FrameTimes,
    /// The slowest values of the frames in the last two seconds.
    pub peak: FrameTimes,
}

/// Timings of one frame, or the largest of several. See [`FrameInfo`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTimes {
    /// Time in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// GPU time in milliseconds, where the GPU can measure it. The GPU
    /// reports it a frame or two late.
    pub gpu_ms: Option<f32>,
    /// Time since the frame before, in milliseconds. 0 after an idle gap.
    pub interval_ms: f32,
}

impl FrameTimes {
    fn max(self, o: FrameTimes) -> FrameTimes {
        FrameTimes {
            ui_ms: self.ui_ms.max(o.ui_ms),
            encode_ms: self.encode_ms.max(o.encode_ms),
            gpu_ms: match (self.gpu_ms, o.gpu_ms) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
            interval_ms: self.interval_ms.max(o.interval_ms),
        }
    }
}

/// The largest timings of the last two seconds.
#[derive(Default)]
pub(crate) struct Peaks(VecDeque<(f64, FrameTimes)>);

impl Peaks {
    pub(crate) fn add(&mut self, time: f64, t: FrameTimes) -> FrameTimes {
        self.0.push_back((time, t));
        while self.0.front().is_some_and(|(at, _)| time - at > 2.0) {
            self.0.pop_front();
        }
        self.0.iter().fold(FrameTimes::default(), |m, (_, t)| m.max(*t))
    }
}

/// Your application. [`run`] calls it to draw each frame.
pub trait App {
    /// Called once, before the first frame. Load images here.
    fn setup(&mut self, _ctx: &mut Context) {}
    /// Describes the whole interface for this frame. Runs only when something
    /// changed or an animation is running.
    fn update(&mut self, ctx: &mut Context, info: &FrameInfo);
    /// Called when a file is dropped on the window.
    fn file_dropped(&mut self, _ctx: &mut Context, _path: &std::path::Path) {}
    /// Called when the user closes the window. Return `false` to keep the
    /// app running, for example after hiding the window with
    /// [`Context::hide_window`] to keep it in the tray.
    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        true
    }
    /// The app is going away from the user: the activity was suspended (Android
    /// background) or the window lost focus (desktop). The moment to save.
    fn paused(&mut self, _ctx: &mut Context) {}
    /// Called once with the window, after it is created and before it is
    /// shown. It gives the platform handle for calls rust-glass does not make
    /// itself, through `winit::raw_window_handle::HasWindowHandle`.
    fn window_created(&mut self, _window: &winit::window::Window) {}
}

/// An image for the window and the task bar, in RGBA order with 8 bits per
/// channel.
#[derive(Clone, Debug)]
pub struct WindowIcon {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixels, row by row.
    pub rgba: Vec<u8>,
}

/// Settings of the window opened by [`run`].
#[derive(Clone, Debug)]
pub struct Options {
    /// Window title.
    pub title: String,
    /// Initial size in points. The window is made smaller if the screen is.
    pub size: (f32, f32),
    /// Smallest size in points.
    pub min_size: (f32, f32),
    /// Wait for the display refresh before showing a frame.
    pub vsync: bool,
    /// Prefer the integrated GPU on machines with two.
    pub low_power: bool,
    /// Show the window once the first frame is ready. With `false` the app
    /// starts hidden and shows it with [`Context::show_window`].
    pub visible: bool,
    /// Icon of the window and the task bar. Windows and X11 only.
    pub icon: Option<WindowIcon>,
    /// The title bar follows [`Theme::dark`](crate::Theme::dark): a dark
    /// title bar on a dark theme.
    pub title_bar_follows_theme: bool,
    /// Title bar background for the light and the dark theme. Windows 11
    /// only; elsewhere the system draws the title bar.
    pub title_bar_colors: Option<[Color; 2]>,
    /// Phones and tablets: where the safe area of the screen has fewer points
    /// than this, the interface is drawn smaller until this much fits, so a
    /// layout made for a desktop window still fits. Ignored on desktop, where
    /// [`Self::min_size`] limits the window instead.
    pub min_points: Option<(f32, f32)>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            title: "rust-glass".into(),
            size: (1180.0, 780.0),
            min_size: (480.0, 360.0),
            vsync: true,
            low_power: true,
            visible: true,
            icon: None,
            title_bar_follows_theme: true,
            title_bar_colors: None,
            min_points: None,
        }
    }
}

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub(crate) enum HostEvent {
    Access(accesskit_winit::Event),
    Wake,
}

impl From<accesskit_winit::Event> for HostEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        HostEvent::Access(e)
    }
}

/// One line to the log every second or so of drawing: how long frames took.
#[cfg(target_os = "android")]
fn perf_log(f: &FrameTimes, g: &crate::gpu::FrameStats, split: [f32; 3], ctx: &mut Context) {
    let theme = &ctx.theme;
    let (adapting, measured) = (std::mem::take(&mut ctx.adapting), std::mem::take(&mut ctx.measured));
    use std::cell::RefCell;
    #[derive(Default)]
    struct Sum {
        since: Option<Instant>,
        n: u32,
        ui: f32,
        encode: f32,
        gpu: f32,
        worst_gpu: f32,
        late: u32,
        passes: u32,
        render_passes: u32,
        redrawn: u64,
        captured: u64,
        glasses: u32,
        whole: u32,
        wall: u32,
        held: u32,
        adapting: u32,
        easing: u32,
        measured: u32,
        tone: u32,
        split: [f32; 3],
    }
    thread_local!(static SUM: RefCell<Sum> = RefCell::default());
    SUM.with_borrow_mut(|s| {
        let since = *s.since.get_or_insert_with(Instant::now);
        s.n += 1;
        s.ui += f.ui_ms;
        s.encode += f.encode_ms;
        let gpu = f.gpu_ms.unwrap_or(0.0);
        s.gpu += gpu;
        s.worst_gpu = s.worst_gpu.max(gpu);
        // Past a 120 Hz frame, short of an idle gap.
        s.late += u32::from(f.interval_ms > 10.0 && f.interval_ms < 100.0);
        s.passes += g.passes;
        s.render_passes += g.render_passes;
        s.redrawn += g.redrawn_px;
        s.captured += g.captured_px;
        s.glasses += g.glasses;
        s.whole += u32::from(g.whole);
        s.wall += g.wall_glass;
        s.held += g.held;
        s.adapting += adapting;
        s.easing += u32::from(adapting > 0);
        s.measured += measured.0;
        s.tone += measured.1;
        for (sum, ms) in s.split.iter_mut().zip(split) {
            *sum += ms;
        }
        let secs = since.elapsed().as_secs_f32();
        if secs >= 1.0 && s.n >= 20 {
            let n = s.n as f32;
            let glass = if theme.legacy_glass {
                "legacy"
            } else if theme.experimental_glass {
                "experimental"
            } else {
                "plain"
            };
            log::info!(
                "perf theme={} glass={glass} quality={:?} frames={} late={} ui={:.1} encode={:.1} wait={:.1} draw={:.1} show={:.1} gpu={:.1} worst_gpu={:.1} passes={:.0} gpu_passes={:.0} redrawn_kpx={} captured_kpx={} glasses={:.0} whole={} wall={:.1} held={:.1} easing={} eased={} measured={} tone={}",
                if theme.dark { "dark" } else { "light" }, g.quality, s.n, s.late, s.ui / n, s.encode / n, s.split[0] / n, s.split[1] / n, s.split[2] / n, s.gpu / n, s.worst_gpu,
                s.passes as f32 / n, s.render_passes as f32 / n, s.redrawn / s.n as u64 / 1000, s.captured / s.n as u64 / 1000, s.glasses as f32 / n, s.whole,
                s.wall as f32 / n, s.held as f32 / n, s.easing, s.adapting, s.measured, s.tone,
            );
            *s = Sum::default();
        }
    });
}

/// Writes frames to the file named by `RUST_GLASS_TRACE`.
struct Trace {
    out: std::io::BufWriter<std::fs::File>,
    /// First input since the last frame, and what it was.
    input: Option<(Instant, &'static str)>,
}

impl Trace {
    fn open() -> Option<Self> {
        let path = std::env::var_os("RUST_GLASS_TRACE")?;
        match std::fs::File::create(&path) {
            Ok(f) => Some(Trace { out: std::io::BufWriter::new(f), input: None }),
            Err(e) => {
                log::warn!("cannot write the trace to {}: {e}", path.to_string_lossy());
                None
            }
        }
    }
}

/// Runs one frame of UI code, again when sizes were guessed.
pub(crate) fn run_ui(
    ctx: &mut Context,
    app: &mut dyn App,
    info: &FrameInfo,
    size: crate::geometry::Vec2,
    ppp: f32,
    time: f64,
    events: &[Event],
) {
    ctx.begin_frame(size, ppp, time, events);
    app.update(ctx, info);
    ctx.end_frame();
    let mut tries = 0;
    while ctx.wants_relayout() && tries < 3 {
        tries += 1;
        ctx.begin_frame(size, ppp, time, &[]);
        app.update(ctx, info);
        ctx.end_frame();
    }
    if ctx.wants_relayout() {
        ctx.request_repaint();
    }
}

struct Live {
    window: Arc<Window>,
    gpu: Gpu,
    /// The surface and its configuration. `None` while the app is in the
    /// background: Android takes the surface of the window away then.
    surface: Option<(wgpu::Surface<'static>, wgpu::SurfaceConfiguration)>,
    format: wgpu::TextureFormat,
    renderer: Renderer,
    cursor: Cursor,
    access: accesskit_winit::Adapter,
    /// Caret rectangle given to the input method, `None` while no field has focus.
    ime: Option<Rect>,
    /// Frames in a row that took longer than [`SLOW_FRAME_MS`].
    slow_frames: u32,
}

struct Host<A: App> {
    app: A,
    ctx: Context,
    options: Options,
    live: Option<Live>,
    proxy: EventLoopProxy<HostEvent>,
    events: Vec<Event>,
    start: Instant,
    last: Instant,
    info: FrameInfo,
    #[cfg(not(target_os = "android"))]
    clipboard: Option<arboard::Clipboard>,
    #[cfg(target_os = "android")]
    android: android_activity::AndroidApp,
    #[cfg(target_os = "android")]
    performance_hint: bool,
    #[cfg(target_os = "android")]
    pacing: crate::android::Pacing,
    #[cfg(target_os = "android")]
    keyboard: crate::android::Keyboard,
    /// Frames left to keep the focused field revealed after the keyboard changed.
    #[cfg(target_os = "android")]
    keyboard_reveal: u32,
    #[cfg(target_os = "android")]
    text_toolbar: crate::android::TextToolbarHost,
    /// The finger that moves the pointer, of those on the screen.
    finger: Option<u64>,
    /// Every finger on the screen, for [`Event::Finger`].
    fingers: Vec<u64>,
    /// When the last haptic feel played, for the throttle.
    last_haptic: Option<Instant>,
    /// Pointer events come from a touch screen.
    touch: bool,
    redraw: bool,
    was_animating: bool,
    error: Option<String>,
    /// When the app asked for a frame with `request_repaint_after`.
    wake_at: Option<Instant>,
    peaks: Peaks,
    trace: Option<Trace>,
    window_dark: Option<bool>,
}

/// Opens a window and runs `app` until the window closes.
///
/// # Errors
///
/// Returns an error when the window or the GPU cannot be set up.
#[cfg(not(target_os = "android"))]
pub fn run(options: Options, app: impl App + 'static) -> Result<(), String> {
    let el = EventLoop::<HostEvent>::with_user_event().build().map_err(|e| e.to_string())?;
    run_on(el, options, app)
}

/// Runs `app` in the activity of `android` until the activity ends. Call it
/// from `android_main`. The activity must extend `dev.rustglass.GlassActivity`.
///
/// # Errors
///
/// Returns an error when the GPU cannot be set up.
#[cfg(target_os = "android")]
pub fn run(
    android: android_activity::AndroidApp,
    options: Options,
    app: impl App + 'static,
) -> Result<(), String> {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("rust-glass"),
    );
    // Compiled shaders are kept with the app's files, which clearing its
    // cache leaves alone.
    if let Some(dir) = android.internal_data_path() {
        crate::gpu::set_pipeline_cache_dir(dir.join("rust-glass-pipelines"));
    }
    let el = EventLoop::<HostEvent>::with_user_event()
        .with_android_app(android.clone())
        .build()
        .map_err(|e| e.to_string())?;
    run_on(el, options, app, android)
}

fn run_on(
    el: EventLoop<HostEvent>,
    options: Options,
    app: impl App + 'static,
    #[cfg(target_os = "android")] android: android_activity::AndroidApp,
) -> Result<(), String> {
    let start = Instant::now();
    #[cfg(target_os = "android")]
    let performance_hint = crate::android::start_performance_hint(&android);
    let mut host = Host {
        app,
        ctx: Context::new(),
        options,
        live: None,
        proxy: el.create_proxy(),
        events: Vec::new(),
        start,
        last: Instant::now(),
        info: FrameInfo::default(),
        #[cfg(not(target_os = "android"))]
        clipboard: None,
        #[cfg(target_os = "android")]
        android,
        #[cfg(target_os = "android")]
        performance_hint,
        #[cfg(target_os = "android")]
        pacing: crate::android::Pacing::new(),
        #[cfg(target_os = "android")]
        keyboard: Default::default(),
        #[cfg(target_os = "android")]
        keyboard_reveal: 0,
        #[cfg(target_os = "android")]
        text_toolbar: Default::default(),
        finger: None,
        fingers: Vec::new(),
        last_haptic: None,
        touch: false,
        redraw: true,
        was_animating: false,
        error: None,
        wake_at: None,
        peaks: Peaks::default(),
        trace: Trace::open(),
        window_dark: None,
    };
    el.run_app(&mut host).map_err(|e| e.to_string())?;
    match host.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl<A: App> Host<A> {
    fn create(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let o = &self.options;
        let attrs = Window::default_attributes()
            .with_title(&o.title)
            .with_inner_size(LogicalSize::new(o.size.0, o.size.1))
            .with_min_inner_size(LogicalSize::new(o.min_size.0, o.min_size.1))
            // Shown after the first frame, so there is no flash.
            .with_visible(false);
        let attrs = match &o.icon {
            Some(i) => match winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height) {
                Ok(icon) => attrs.with_window_icon(Some(icon)),
                Err(e) => {
                    log::warn!("window icon: {e}");
                    attrs
                }
            },
            None => attrs,
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let proxy = self.proxy.clone();
        let waker = Waker(Arc::new(move || {
            let _ = proxy.send_event(HostEvent::Wake);
        }));
        #[cfg(target_os = "android")]
        crate::android::set_waker(waker.clone());
        self.ctx.set_waker(waker);
        // Must exist before the window is shown.
        let access = accesskit_winit::Adapter::with_event_loop_proxy(el, &window, self.proxy.clone());
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        fit_on_screen(&window);
        let (gpu, surface) = open_gpu(&window, o.low_power)?;
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or(caps.formats.first().copied())
            .ok_or("the surface is not supported by the adapter")?;
        let renderer = Renderer::new(&gpu, format);
        log::info!("rendering on {}", gpu.describe());
        let mut live = Live {
            window,
            gpu,
            surface: None,
            format,
            renderer,
            cursor: Cursor::Default,
            access,
            ime: None,
            slow_frames: 0,
        };
        live.attach(surface, o.vsync)?;
        #[cfg(target_os = "android")]
        {
            crate::android::request_insets(&self.android);
            // Removed animations make the motion calm until the user picks a
            // style of their own.
            if crate::android::animations_off(&self.android) {
                self.ctx.theme.reduce_motion = true;
            }
        }
        Ok(live)
    }

    /// Pixels per point: the display scale, made smaller on a phone where
    /// [`Options::min_points`] would not fit.
    fn ppp(&self, window: &Window) -> f64 {
        let ppp = window.scale_factor();
        if cfg!(any(target_os = "android", target_os = "ios"))
            && let Some((w, h)) = self.options.min_points
        {
            // The safe area must fit, not the screen.
            let s = window.inner_size();
            #[cfg(target_os = "android")]
            let [left, top, right, bottom, _] = crate::android::insets().map(f64::from);
            #[cfg(not(target_os = "android"))]
            let [left, top, right, bottom] = [0.0; 4];
            let (sw, sh) = (s.width as f64 - left - right, s.height as f64 - top - bottom);
            let fit = (sw / w.max(1.0) as f64).min(sh / h.max(1.0) as f64);
            return ppp.min(fit).max(0.5);
        }
        ppp
    }

    fn frame(&mut self) {
        let Some(live) = &self.live else { return };
        let ppp = self.ppp(&live.window) as f32;
        let Some(live) = &mut self.live else { return };
        let Some((surface, config)) = &mut live.surface else { return };
        let PhysicalSize { width, height } = live.window.inner_size();
        if width == 0 || height == 0 {
            return;
        }
        if (width, height) != (config.width, config.height) {
            config.width = width;
            config.height = height;
            surface.configure(&live.gpu.device, config);
        }
        let now = Instant::now();
        #[cfg(target_os = "android")]
        self.pacing.begin_work();
        let mut interval = 0.0;
        if self.was_animating {
            interval = (now - self.last).as_secs_f32() * 1000.0;
            self.info.interval_ms = if self.info.interval_ms == 0.0 {
                interval
            } else {
                self.info.interval_ms * 0.9 + interval * 0.1
            };
        }
        self.last = now;
        self.wake_at = None;

        let stats = live.renderer.poll_stats();
        self.ctx.apply_stats(stats);
        #[cfg(target_os = "android")]
        {
            let px = crate::android::insets();
            let insets = px.map(|v| v / ppp);
            // A field the keyboard now covers scrolls into view.
            // The keyboard grows or changes height (it animates, and its
            // suggestion row can arrive late): reveal again for a while, as
            // sheets and scroll areas move with it.
            if insets[4] != self.ctx.insets[4] && insets[4] > 0.0 {
                self.keyboard_reveal = 40;
            }
            if self.keyboard_reveal > 0 {
                self.keyboard_reveal -= 1;
                if let Some(f) = self.ctx.focus {
                    self.ctx.reveal = Some((f, 3));
                }
            }
            // Typing moves the caret: keep the field in view.
            if insets[4] > 0.0
                && let Some(f) = self.ctx.focus
                && self.events.iter().any(|e| matches!(e, Event::Text(_) | Event::Key(_)))
            {
                self.ctx.reveal = Some((f, 3));
            }
            // The keyboard was closed by the user (the back gesture or its own
            // button): the field lets go of focus, so a tap opens it again.
            if insets[4] == 0.0 && self.ctx.insets[4] > 0.0 && self.keyboard.is_shown() {
                self.ctx.focus = None;
            }
            self.ctx.insets = insets;
        }
        let size = vec2(width as f32, height as f32) / ppp;
        let events = std::mem::take(&mut self.events);
        let time = (now - self.start).as_secs_f64();
        // Animated for the time the frame will show.
        #[cfg(target_os = "android")]
        let time = self.pacing.time(time);
        if crate::systrace::enabled() {
            // The time the frame is animated for, against the clock now.
            let clock = (now - self.start).as_secs_f64();
            crate::systrace::counter(c"rg ahead_us", ((time - clock) * 1e6) as i64);
            crate::systrace::counter(c"rg dt_us", ((time - self.ctx.time) * 1e6) as i64);
        }
        crate::systrace::begin(c"rg ui");
        run_ui(&mut self.ctx, &mut self.app, &self.info, size, ppp, time, &events);
        crate::systrace::end();
        if let Some(at) = self.ctx.repaint_by.take()
            && self.ctx.wants_repaint()
            && let Ok(c) = std::ffi::CString::new(format!("repaint by {}:{}", at.file(), at.line()))
        {
            crate::systrace::begin(&c);
            crate::systrace::end();
        }
        if self.ctx.accessibility() {
            let (ctx, title) = (&self.ctx, &self.options.title);
            live.access.update_if_active(|| ctx.access_update(title));
        }
        #[cfg(target_os = "android")]
        {
            self.keyboard.sync(&self.android, self.ctx.ime_field.as_ref());
            self.text_toolbar.sync(&self.android, self.ctx.text_toolbar.as_ref(), ppp);
            live.ime = self.ctx.ime_area;
        }
        #[cfg(not(target_os = "android"))]
        if live.ime != self.ctx.ime_area {
            match self.ctx.ime_area {
                Some(r) => {
                    if live.ime.is_none() {
                        live.window.set_ime_allowed(true);
                    }
                    live.window.set_ime_cursor_area(
                        winit::dpi::LogicalPosition::new(r.min.x, r.min.y),
                        LogicalSize::new(r.width().max(1.0), r.height().max(1.0)),
                    );
                }
                None => live.window.set_ime_allowed(false),
            }
            live.ime = self.ctx.ime_area;
        }
        let ui_done = Instant::now();
        let smooth = |old: f32, new: f32| if old == 0.0 { new } else { old * 0.9 + new * 0.1 };
        let ui_ms = (ui_done - now).as_secs_f32() * 1000.0;
        self.info.ui_ms = smooth(self.info.ui_ms, ui_ms);

        crate::systrace::begin(c"rg upload");
        self.ctx.recycled_image_buffers.clear();
        for u in std::mem::take(&mut self.ctx.uploads) {
            if u.update {
                live.renderer.update_image(u.id, u.w, u.h, &u.rgba);
                self.ctx.recycle_uploaded_buffer(u.rgba);
            } else {
                let id = if u.mipmaps {
                    live.renderer.add_image(u.w, u.h, &u.rgba)
                } else {
                    live.renderer.add_dynamic_image(u.w, u.h, &u.rgba)
                };
                debug_assert_eq!(id, u.id);
                if !u.mipmaps {
                    self.ctx.recycle_uploaded_buffer(u.rgba);
                }
            }
        }
        for id in self.ctx.removed_images.drain(..) {
            live.renderer.remove_image(id);
        }
        live.renderer.upload_atlas(&mut self.ctx.text);
        crate::systrace::end();

        use wgpu::CurrentSurfaceTexture as C;
        let Some((surface, config)) = &mut live.surface else { return };
        #[cfg(target_os = "android")]
        let acquire = Instant::now();
        let frame = match surface.get_current_texture() {
            C::Success(t) => t,
            C::Suboptimal(t) => {
                // Use it now, reconfigure on the next frame.
                config.width = 0;
                t
            }
            C::Outdated | C::Lost => {
                surface.configure(&live.gpu.device, config);
                self.redraw = true;
                return;
            }
            // Nothing can be shown until `WindowEvent::Occluded(false)` asks
            // for a frame. Trying again before then would keep a core busy.
            C::Occluded => {
                self.was_animating = false;
                return;
            }
            _ => {
                self.redraw = !live.window.is_minimized().unwrap_or(false);
                return;
            }
        };
        let enc = Instant::now();
        let view = frame.texture.create_view(&Default::default());
        crate::systrace::begin(c"rg render");
        live.renderer.render(&mut self.ctx.paint.data, &view, width, height);
        crate::systrace::end();
        live.window.pre_present_notify();
        #[cfg(target_os = "android")]
        let shown = Instant::now();
        live.gpu.queue.present(frame);
        if crate::systrace::enabled() {
            let g = &live.renderer.frame_stats;
            crate::systrace::counter(c"rg gpu_us", g.gpu_ms_last.map_or(0, |ms| (ms * 1000.0) as i64));
            let names = [c"rg gpu wallpaper_us", c"rg gpu capture_us", c"rg gpu blur_us", c"rg gpu half_us", c"rg gpu scene_us", c"rg gpu present_us"];
            for (name, ms) in names.into_iter().zip(g.gpu_parts) {
                crate::systrace::counter(name, (ms * 1000.0) as i64);
            }
            let levels = [c"rg gpu p0_us", c"rg gpu p1_us", c"rg gpu p2_us", c"rg gpu p3_us", c"rg gpu p4_us", c"rg gpu p5_us", c"rg gpu p6_us", c"rg gpu p7_us"];
            for (name, ms) in levels.into_iter().zip(g.gpu_levels) {
                crate::systrace::counter(name, (ms * 1000.0) as i64);
            }
            crate::systrace::counter(c"rg passes", i64::from(g.passes));
            crate::systrace::counter(c"rg render_passes", i64::from(g.render_passes));
            crate::systrace::counter(c"rg redrawn_kpx", (g.redrawn_px / 1000) as i64);
            crate::systrace::counter(c"rg captured_kpx", (g.captured_px / 1000) as i64);
            crate::systrace::counter(c"rg whole", i64::from(g.whole));
            crate::systrace::counter(c"rg held", i64::from(g.held));
            crate::systrace::counter(c"rg glasses", i64::from(g.glasses));
        }
        // Waiting for a buffer, drawing, and handing it to the screen.
        #[cfg(target_os = "android")]
        let split = [
            (enc - acquire).as_secs_f32() * 1000.0,
            (shown - enc).as_secs_f32() * 1000.0,
            shown.elapsed().as_secs_f32() * 1000.0,
        ];
        let encode_ms = enc.elapsed().as_secs_f32() * 1000.0;
        self.info.encode_ms = smooth(self.info.encode_ms, encode_ms);
        #[cfg(target_os = "android")]
        if self.performance_hint {
            // The thread's own work, without the time it waited for the GPU
            // or the display; the GPU's time comes a frame or two late, close
            // enough for the system to raise its clock while an animation runs.
            let cpu = self.pacing.work_nanos();
            let gpu =
                live.renderer.frame_stats.gpu_ms_last.map_or(0, |ms| (ms.max(0.0) * 1_000_000.0) as i64);
            crate::android::report_frame_work(&self.android, cpu, gpu);
        }
        self.info.gpu = live.renderer.frame_stats;
        let last = FrameTimes { ui_ms, encode_ms, gpu_ms: self.info.gpu.gpu_ms_last, interval_ms: interval };
        self.info.last = last;
        self.info.peak = self.peaks.add(time, last);
        #[cfg(target_os = "android")]
        // Frame timing in the log, for tuning: take the comment off to read it.
        // perf_log(&last, &self.info.gpu, split, &mut self.ctx);
        let _ = (split, perf_log);
        if let Some(t) = &mut self.trace {
            let g = &self.info.gpu;
            let gpu = g.gpu_ms_last.map_or("-".into(), |ms| format!("{ms:.2}"));
            let _ = write!(
                t.out,
                "t={time:.3} frame ui {ui_ms:.2} encode {encode_ms:.2} gpu {gpu} interval {interval:.1} ms, \
                 {} passes, {} kpx redrawn, {} kpx captured",
                g.passes,
                g.redrawn_px / 1000,
                g.captured_px / 1000,
            );
            if let Some((at, what)) = t.input.take() {
                let _ = write!(t.out, ", {what} to present {:.1} ms", at.elapsed().as_secs_f32() * 1000.0);
            }
            let _ = writeln!(t.out);
            let _ = t.out.flush();
        }

        if live.cursor != self.ctx.cursor {
            live.cursor = self.ctx.cursor;
            live.window.set_cursor(match live.cursor {
                Cursor::Default => CursorIcon::Default,
                Cursor::Pointer => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::Grab => CursorIcon::Default,
                Cursor::ResizeHorizontal => CursorIcon::EwResize,
                Cursor::NotAllowed => CursorIcon::NotAllowed,
            });
        }
        self.was_animating = self.ctx.wants_repaint();
        if cfg!(target_os = "macos")
            && let Some((surface, config)) = &mut live.surface
        {
            live.slow_frames = if interval > SLOW_FRAME_MS { live.slow_frames + 1 } else { 0 };
            let now = config.desired_maximum_frame_latency;
            let next = frames_in_flight(now, live.slow_frames, self.was_animating);
            if next != now {
                config.desired_maximum_frame_latency = next;
                surface.configure(&live.gpu.device, config);
            }
        }
        self.redraw |= self.was_animating;
        self.redraw |= live.renderer.take_held();
        // Motion has ended on a frame drawn straight to the surface: one more,
        // through the scene, while the GPU is still warm, so the next tap
        // starts from a current scene and redraws only what it changes.
        if !self.was_animating && live.renderer.scene_stale() {
            live.renderer.refresh_scene();
            self.redraw = true;
        }
        self.wake_at =
            self.ctx.repaint_deadline().map(|at| self.start + Duration::from_secs_f64(at.max(0.0)));
        self.sync_window_theme();
    }

    /// A dark title bar on a dark theme, and the title bar colors of the
    /// options.
    fn sync_window_theme(&mut self) {
        let Some(live) = &self.live else { return };
        let dark = self.ctx.theme.dark;
        if !self.options.title_bar_follows_theme || self.window_dark == Some(dark) {
            return;
        }
        self.window_dark = Some(dark);
        live.window.set_theme(Some(if dark { WinitTheme::Dark } else { WinitTheme::Light }));
        #[cfg(target_os = "android")]
        crate::android::set_dark(&self.android, dark);
        #[cfg(target_os = "windows")]
        if let Some(colors) = self.options.title_bar_colors {
            use winit::platform::windows::{Color as WinColor, WindowExtWindows};
            let c = colors[dark as usize].to_array();
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let background = WinColor::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]));
            live.window.set_title_background_color(Some(background));
            let text = if dark { WinColor::from_rgb(255, 255, 255) } else { WinColor::from_rgb(0, 0, 0) };
            live.window.set_title_text_color(text);
        }
    }

    fn run_commands(&mut self, el: &ActiveEventLoop) {
        // Android never ends the loop itself.
        #[cfg(target_os = "android")]
        let _ = el;
        for c in std::mem::take(&mut self.ctx.host_commands) {
            match c {
                HostCommand::Copy(s) => self.copy(s),
                HostCommand::Magnify(_at) => {
                    #[cfg(target_os = "android")]
                    crate::android::magnify(&self.android, _at);
                }
                HostCommand::Haptic(feel) => {
                    let now = Instant::now();
                    let recent =
                        self.last_haptic.is_some_and(|t| (now - t).as_secs_f64() < crate::haptics::THROTTLE);
                    if recent && !feel.always() {
                        continue;
                    }
                    self.last_haptic = Some(now);
                    #[cfg(target_os = "android")]
                    crate::android::haptic(&self.android, feel.code());
                }
                HostCommand::HapticCascade { count, gap } => {
                    self.last_haptic = Some(Instant::now());
                    #[cfg(target_os = "android")]
                    crate::android::haptic_cascade(&self.android, count as i32, gap as i32);
                    #[cfg(not(target_os = "android"))]
                    let _ = (count, gap);
                }
                HostCommand::OpenUrl(u) => {
                    if u.starts_with("https://") || u.starts_with("http://") {
                        #[cfg(target_os = "android")]
                        crate::android::open_url(&self.android, &u);
                        #[cfg(not(target_os = "android"))]
                        open_url(&u);
                    }
                }
                // On Android an app does not quit: it goes to the background,
                // as Back does on the home screen of any app.
                #[cfg(target_os = "android")]
                HostCommand::Close => crate::android::move_to_back(&self.android),
                #[cfg(not(target_os = "android"))]
                HostCommand::Close => el.exit(),
                HostCommand::Hide => {
                    if let Some(l) = &self.live {
                        l.window.set_visible(false);
                    }
                }
                HostCommand::Show => {
                    if let Some(l) = &self.live {
                        l.window.set_visible(true);
                        l.window.set_minimized(false);
                        l.window.focus_window();
                        self.redraw = true;
                    }
                }
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    fn copy(&mut self, s: String) {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        if let Some(cb) = &mut self.clipboard {
            let _ = cb.set_text(s);
        }
    }

    #[cfg(not(target_os = "android"))]
    fn paste(&mut self) -> Option<String> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut().and_then(|c| c.get_text().ok())
    }

    #[cfg(target_os = "android")]
    fn copy(&mut self, s: String) {
        crate::android::copy(&self.android, &s);
    }

    #[cfg(target_os = "android")]
    fn paste(&mut self) -> Option<String> {
        crate::android::paste(&self.android)
    }

    /// Pointer events from now on come from a touch screen or not.
    fn touch_mode(&mut self, touch: bool) {
        if self.touch != touch {
            self.touch = touch;
            self.events.push(Event::Touch(touch));
        }
    }

    fn key(&mut self, k: &WKey) -> Option<Key> {
        Some(match k {
            WKey::Named(n) => match n {
                NamedKey::Enter => Key::Enter,
                NamedKey::Escape => Key::Escape,
                NamedKey::Tab => Key::Tab,
                NamedKey::Space => Key::Space,
                NamedKey::Backspace => Key::Backspace,
                NamedKey::Delete => Key::Delete,
                NamedKey::ArrowLeft => Key::Left,
                NamedKey::ArrowRight => Key::Right,
                NamedKey::ArrowUp => Key::Up,
                NamedKey::ArrowDown => Key::Down,
                NamedKey::Home => Key::Home,
                NamedKey::End => Key::End,
                NamedKey::PageUp => Key::PageUp,
                NamedKey::PageDown => Key::PageDown,
                // The back gesture closes what Escape closes.
                NamedKey::BrowserBack | NamedKey::GoBack => Key::Escape,
                _ => return None,
            },
            WKey::Character(s) => Key::Char(s.chars().next()?.to_ascii_lowercase()),
            _ => return None,
        })
    }
}

impl<A: App> ApplicationHandler<HostEvent> for Host<A> {
    fn user_event(&mut self, _: &ActiveEventLoop, ev: HostEvent) {
        use accesskit_winit::WindowEvent as W;
        let ev = match ev {
            HostEvent::Access(ev) => ev,
            HostEvent::Wake => {
                self.redraw = true;
                return;
            }
        };
        match ev.window_event {
            W::InitialTreeRequested => self.ctx.set_accessibility(true),
            W::ActionRequested(req) => {
                if let Some((id, a)) = crate::accessibility::from_accesskit(&req) {
                    self.events.push(Event::Access(id, a));
                }
            }
            W::AccessibilityDeactivated => self.ctx.set_accessibility(false),
        }
        self.redraw = true;
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(live) = &mut self.live {
            // Back from the background: a new surface for the same window.
            if live.surface.is_none() {
                let surface = live.gpu.instance.create_surface(live.window.clone());
                match surface.map_err(|e| e.to_string()).and_then(|s| live.attach(s, self.options.vsync)) {
                    Ok(()) => self.redraw = true,
                    Err(e) => log::error!("cannot draw after resuming: {e}"),
                }
            }
            return;
        }
        match self.create(el) {
            Ok(l) => {
                self.app.window_created(&l.window);
                self.live = Some(l);
                self.app.setup(&mut self.ctx);
                self.frame();
                if let Some(l) = &self.live
                    && self.options.visible
                {
                    l.window.set_visible(true);
                }
                self.redraw = true;
                self.run_commands(el);
            }
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.app.paused(&mut self.ctx);
        // The surface must go before the activity hands its window back.
        if let Some(live) = &mut self.live {
            live.surface = None;
            live.ime = None;
        }
        #[cfg(target_os = "android")]
        self.keyboard.hide(&self.android);
        if self.finger.take().is_some() {
            self.events.extend([Event::PointerUp, Event::PointerLeft]);
        }
        for id in self.fingers.drain(..) {
            self.events.push(Event::Finger { id, phase: TouchPhase::Cancelled, pos: Vec2::ZERO });
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        if let Some(l) = &mut self.live {
            l.access.process_event(&l.window, &ev);
        }
        let ppp = self.live.as_ref().map_or(1.0, |l| self.ppp(&l.window));
        let mut dirty = true;
        let label = match &ev {
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => "press",
            WindowEvent::MouseInput { .. } => "release",
            WindowEvent::KeyboardInput { .. } => "key",
            WindowEvent::MouseWheel { .. } => "scroll",
            WindowEvent::CursorMoved { .. } => "move",
            _ => "input",
        };
        match ev {
            WindowEvent::CloseRequested => {
                if self.app.close_requested(&mut self.ctx) {
                    el.exit();
                    return;
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw = false;
                crate::systrace::begin(c"rg frame");
                self.frame();
                crate::systrace::end();
                dirty = false;
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.touch_mode(false);
                let p = position.to_logical::<f32>(ppp);
                self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
            }
            WindowEvent::CursorLeft { .. } => self.events.push(Event::PointerLeft),
            WindowEvent::MouseInput { state, button, .. } => match (state, button) {
                _ if self.finger.is_some() => dirty = false,
                (ElementState::Pressed, MouseButton::Left) => self.events.push(Event::PointerDown),
                (ElementState::Released, MouseButton::Left) => self.events.push(Event::PointerUp),
                (ElementState::Pressed, MouseButton::Right) => self.events.push(Event::SecondaryDown),
                _ => dirty = false,
            },
            WindowEvent::Touch(t) => {
                // Every finger is reported for gestures such as a pinch.
                use winit::event::TouchPhase as P;
                let p = t.location.to_logical::<f32>(ppp);
                let p = vec2(p.x, p.y);
                let known = self.fingers.contains(&t.id);
                let phase = match t.phase {
                    P::Started => Some(TouchPhase::Started),
                    P::Moved if known => Some(TouchPhase::Moved),
                    P::Ended if known => Some(TouchPhase::Ended),
                    P::Cancelled if known => Some(TouchPhase::Cancelled),
                    _ => None,
                };
                match phase {
                    Some(TouchPhase::Started) if !known => self.fingers.push(t.id),
                    Some(TouchPhase::Ended | TouchPhase::Cancelled) => self.fingers.retain(|f| *f != t.id),
                    _ => {}
                }
                if let Some(phase) = phase {
                    self.events.push(Event::Finger { id: t.id, phase, pos: p });
                }
                // The first finger down is the pointer until it lifts; the
                // pointer ignores other fingers.
                match t.phase {
                    P::Started if self.finger.is_none() => {
                        self.touch_mode(true);
                        self.finger = Some(t.id);
                        self.events.extend([Event::PointerMoved(p), Event::PointerDown]);
                    }
                    P::Moved if self.finger == Some(t.id) => self.events.push(Event::PointerMoved(p)),
                    P::Ended if self.finger == Some(t.id) => {
                        self.finger = None;
                        self.events.extend([Event::PointerMoved(p), Event::PointerUp, Event::PointerLeft]);
                    }
                    P::Cancelled if self.finger == Some(t.id) => {
                        // Lifted away from everything, so nothing is clicked.
                        self.finger = None;
                        let away = vec2(-1.0e6, -1.0e6);
                        self.events.extend([Event::PointerMoved(away), Event::PointerUp, Event::PointerLeft]);
                    }
                    _ => dirty = phase.is_some(),
                }
            }
            WindowEvent::PinchGesture { delta, .. } => {
                let z = (1.0 + delta) as f32;
                if z.is_finite() && z > 0.0 {
                    self.events.push(Event::Zoom(z));
                } else {
                    dirty = false;
                }
            }
            WindowEvent::RotationGesture { delta, .. } => {
                // winit turns counterclockwise; the screen's y points down.
                self.events.push(Event::Rotate(-delta.to_radians()));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(x, y) => vec2(x, y) * 56.0,
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(ppp);
                        vec2(p.x, p.y)
                    }
                };
                self.events.push(Event::Scroll(d));
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                self.events.push(Event::Modifiers(Modifiers {
                    shift: s.shift_key(),
                    ctrl: s.control_key(),
                    alt: s.alt_key(),
                    command: if cfg!(target_os = "macos") { s.super_key() } else { s.control_key() },
                }));
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let m = self.ctx.input.modifiers;
                if let Some(k) = self.key(&event.logical_key) {
                    if k == Key::Char('v') && m.command {
                        if let Some(t) = self.paste() {
                            self.events.push(Event::Paste(t));
                        }
                    } else {
                        self.events.push(Event::Key(k));
                    }
                }
                if !m.command
                    && let Some(t) = &event.text
                    && !t.chars().all(char::is_control)
                {
                    self.events.push(Event::Text(t.to_string()));
                }
            }
            WindowEvent::Ime(Ime::Commit(t)) => {
                self.events.push(Event::Preedit(String::new(), None));
                self.events.push(Event::Text(t));
            }
            WindowEvent::Ime(Ime::Preedit(t, c)) => self.events.push(Event::Preedit(t, c)),
            WindowEvent::Ime(Ime::Disabled) => self.events.push(Event::Preedit(String::new(), None)),
            WindowEvent::Focused(f) => {
                if !f {
                    self.app.paused(&mut self.ctx);
                }
                self.events.push(Event::Focus(f));
            }
            WindowEvent::DroppedFile(p) => self.app.file_dropped(&mut self.ctx, &p),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {}
            WindowEvent::Occluded(false) | WindowEvent::ThemeChanged(_) => {}
            _ => dirty = false,
        }
        self.redraw |= dirty;
        if dirty
            && let Some(t) = &mut self.trace
            && t.input.is_none()
        {
            t.input = Some((Instant::now(), label));
        }
        self.run_commands(el);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.run_commands(el);
        #[cfg(target_os = "android")]
        {
            if self.keyboard.poll(&self.android, &mut self.events) {
                self.redraw = true;
            }
            if self.text_toolbar.poll(&self.android, &mut self.events) {
                self.redraw = true;
            }
            if crate::android::take_insets().is_some() {
                self.redraw = true;
            }
        }
        let Some(live) = &mut self.live else { return };
        let now = Instant::now();
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
            self.redraw = true;
        }
        if self.redraw {
            // While it animates, one frame per refresh: the activity wakes
            // the loop on the next one.
            #[cfg(target_os = "android")]
            if !self.pacing.ready(&self.android, self.was_animating) {
                el.set_control_flow(ControlFlow::Wait);
                return;
            }
            live.window.request_redraw();
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        #[cfg(target_os = "android")]
        self.pacing.idle(&self.android);
        // Nothing to draw, but measurements may still be on their way.
        let mut until = self.wake_at;
        // Idle: make what the first menu would otherwise make as it opens.
        if live.renderer.warm_up() {
            let soon = now + Duration::from_millis(50);
            until = Some(until.map_or(soon, |at| at.min(soon)));
        }
        if live.renderer.stats_pending() {
            let stats = live.renderer.poll_stats();
            if self.ctx.apply_stats(stats) {
                live.window.request_redraw();
            }
            let soon = now + Duration::from_millis(8);
            until = Some(until.map_or(soon, |at| at.min(soon)));
        }
        el.set_control_flow(match until {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

impl Live {
    /// Configures `surface` for the window and keeps it.
    fn attach(&mut self, surface: wgpu::Surface<'static>, vsync: bool) -> Result<(), String> {
        let caps = surface.get_capabilities(&self.gpu.adapter);
        if !caps.formats.contains(&self.format) {
            return Err(format!("the new surface cannot show {:?}", self.format));
        }
        let size = self.window.inner_size();
        let mut config = surface
            .get_default_config(&self.gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the surface is not supported by the adapter")?;
        config.format = self.format;
        config.present_mode =
            if vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        // A phone keeps two frames in flight, as Android's own UI does with
        // its three buffers: a frame that runs over its refresh now and then,
        // while the GPU's clock ramps up, no longer costs one. A desktop keeps
        // one, for the shortest way from input to screen; a Mac takes a second
        // while its frames are slow, see `frames_in_flight`.
        config.desired_maximum_frame_latency = if cfg!(target_os = "android") { 2 } else { 1 };
        surface.configure(&self.gpu.device, &config);
        self.surface = Some((surface, config));
        Ok(())
    }
}

/// A frame this long has missed a refresh at 60 Hz.
const SLOW_FRAME_MS: f32 = 20.0;

/// How many frames a Mac keeps in flight. With one, a frame that runs over its
/// refresh waits for the next, which halves the frame rate. So a motion whose
/// frames stay slow gets a second one until it ends.
fn frames_in_flight(now: u32, slow_frames: u32, animating: bool) -> u32 {
    if !animating {
        1
    } else if slow_frames >= 3 {
        2
    } else {
        now
    }
}

/// Opens the GPU with a surface for `window`, on the preferred backends or
/// else the fallback ones.
fn open_gpu(window: &Arc<Window>, low_power: bool) -> Result<(Gpu, wgpu::Surface<'static>), String> {
    let mut error = String::from("no backend");
    for backends in [Gpu::BACKENDS, Gpu::FALLBACK] {
        if backends.is_empty() {
            continue;
        }
        let instance = Gpu::instance_with(backends);
        let surface = match instance.create_surface(window.clone()) {
            Ok(s) => s,
            Err(e) => {
                error = e.to_string();
                continue;
            }
        };
        match Gpu::new(instance, Some(&surface), low_power) {
            Ok(gpu) => return Ok((gpu, surface)),
            Err(e) => {
                log::warn!("{backends:?}: {e}");
                error = e;
            }
        }
    }
    Err(error)
}

/// Center the window on its monitor, smaller if it would not fit.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn fit_on_screen(window: &Window) {
    let Some(m) = window.current_monitor().or_else(|| window.primary_monitor()) else { return };
    let (area, at) = (m.size(), m.position());
    // Room for a taskbar or dock and the title bar.
    let reserve = (96.0 * m.scale_factor()) as u32;
    let size = window.inner_size();
    let w = size.width.min(area.width.saturating_sub(reserve / 4));
    let h = size.height.min(area.height.saturating_sub(reserve));
    if (w, h) != (size.width, size.height) {
        let _ = window.request_inner_size(PhysicalSize::new(w, h));
    }
    let x = at.x + (area.width.saturating_sub(w) / 2) as i32;
    let y = at.y + (area.height.saturating_sub(h + reserve / 2) / 3) as i32;
    window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
}

#[cfg(not(target_os = "android"))]
fn open_url(u: &str) {
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("explorer").arg(u).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(u).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(u).spawn();
    if let Err(e) = r {
        log::warn!("could not open {u}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_motion_gets_a_second_frame_until_it_ends() {
        assert_eq!(frames_in_flight(1, 2, true), 1);
        assert_eq!(frames_in_flight(1, 3, true), 2);
        // Fast again, but still the same motion.
        assert_eq!(frames_in_flight(2, 0, true), 2);
        assert_eq!(frames_in_flight(2, 9, false), 1);
    }
}
