//! The state of one window: input, theme, layers, widget memory and the
//! measurements glass adapts to.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::accessibility::{Access, Action, LayerInfo, Node, Role};
use crate::animation::{Spring, Spring2d, SpringRect, Tuning};
use crate::color::Color;
use crate::geometry::{Rect, Vec2, vec2};
use crate::input::{Event, Input, Key};
use crate::material::Glass;
use crate::paint::{ImageId, Paint, Painter};
use crate::text::{TextEngine, TextStyle, Weight};
use crate::theme::{Surface, Theme};

mod gesture;
pub use gesture::{Pinch, PinchPhase};

/// Identifies a widget across frames, so it can keep state such as an
/// animation or a scroll position.
///
/// Ids are hashes. Widgets added to a [`Ui`](crate::Ui) get one from their
/// position automatically. Give your own with [`Id::new`] when the widget
/// can move in the layout, for example in a list that reorders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u64);

impl Id {
    /// Creates an id from any hashable value.
    pub fn new(source: impl Hash) -> Self {
        let mut h = std::hash::DefaultHasher::new();
        source.hash(&mut h);
        Id(h.finish())
    }
    /// Derives a child id, for a part of this widget.
    pub fn with(self, source: impl Hash) -> Self {
        let mut h = std::hash::DefaultHasher::new();
        self.0.hash(&mut h);
        source.hash(&mut h);
        Id(h.finish())
    }
}

/// Where a layer sits in the stack. Later orders draw on top and get input
/// first. Within one order, the layer used or clicked last is on top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Order {
    /// Behind everything, such as a wallpaper.
    Background,
    /// The app content.
    Content,
    /// Floating bars: toolbars, tab bars and sidebars.
    Bar,
    /// Floating windows.
    Window,
    /// Alerts and sheets, which block everything below.
    Modal,
    /// Menus and other popups.
    Popup,
    /// Toasts.
    Toast,
    /// Tooltips and items being dragged.
    Tooltip,
}

/// What a widget reacts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    /// Only hovering. It still blocks the widgets below it.
    Hover,
    /// Clicks, reported when the button is released over the widget.
    Click,
    /// Clicks reported as soon as the button goes down, for controls that
    /// select, such as rows of a sidebar. Like a sidebar on macOS, the
    /// selection does not wait for the release.
    Press,
    /// Clicks and drags.
    Drag,
}

/// The mouse cursor shape. Set [`Context::cursor`] while drawing a widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cursor {
    /// The arrow.
    #[default]
    Default,
    /// A hand, for things that can be clicked.
    Pointer,
    /// A text cursor.
    Text,
    /// For things that can be dragged.
    Grab,
    /// A horizontal resize arrow.
    ResizeHorizontal,
    /// The widget is disabled.
    NotAllowed,
}

/// What happened to a widget this frame.
#[derive(Clone, Copy, Debug)]
pub struct Response {
    /// The widget's id.
    pub id: Id,
    /// Where the widget is.
    pub rect: Rect,
    /// The pointer is over the widget and nothing else is being dragged.
    pub hovered: bool,
    /// The pointer is down and the press started on this widget.
    pub held: bool,
    /// The press started on this widget this frame.
    pub pressed: bool,
    /// A press that started on this widget ended this frame.
    pub released: bool,
    /// The widget was clicked, with the pointer, the keyboard or a screen
    /// reader.
    pub clicked: bool,
    /// A long press on the widget ended this frame. Only widgets that bloom
    /// on a long press report it, such as
    /// [`Button::long_press`](crate::widgets::button::Button::long_press).
    pub long_pressed: bool,
    /// The press this frame is the second of a double click.
    pub double_clicked: bool,
    /// The secondary button was pressed over the widget.
    pub secondary_clicked: bool,
    /// The widget has keyboard focus.
    pub focused: bool,
    /// The value the widget edits changed this frame.
    pub changed: bool,
    /// How far the pointer moved while held.
    pub delta: Vec2,
    /// Pointer position, if the pointer is in the window.
    pub pointer: Option<Vec2>,
}

impl Response {
    /// A response where nothing happened.
    pub(crate) fn idle(id: Id, rect: Rect, pointer: Option<Vec2>) -> Self {
        Response {
            id,
            rect,
            hovered: false,
            held: false,
            pressed: false,
            released: false,
            clicked: false,
            long_pressed: false,
            double_clicked: false,
            secondary_clicked: false,
            focused: false,
            changed: false,
            delta: Vec2::ZERO,
            pointer,
        }
    }
    /// Returns [`Response::clicked`].
    pub fn clicked(&self) -> bool {
        self.clicked
    }
    /// Returns [`Response::changed`].
    pub fn changed(&self) -> bool {
        self.changed
    }
    /// Returns [`Response::hovered`].
    pub fn hovered(&self) -> bool {
        self.hovered
    }
}

/// The least width and height a finger can hit, in points. A control smaller
/// than this on a touch screen reacts a little beyond its edges.
pub const MIN_TOUCH_TARGET: f32 = 44.0;

#[derive(Clone, Copy)]
struct Hit {
    id: Id,
    /// What reacts to the pointer: the widget's visible rectangle, on a
    /// touch screen grown to [`MIN_TOUCH_TARGET`] around its center.
    rect: Rect,
    /// The visible rectangle itself.
    real: Rect,
    layer: usize,
    sense: Sense,
    /// Axes a scroll area takes wheel input for: bit 0 x, bit 1 y.
    scroll: u8,
    /// A widget that drags only sideways. See [`Context::drags_sideways`].
    sideways: bool,
    /// A region that takes pinches, see [`Context::pinch`]. It never takes
    /// the pointer from the widgets in and under it.
    pinch: bool,
}

/// A finger on a touch screen that may become a scroll.
#[derive(Clone, Debug)]
struct Pan {
    /// The scroll areas under the finger when it went down, by axis.
    areas: [Option<Id>; 2],
    /// The finger went down on a widget that drags itself, such as a slider.
    blocked: bool,
    /// The finger went down on a widget that drags only sideways: up or
    /// down, it still scrolls the area around it.
    sideways: bool,
    /// The axis being scrolled, once the finger moved far enough.
    axis: Option<usize>,
    /// Movement of the finger along `axis` this frame, in points.
    delta: f32,
    /// Recent positions of the finger along `axis` and their time.
    samples: Vec<(f64, f32)>,
    /// The finger was lifted last frame.
    ended: bool,
    /// Where the finger was last seen. It is gone in the frame it lifts.
    last: Vec2,
}

/// How far a finger moves before a press becomes a scroll, in points.
pub(crate) const TOUCH_SLOP: f32 = 8.0;

struct Layer {
    id: Id,
    order: Order,
    z: u64,
    used: u64,
    /// The cached layer it was drawn in, and the frame. See
    /// [`Context::cached_layer`].
    group: Option<(u16, u64)>,
}

/// What is behind a glass element, smoothed.
#[derive(Clone, Copy, Debug, Default)]
struct Adapt {
    mean: f32,
    dev: f32,
    known: bool,
    is_dark: bool,
    dark: Spring,
    boost: Spring,
    used: u64,
    used_time: f64,
}

/// How a glass element should look over what is behind it. Returned by
/// [`Context::backdrop`] and [`Context::prepare_glass`].
#[derive(Clone, Copy, Debug)]
pub struct Backdrop {
    /// 0 for light glass with dark labels, 1 for dark glass with light labels.
    pub darkness: f32,
    /// Extra shadow over busy content, from 0 to 1.
    pub shadow_boost: f32,
}

impl Backdrop {
    /// Returns the surface for content drawn on this glass.
    pub fn surface(&self) -> Surface {
        Surface::Glass { dark: self.darkness }
    }
}

/// A request from the UI to the window host, handled after the frame.
#[derive(Clone, Debug)]
pub enum HostCommand {
    /// Put text on the clipboard.
    Copy(String),
    /// Open a web address in the default browser.
    OpenUrl(String),
    /// Close the window and end [`run`](crate::run).
    Close,
    /// Hide the window. The app keeps running and can show it again.
    Hide,
    /// Show the window and bring it to the front.
    Show,
    /// Play a haptic feel.
    Haptic(crate::haptics::Feel),
    /// Play `count` ticks, `gap` milliseconds apart, rising in strength: a
    /// fan of items spilling out.
    /// Shows the system's text magnifier over a point in window pixels, or
    /// puts it away.
    Magnify(Option<(i32, i32)>),
    HapticCascade {
        /// Number of ticks.
        count: u32,
        /// Milliseconds between ticks.
        gap: u32,
    },
}

/// Wakes the window from another thread, for example when a download
/// finishes. Get one from [`Context::waker`]. Cloning is cheap.
#[derive(Clone)]
pub struct Waker(pub(crate) std::sync::Arc<dyn Fn() + Send + Sync>);

impl Waker {
    /// Asks the window for a new frame. Safe to call from any thread.
    pub fn wake(&self) {
        (self.0)();
    }
}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Waker")
    }
}

pub(crate) struct ImageUpload {
    pub id: ImageId,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub mipmaps: bool,
    pub update: bool,
}

/// The state of one window. Every widget reads and writes it.
///
/// [`App::update`](crate::App::update) gets it each frame. Most code reaches
/// it through [`Ui::ctx`](crate::Ui::ctx).
pub struct Context {
    /// Input of the current frame.
    pub input: Input,
    /// Appearance and accessibility settings.
    pub theme: Theme,
    pub(crate) paint: Paint,
    /// Text layout and fonts.
    pub text: TextEngine,
    /// Seconds since the app started.
    pub time: f64,
    /// Seconds since the last frame, at most 1/24 so an idle gap does not
    /// turn into one big animation step.
    pub dt: f32,
    /// Number of the current frame.
    pub frame: u64,
    /// The window, in points. Its top left corner is `(0, 0)`.
    pub screen: Rect,
    /// The window and keyboard measurements were last taken for.
    stats_shape: (Vec2, f32),
    stats_hold: u64,
    /// Physical pixels per point, from the display scale.
    pub pixels_per_point: f32,
    /// The part of [`Self::screen`] that system bars and a display cutout
    /// leave free. Lay out controls inside it and let backgrounds fill the
    /// screen. The same as the screen on desktop.
    pub safe_area: Rect,
    /// Height of the soft keyboard in points, 0 while it is hidden. It covers
    /// the bottom of the screen; move up what must stay visible while typing,
    /// such as the content around a focused field.
    pub keyboard_height: f32,
    /// Left, top, right and bottom insets of the safe area in points, and the
    /// height of the soft keyboard. The window host sets them.
    pub(crate) insets: [f32; 5],
    /// Color behind everything.
    pub clear_color: Color,
    /// How far glass may be simplified to keep up with the display. Windows
    /// start with [`Quality::Auto`](crate::Quality::Auto), which steps down
    /// only on a GPU that cannot keep up.
    pub quality: crate::Quality,
    /// Mouse cursor for this frame. Widgets set it while hovered.
    pub cursor: Cursor,
    /// Requests to the window host, handled after the frame.
    pub host_commands: Vec<HostCommand>,
    pub(crate) uploads: Vec<ImageUpload>,
    pub(crate) removed_images: Vec<ImageId>,
    pub(crate) recycled_image_buffers: Vec<Vec<u8>>,
    /// Caret of the focused text field, where an input method shows its
    /// candidates. The field sets it every frame it has focus.
    pub ime_area: Option<Rect>,
    /// The focused text field as a soft keyboard sees it: text, selection,
    /// composing region and kind. The field sets it every frame it has
    /// focus; the window host keeps the keyboard in step with it.
    pub ime_field: Option<crate::input::ImeField>,
    /// A selection made with a finger that wants the system's text toolbar.
    /// The focused field sets it; the window host shows the toolbar.
    pub text_toolbar: Option<crate::input::TextToolbar>,
    next_image: u32,
    /// State by id: the value, and the frame and time it was last used.
    states: HashMap<(Id, TypeId), Stored>,
    retention: f64,
    hidden: u32,
    /// Inside [`Self::hidden`], text and icons are still rasterized.
    pub(crate) warm_text: bool,
    /// Glass whose light or dark tone or shadow eased this frame, as it
    /// follows what is behind it; for the frame log.
    pub(crate) adapting: u32,
    /// Measurements of backdrops applied this frame and how many of them
    /// changed a tone; for the frame log.
    pub(crate) measured: (u32, u32),
    repaint_at: Option<f64>,
    waker: Option<Waker>,
    layers: Vec<Layer>,
    z_top: u64,
    hits: Vec<Hit>,
    prev_hits: Vec<Hit>,
    pub(crate) hovered: Option<Id>,
    scroll_target: [Option<Id>; 2],
    /// A finger that moves over a scroll area.
    pan: Option<Pan>,
    /// A scroll area a finger threw: its id, the axis and the speed of the
    /// finger in points per second.
    fling: Option<(Id, usize, f32)>,
    /// The scroll areas under a finger that just went down.
    caught: [Option<Id>; 2],
    /// A scroll area that was still moving from a throw last frame.
    gliding: Option<Id>,
    /// A pinch or another gesture of two fingers in progress.
    gesture: Option<gesture::Gesture>,
    /// A zoom of the touchpad or ctrl and the wheel this frame, and the
    /// region it zooms.
    wheel_pinch: Option<(Id, Pinch)>,
    /// The widget that claimed the press, see [`Context::claim_touch`].
    claimed: Option<Id>,
    /// When the press began, and whether it strayed from where it began.
    press_time: f64,
    press_strayed: bool,
    pub(crate) active: Option<Id>,
    /// Popups whose content is being drawn, innermost last.
    pub(crate) popup_stack: Vec<Id>,
    /// A menu row chosen this frame in the innermost popup.
    pub(crate) chosen_row: Option<Id>,
    /// The widest natural width of the rows of the popup being drawn, in
    /// points: a menu is never narrower than its rows.
    pub(crate) menu_fit: f32,
    /// The menu row whose click is being delivered after its menu folded.
    pub(crate) delivering: Option<Id>,
    pub(crate) focus: Option<Id>,
    focus_by_key: bool,
    focus_list: Vec<Id>,
    focus_seen: bool,
    /// A widget that got focus from the keyboard or a screen reader and should
    /// be scrolled into view, with the frames left to find it.
    pub(crate) reveal: Option<(Id, u8)>,
    /// Where that widget was drawn this frame.
    pub(crate) reveal_rect: Option<Rect>,
    adapt: HashMap<u64, Adapt>,
    repaint: bool,
    /// With a system trace recorded: what first asked for the next frame.
    pub(crate) repaint_by: Option<&'static std::panic::Location<'static>>,
    relayout: bool,
    light: Spring,
    tilt: Vec2,
    scroll_energy: f32,
    toasts: Vec<crate::widgets::toast::ToastState>,
    pub(crate) toast_taken: Vec<String>,
    open_popups: HashMap<Id, bool>,
    /// The last frame a menu's morph was live or its button held.
    pub(crate) morph_seen: u64,
    /// Inside [`Self::still_layer`]: glass keeps how it has adapted.
    still: u32,
    /// The next cached layer carries its backdrop as its ground
    /// ([`Self::grounded`]).
    ground_next: bool,
    access: Access,
    drawn: Vec<usize>,
    drag: Option<Drag>,
    morphs: HashMap<Id, Morph>,
    /// The cached layers being drawn, innermost last: the index of each in
    /// the frame's list, and its offset in points and opacity, the outer
    /// ones included.
    cache_stack: Vec<(u16, Vec2, f32)>,
}

/// A widget's state, with the frame and time it was last used.
type Stored = (Box<dyn Any>, u64, f64);

/// An element shown by one view after another. See [`Context::morph`].
#[derive(Clone, Copy)]
struct Morph {
    view: Id,
    shape: SpringRect,
    /// Where the view put the element in the last frame.
    target: Rect,
    moving: bool,
    seen: u64,
}

/// Something picked up with [`Ui::drag_source`](crate::Ui::drag_source).
struct Drag {
    source: Id,
    payload: Box<dyn Any>,
    /// Pointer position inside the item when it was picked up.
    grab: Vec2,
    size: Vec2,
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

impl Context {
    /// Creates the state of a window with the default theme.
    pub fn new() -> Self {
        Self {
            input: Input::new(),
            theme: Theme::default(),
            paint: Paint::default(),
            text: TextEngine::new(),
            time: 0.0,
            dt: 0.0,
            frame: 0,
            screen: Rect::default(),
            stats_shape: (Vec2::ZERO, 0.0),
            stats_hold: 0,
            pixels_per_point: 1.0,
            safe_area: Rect::default(),
            keyboard_height: 0.0,
            insets: [0.0; 5],
            clear_color: Color::gray(0.85),
            quality: crate::Quality::Auto,
            cursor: Cursor::Default,
            host_commands: Vec::new(),
            uploads: Vec::new(),
            removed_images: Vec::new(),
            recycled_image_buffers: Vec::new(),
            ime_area: None,
            ime_field: None,
            text_toolbar: None,
            next_image: 1,
            states: HashMap::new(),
            retention: 300.0,
            hidden: 0,
            warm_text: false,
            adapting: 0,
            measured: (0, 0),
            repaint_at: None,
            waker: None,
            layers: Vec::new(),
            z_top: 0,
            hits: Vec::new(),
            prev_hits: Vec::new(),
            hovered: None,
            scroll_target: [None; 2],
            pan: None,
            fling: None,
            caught: [None; 2],
            gliding: None,
            gesture: None,
            wheel_pinch: None,
            claimed: None,
            press_time: 0.0,
            press_strayed: false,
            active: None,
            popup_stack: Vec::new(),
            chosen_row: None,
            menu_fit: 0.0,
            delivering: None,
            focus: None,
            focus_by_key: false,
            focus_list: Vec::new(),
            focus_seen: false,
            reveal: None,
            reveal_rect: None,
            adapt: HashMap::new(),
            repaint: false,
            repaint_by: None,
            relayout: false,
            light: Spring::default(),
            tilt: Vec2::ZERO,
            scroll_energy: 0.0,
            toasts: Vec::new(),
            toast_taken: Vec::new(),
            open_popups: HashMap::new(),
            morph_seen: 0,
            still: 0,
            ground_next: false,
            access: Access::default(),
            drawn: Vec::new(),
            drag: None,
            morphs: HashMap::new(),
            cache_stack: Vec::new(),
        }
    }

    // ----- frame -----

    /// Starts a frame of `size` points at `pixels_per_point`, `time` seconds after
    /// the start, with the input `events`. The window host and
    /// [`Headless`](crate::headless::Headless) call it for you.
    pub fn begin_frame(&mut self, size: Vec2, ppp: f32, time: f64, events: &[Event]) {
        // A long idle gap must not turn into one huge animation step.
        self.dt = ((time - self.time) as f32).clamp(0.0, 1.0 / 24.0);
        self.time = time;
        self.frame += 1;
        self.pixels_per_point = ppp;
        self.screen = Rect::from_min_size(Vec2::ZERO, size);
        let [left, top, right, bottom, keyboard] = self.insets;
        self.safe_area =
            Rect { min: vec2(left, top), max: size - vec2(right, bottom) }.intersect(self.screen);
        self.keyboard_height = keyboard.min(size.y);
        // While the keyboard or the window moves, what was measured behind a
        // glass belongs to where it was: bars flashed dark for a frame or two.
        let shape = (size, self.keyboard_height);
        if shape != self.stats_shape {
            self.stats_shape = shape;
            self.stats_hold = self.frame + 6;
        }
        self.cursor = Cursor::Default;
        self.repaint = false;
        self.repaint_by = None;
        self.relayout = false;
        self.repaint_at = None;
        self.hidden = 0;
        self.ime_area = None;
        self.ime_field = None;
        self.text_toolbar = None;
        self.reveal_rect = None;
        self.input.begin(events, time);
        self.access.nodes.clear();
        self.access.requests.clear();
        for e in events {
            if let Event::Access(id, a) = e {
                self.access_request(*id, a.clone());
            }
        }
        self.paint.begin(ppp);
        self.paint.groups.clear();
        self.cache_stack.clear();
        self.paint.glass_tint = self.theme.glass_tint;
        self.paint.glass_style = self.theme.glass_style;
        self.paint.reduce_transparency = self.theme.reduce_transparency;
        self.paint.increase_contrast = self.theme.increase_contrast;
        self.paint.legacy = self.theme.legacy_glass.then_some((self.theme.legacy_surface, self.theme.dark));
        self.paint.legacy_shadows = self.theme.legacy_shadows;
        self.paint.experimental_shadows = self.theme.experimental_shadows;
        self.paint.apple = (self.theme.experimental_glass && !self.theme.legacy_glass).then_some((
            self.theme.clear,
            self.theme.dark,
            self.theme.experimental_tint,
        ));
        self.paint.apple_bend = (self.theme.experimental_refraction, self.theme.experimental_depth);
        self.text.begin_frame(ppp, time);

        std::mem::swap(&mut self.hits, &mut self.prev_hits);
        self.hits.clear();
        self.hovered = None;
        self.scroll_target = [None; 2];
        if let Some(p) = self.input.pointer {
            let key = |h: &Hit, i: usize| {
                let l = &self.layers[h.layer];
                (l.order, l.z, i)
            };
            type Best = Option<((Order, u64, usize), Hit)>;
            let mut best: Best = None;
            let mut best_scroll: [Best; 2] = [None; 2];
            // A control the finger reaches only through its grown rectangle,
            // by its squared distance: the nearest one wins.
            let mut near: Option<(f32, (Order, u64, usize), Hit)> = None;
            for (i, h) in self.prev_hits.iter().enumerate() {
                if h.pinch || !h.rect.contains(p) {
                    continue;
                }
                let k = key(h, i);
                if h.scroll == 0 {
                    if h.real.contains(p) {
                        if best.as_ref().is_none_or(|b| k > b.0) {
                            best = Some((k, *h));
                        }
                    } else {
                        let d = vec2(
                            (h.real.min.x - p.x).max(p.x - h.real.max.x).max(0.0),
                            (h.real.min.y - p.y).max(p.y - h.real.max.y).max(0.0),
                        );
                        let d = d.dot(d);
                        if near.as_ref().is_none_or(|n| d < n.0 || (d == n.0 && k > n.1)) {
                            near = Some((d, k, *h));
                        }
                    }
                    continue;
                }
                for (axis, slot) in best_scroll.iter_mut().enumerate() {
                    if h.scroll & (1 << axis) != 0 && slot.as_ref().is_none_or(|b| k > b.0) {
                        *slot = Some((k, *h));
                    }
                }
            }
            // A control only nearly hit takes the press unless something
            // above it is really under the finger.
            if let Some((_, k, h)) = near
                && best.as_ref().is_none_or(|b| k > b.0)
            {
                best = Some((k, h));
            }
            // A scroll area below an opaque layer does not scroll.
            let top = best.map(|(k, _)| (k.0, k.1));
            for (axis, s) in best_scroll.iter().enumerate() {
                if let Some((ks, s)) = s
                    && top.is_none_or(|t| (ks.0, ks.1) >= t)
                {
                    self.scroll_target[axis] = Some(s.id);
                }
            }
            if let Some((_, h)) = best {
                self.hovered = Some(h.id);
                if self.input.pressed {
                    if h.sense != Sense::Hover {
                        self.active = Some(h.id);
                    }
                    // Raise the clicked window.
                    self.z_top += 1;
                    let z = self.z_top;
                    self.layers[h.layer].z = z;
                }
            }
        }
        self.update_pan();
        self.update_press();
        self.update_gestures();
        if self.input.pressed {
            self.focus_by_key = false;
            if self.hovered != self.focus {
                self.focus = None;
            }
        }
        if self.drag.is_some() && self.input.take_key(Key::Escape) {
            self.drag = None;
            self.active = None;
        }
        if self.input.take_key(Key::Tab) {
            self.move_focus(if self.input.modifiers.shift { -1 } else { 1 });
        }
        self.focus_list.clear();
        self.focus_seen = false;

        // The virtual light stays put, except for device tilt and a hint of
        // movement while scrolling.
        let mut target = self.tilt.x + self.scroll_energy * 0.22;
        self.scroll_energy *= (-self.dt * 9.0).exp();
        // Left to decay forever, the energy changed the light on every frame
        // drawn for a thousand frames after a scroll, and every change of the
        // light draws the whole window again.
        if self.scroll_energy.abs() < 1e-3 {
            self.scroll_energy = 0.0;
        }
        if self.theme.reduce_motion {
            target = 0.0;
        }
        if self.light.step(target, Tuning::new(0.55, 1.0), self.dt) {
            self.repaint = true;
        }
    }

    /// Ends the frame and builds the draw list. The window host and
    /// [`Headless`](crate::headless::Headless) call it for you.
    pub fn end_frame(&mut self) {
        if repaint_log()
            && let Some(at) = self.repaint_by
        {
            eprintln!("repaint by {}:{} frame {}", at.file(), at.line(), self.frame);
        }
        // A focused widget is revealed once. Give up on one that is not drawn.
        self.reveal = match self.reveal {
            Some(_) if self.reveal_rect.is_some() => None,
            Some((id, frames)) if frames > 0 => Some((id, frames - 1)),
            _ => None,
        };
        crate::widgets::toast::show_toasts(self);
        if self.input.released || !self.input.down {
            self.active = None;
            self.claimed = None;
            if self.drag.take().is_some() {
                self.repaint = true;
            }
        }
        if self.drag.is_some() {
            self.repaint = true;
        }
        if self.focus.is_some() && !self.focus_seen {
            self.focus = None;
        }
        // Forget the state of widgets that have not been drawn for a while.
        // Both the frames and the time must have passed, so a window that
        // draws all the time, such as one with a level meter, keeps the state
        // of a page it left a moment ago.
        if self.frame.is_multiple_of(600) {
            let (f, now, keep) = (self.frame, self.time, self.retention);
            self.states.retain(|_, v| f - v.1 < 1200 || now - v.2 < keep);
            self.adapt.retain(|_, a| f - a.used < 1200 || now - a.used_time < keep);
            self.morphs.retain(|_, m| f - m.seen < 1200);
        }
        let mut order: Vec<usize> =
            (0..self.layers.len()).filter(|&i| self.layers[i].used == self.frame).collect();
        order.sort_by_key(|&i| (self.layers[i].order, self.layers[i].z, i));
        let frame = self.frame;
        let roles = &mut self.paint.layer_roles;
        roles.clear();
        roles.extend(self.layers.iter().map(|l| {
            let group = l.group.filter(|g| g.1 == frame).map(|g| g.0);
            (group, l.order == Order::Background)
        }));
        self.paint.flatten(&order);
        self.drawn = order;
        // To 1/1024 of a radian: the light changes only when it shows.
        let a = (self.light.value * 1024.0).round() / 1024.0;
        let d = &mut self.paint.data;
        d.clear = self.clear_color.to_array();
        d.light = [a.sin(), -a.cos()];
        d.time = self.time as f32;
        d.ppp = self.pixels_per_point;
        d.quality = self.quality;
        // A cached layer's glass is lit and sized like the rest of the frame.
        // Without these it was drawn unlit while its screen slid, and its top
        // shade and bottom glow came on only once the screen came to rest.
        for g in &mut d.groups {
            let gd = &mut g.data;
            (gd.clear, gd.light, gd.time, gd.ppp, gd.quality) = (d.clear, d.light, d.time, d.ppp, d.quality);
        }
        if self.input.pending() || self.text.needs_rebuild() || self.text.paths_want_frame() {
            self.repaint = true;
        }
        // Glyphs drawn before the atlas grew point at the old layout of it.
        if self.text.take_grown() {
            self.relayout = true;
        }
    }

    /// Asks for another frame as soon as possible. Call it every frame while
    /// something animates. An idle window draws nothing.
    #[track_caller]
    pub fn request_repaint(&mut self) {
        self.note_repaint();
        self.repaint = true;
    }
    /// Remembers, while a system trace is recorded, where the first request
    /// for the next frame came from (see `systrace`).
    #[track_caller]
    #[inline]
    pub(crate) fn note_repaint(&mut self) {
        if self.repaint_by.is_none() && (crate::systrace::enabled() || repaint_log()) {
            self.repaint_by = Some(std::panic::Location::caller());
        }
    }
    /// Returns `true` if another frame was asked for.
    pub fn wants_repaint(&self) -> bool {
        self.repaint
    }
    /// Asks for a frame once `delay` has passed, such as the next blink of a
    /// caret or the next reading of a meter. The window sleeps until then.
    /// The earliest request of a frame wins.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn f(ctx: &mut Context) {
    /// // A meter that updates 25 times a second.
    /// ctx.request_repaint_after(std::time::Duration::from_millis(40));
    /// # }
    /// ```
    pub fn request_repaint_after(&mut self, delay: std::time::Duration) {
        let at = self.time + delay.as_secs_f64();
        self.repaint_at = Some(self.repaint_at.map_or(at, |old| old.min(at)));
    }
    /// Returns when a frame was asked for with [`Self::request_repaint_after`],
    /// in seconds since the start like [`Self::time`].
    pub fn repaint_deadline(&self) -> Option<f64> {
        self.repaint_at
    }
    /// Returns a [`Waker`] that asks for a frame from another thread, or
    /// `None` without a window, as in [`Headless`](crate::headless::Headless).
    pub fn waker(&self) -> Option<Waker> {
        self.waker.clone()
    }
    pub(crate) fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }
    /// Keeps the state of widgets that are not drawn for at least `keep`.
    /// State is dropped only when both this time and 1200 frames have passed
    /// since it was last used. The default is five minutes.
    pub fn set_retention(&mut self, keep: std::time::Duration) {
        self.retention = keep.as_secs_f64();
    }
    /// Tells the host that sizes used for layout this frame were guesses. The
    /// frame runs again before it is shown.
    ///
    /// Call it too when input changed state that was already drawn earlier in
    /// the same frame. A page drawn before the sidebar that switches it would
    /// otherwise show the old page for one more frame. [`nav_list`](crate::prelude::nav_list)
    /// does this for you.
    pub fn request_relayout(&mut self) {
        if self.hidden == 0 {
            self.relayout = true;
        }
    }

    /// Runs `f` without showing anything it draws. Layout, text shaping,
    /// animations and widget state work as usual, but nothing is painted,
    /// nothing reacts to the pointer, and nothing takes focus or appears to
    /// screen readers. Use it to prepare a page before it is shown, so its
    /// first frame is as fast as the ones after it.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn settings(ui: &mut Ui) {}
    /// # fn f(ctx: &mut Context, area: Rect) {
    /// // Same region id as when the page is shown, so it shares the state.
    /// ctx.hidden(|ctx| region(ctx, "settings", area, settings));
    /// # }
    /// ```
    pub fn hidden<R>(&mut self, f: impl FnOnce(&mut Context) -> R) -> R {
        let saved = self.enter_hidden();
        let out = f(self);
        self.leave_hidden(saved);
        out
    }
    pub(crate) fn enter_hidden(&mut self) -> (bool, bool, Option<f64>) {
        self.hidden += 1;
        (self.repaint, self.relayout, self.repaint_at)
    }
    pub(crate) fn leave_hidden(&mut self, saved: (bool, bool, Option<f64>)) {
        self.hidden -= 1;
        // What is not shown asks for no frames.
        (self.repaint, self.relayout, self.repaint_at) = saved;
    }
    /// Returns `true` inside [`Self::hidden`].
    pub fn is_hidden(&self) -> bool {
        self.hidden > 0
    }
    /// Returns `true` if the frame should run again before it is shown.
    pub fn wants_relayout(&self) -> bool {
        self.relayout
    }

    /// Sets the tilt of the device in radians. It turns the highlights on glass.
    pub fn set_tilt(&mut self, tilt: Vec2) {
        self.tilt = tilt;
    }
    /// Adds to the movement that briefly turns the highlights while scrolling.
    pub fn add_scroll_energy(&mut self, v: f32) {
        self.scroll_energy = (self.scroll_energy + v).clamp(-1.0, 1.0);
    }

    // ----- memory -----

    /// Returns a copy of the state stored for `id`, or the default if there is
    /// none.
    pub fn get<T: Clone + Default + 'static>(&mut self, id: Id) -> T {
        self.try_get(id).unwrap_or_default()
    }
    /// Returns a copy of the state stored for `id`, if there is any.
    pub fn try_get<T: Clone + 'static>(&mut self, id: Id) -> Option<T> {
        let (f, now) = (self.frame, self.time);
        let (b, used, at) = self.states.get_mut(&(id, TypeId::of::<T>()))?;
        (*used, *at) = (f, now);
        b.downcast_ref::<T>().cloned()
    }
    /// Moves the state out, leaving nothing stored. Cheaper than [`Self::get`] for
    /// large state. Put it back with [`Self::set`].
    pub fn take<T: Default + 'static>(&mut self, id: Id) -> T {
        match self.states.remove(&(id, TypeId::of::<T>())) {
            Some((b, ..)) => b.downcast::<T>().map(|b| *b).unwrap_or_default(),
            None => T::default(),
        }
    }
    /// Stores state for `id`. State that is not used for a while is dropped,
    /// see [`Self::set_retention`].
    pub fn set<T: 'static>(&mut self, id: Id, value: T) {
        let (f, now) = (self.frame, self.time);
        // Overwrite the stored value in place, so state kept from frame to
        // frame costs no allocation.
        match self.states.entry((id, TypeId::of::<T>())) {
            std::collections::hash_map::Entry::Occupied(mut e) => {
                let (b, used, at) = e.get_mut();
                match b.downcast_mut::<T>() {
                    Some(v) => *v = value,
                    None => *b = Box::new(value),
                }
                (*used, *at) = (f, now);
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert((Box::new(value), f, now));
            }
        }
    }

    /// Moves a value stored under `id` towards `target` on a spring and returns
    /// it. Keeps asking for frames until it arrives.
    #[track_caller]
    pub fn animate(&mut self, id: Id, target: f32, tuning: Tuning) -> f32 {
        let mut s: Spring = self.get(id);
        if s.step(target, self.tuning(tuning), self.dt) {
            self.note_repaint();
            self.repaint = true;
        }
        self.set(id, s);
        s.value
    }
    /// Like [`Self::animate`], towards 1 when `on` and 0 when off.
    #[track_caller]
    pub fn animate_bool(&mut self, id: Id, on: bool, tuning: Tuning) -> f32 {
        self.animate(id, on as u32 as f32, tuning)
    }
    /// Like [`Self::animate`], for a point. Returns the spring, so you can read
    /// its velocity too.
    #[track_caller]
    pub fn animate_vec2(&mut self, id: Id, target: Vec2, tuning: Tuning) -> Spring2d {
        let mut s: Spring2d = self.get(id);
        if s.step(target, self.tuning(tuning), self.dt) {
            self.note_repaint();
            self.repaint = true;
        }
        self.set(id, s);
        s
    }

    /// The motion style in effect, see [`Theme::motion_style`].
    pub fn motion(&self) -> crate::motion::MotionStyle {
        self.theme.motion_style()
    }

    /// Returns `tuning` as it should be used: unchanged, or short and without
    /// overshoot when [`Theme::reduce_motion`] is on.
    pub fn tuning(&self, tuning: Tuning) -> Tuning {
        if self.theme.reduce_motion { Tuning::new(tuning.response.min(0.25), 1.0) } else { tuning }
    }

    // ----- layers -----

    /// Returns the index of the layer `id`, created on first use. Layers draw in
    /// [`Order`], and within an order the one used or clicked last is on top.
    pub fn layer(&mut self, id: Id, order: Order) -> usize {
        let i = match self.layers.iter().position(|l| l.id == id) {
            // Content that is not shown does not raise or keep its layer.
            Some(i) if self.hidden > 0 => {
                self.paint.ensure_layer(i);
                return i;
            }
            Some(i) => i,
            None => {
                self.z_top += 1;
                // Reuse slots of layers that are gone.
                let f = self.frame;
                let l = Layer { id, order, z: self.z_top, used: f, group: None };
                match self.layers.iter().position(|l| f - l.used > 240) {
                    Some(i) => {
                        self.layers[i] = l;
                        i
                    }
                    None => {
                        self.layers.push(l);
                        self.layers.len() - 1
                    }
                }
            }
        };
        if self.layers[i].used + 1 < self.frame {
            // Reappearing layers go to the front of their order.
            self.z_top += 1;
            self.layers[i].z = self.z_top;
        }
        self.layers[i].order = order;
        self.layers[i].used = self.frame;
        // Inside a cached layer, what moves with the screen is cached with
        // it; sheets, menus and what is above them stay live.
        if let Some(&(g, ..)) = self.cache_stack.last()
            && order < Order::Modal
            && order > Order::Background
        {
            self.layers[i].group = Some((g, self.frame));
        }
        self.paint.ensure_layer(i);
        i
    }

    /// Draws a screen that only moves or fades, such as one sliding in or
    /// out in a page transition, as Android's render nodes do. `f` draws it
    /// at rest: in place and opaque. While `offset` (in points) is not zero
    /// or `opacity` is below 1, what it draws is cached in a texture, which
    /// each frame is only composited at `offset` and `opacity` over what is
    /// below. The texture is drawn again only where what `f` draws changes.
    /// At rest it is drawn like any other content.
    ///
    /// The glass of a cached screen reads the wallpaper and the screen
    /// itself, as at rest, and moves with it. Sheets, menus and other popups
    /// that `f` opens are not cached: they are drawn live at their place at
    /// rest. Input reaches the screen where it is shown.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn f(ctx: &mut Context, area: Rect, t: f32) {
    /// // A page sliding in from the right.
    /// let offset = vec2(ctx.screen.width() * (1.0 - t), 0.0);
    /// ctx.cached_layer("page", offset, 1.0, |ctx| {
    ///     region(ctx, "page", area, |ui| ui.label("Settings"));
    /// });
    /// # }
    /// ```
    pub fn cached_layer<R>(
        &mut self,
        id: impl Hash,
        offset: Vec2,
        opacity: f32,
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        self.cached_layer_inner(id, offset, opacity, None, (1.0, 0.0), false, None, f)
    }

    /// [`Self::cached_layer`] whose glass reads `image` stretched over
    /// `rect` (in points) under it, in place of the window's background,
    /// while it moves. Use it for a screen that has a wallpaper of its own:
    /// while the window's wallpaper fades from one screen's to the next,
    /// each screen's glass reads its own, so neither is drawn again on every
    /// frame of the fade, only composited. Give the picture the screen shows
    /// at rest, so nothing changes when the move ends.
    pub fn cached_layer_over<R>(
        &mut self,
        id: impl Hash,
        offset: Vec2,
        opacity: f32,
        backdrop: (ImageId, Rect),
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        self.cached_layer_inner(id, offset, opacity, Some(backdrop), (1.0, 0.0), false, None, f)
    }

    /// A screen that stays where it is while another moves over it, cached
    /// like [`Self::cached_layer_over`] though it does not move: its glass
    /// reads `backdrop`, so a wallpaper fading behind it does not make its
    /// glass read again on every frame. It looks as at rest, except that its
    /// glass shows `backdrop` rather than what fades under it.
    pub fn held_layer_over<R>(
        &mut self,
        id: impl Hash,
        backdrop: (ImageId, Rect),
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        self.cached_layer_inner(id, Vec2::ZERO, 1.0, Some(backdrop), (1.0, 0.0), true, None, f)
    }

    /// A cached layer that stays where it is, held as one picture while
    /// something over it moves, such as a page under a menu as it opens. Its
    /// glass keeps how it has adapted to what is behind it: measured in the
    /// picture, it read the picture's empty ground and turned dark.
    pub fn still_layer<R>(&mut self, id: impl Hash, f: impl FnOnce(&mut Context) -> R) -> R {
        self.still += 1;
        let out = self.cached_layer_inner(id, Vec2::ZERO, 1.0, None, (1.0, 0.0), true, None, f);
        self.still -= 1;
        out
    }

    /// A cached layer pouring into `to` (points): `k` is 0 at rest and 1
    /// once it has gone. The screen narrows toward the rectangle and slides
    /// into it, from whichever side it lies. Taps are not mapped meanwhile.
    pub fn cached_layer_genie<R>(&mut self, id: impl Hash, to: Rect, k: f32, f: impl FnOnce(&mut Context) -> R) -> R {
        self.genie_inner(id, to, k, None, f)
    }

    /// [`Self::cached_layer_genie`] whose glass reads `backdrop` under it, as
    /// [`Self::cached_layer_over`] does: a wallpaper fading behind the screen
    /// as it pours does not make it draw again.
    pub fn cached_layer_genie_over<R>(
        &mut self,
        id: impl Hash,
        to: Rect,
        k: f32,
        backdrop: (ImageId, Rect),
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        self.genie_inner(id, to, k, Some(backdrop), f)
    }

    fn genie_inner<R>(
        &mut self,
        id: impl Hash,
        to: Rect,
        k: f32,
        backdrop: Option<(ImageId, Rect)>,
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        // A layer from the very first frame, even at rest: drawn directly, what
        // it uncovers would lie over it for that frame.
        let k = k.clamp(0.0, 1.0);
        let ppp = self.pixels_per_point;
        let px = |r: Rect| [r.min.x * ppp, r.min.y * ppp, r.max.x * ppp, r.max.y * ppp];
        let (page, to) = (px(self.screen), px(to));
        // Just off rest, so that it gets a texture of its own.
        self.cached_layer_inner(id, Vec2::ZERO, 1.0, backdrop, (0.998, 0.0), false, None, |ctx| {
            if let Some(g) = ctx.paint.groups.last_mut() {
                g.genie = Some((page, to, k));
            }
            f(ctx)
        })
    }

    /// A cached layer drawn smaller: `scale` (1 = at rest) about `origin`
    /// (points, in the layer's own coordinates), its corners rounded to
    /// `radius` points while it is smaller. `offset` and `opacity` as in
    /// [`Self::cached_layer`]. For a page that zooms out of a spot as it
    /// opens. Taps are not mapped while it is scaled.
    pub fn cached_layer_scaled<R>(
        &mut self,
        id: impl Hash,
        scale: f32,
        origin: Vec2,
        radius: f32,
        opacity: f32,
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        let k = scale.clamp(0.01, 1.0);
        let offset = origin * (1.0 - k);
        self.cached_layer_inner(id, offset, opacity, None, (k, radius), false, None, f)
    }

    /// [`Self::cached_layer_scaled`] whose glass reads `backdrop` under it,
    /// as [`Self::cached_layer_over`] does: give the picture the screen shows
    /// at rest, and a wallpaper fading behind it while it grows costs nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn cached_layer_scaled_over<R>(
        &mut self,
        id: impl Hash,
        scale: f32,
        origin: Vec2,
        radius: f32,
        opacity: f32,
        backdrop: (ImageId, Rect),
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        let k = scale.clamp(0.01, 1.0);
        let offset = origin * (1.0 - k);
        self.cached_layer_inner(id, offset, opacity, Some(backdrop), (k, radius), false, None, f)
    }

    /// A cached layer of which only `part` (points, at rest) is shown,
    /// scaled and moved so that it fills `to`: its scale is `to`'s width over
    /// `part`'s, and `part`'s top left lands on `to`'s. Give the two the same
    /// shape. Its corners are rounded to `radius` points. It stays a cached
    /// layer while it is drawn this way, even where `part` and `to` are both
    /// the whole screen, so nothing changes when it starts or stops moving.
    /// For a page that shrinks into a card shorter than the screen, as a
    /// browser's tab does into its tab overview. Taps are not mapped.
    #[allow(clippy::too_many_arguments)]
    pub fn cached_layer_framed<R>(
        &mut self,
        id: impl Hash,
        part: Rect,
        to: Rect,
        radius: f32,
        opacity: f32,
        backdrop: Option<(ImageId, Rect)>,
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        let k = (to.width() / part.width().max(1.0)).clamp(0.01, 1.0);
        let offset = to.min - part.min * k;
        // Just off rest, so that it always has a texture of its own.
        let k = k.min(0.9999);
        self.cached_layer_inner(id, offset, opacity, backdrop, (k, radius), false, Some(part), f)
    }

    /// [`Self::cached_layer_framed`] with `backdrop` drawn under the page
    /// too, moved, cut and rounded with it: for a page seen away from the
    /// window's background while it grows out of a card or shrinks into it,
    /// whose ground showed what was behind it instead.
    #[allow(clippy::too_many_arguments)]
    pub fn cached_layer_framed_on<R>(
        &mut self,
        id: impl Hash,
        part: Rect,
        to: Rect,
        radius: f32,
        opacity: f32,
        backdrop: (ImageId, Rect),
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        self.ground_next = true;
        let out = self.cached_layer_framed(id, part, to, radius, opacity, Some(backdrop), f);
        self.ground_next = false;
        out
    }

    /// Runs `f`, whose first cached layer with a backdrop
    /// ([`Self::cached_layer_genie_over`] and the like) carries that backdrop
    /// as its own ground, under all it holds, and lies over the rest: a page
    /// that grows out of a card or pours into one, seen away from the
    /// window's background.
    pub fn grounded<R>(&mut self, f: impl FnOnce(&mut Context) -> R) -> R {
        self.ground_next = true;
        let out = f(self);
        self.ground_next = false;
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn cached_layer_inner<R>(
        &mut self,
        id: impl Hash,
        offset: Vec2,
        opacity: f32,
        backdrop: Option<(ImageId, Rect)>,
        scaled: (f32, f32),
        hold: bool,
        crop: Option<Rect>,
        f: impl FnOnce(&mut Context) -> R,
    ) -> R {
        let (outer_offset, outer_opacity) =
            self.cache_stack.last().map_or((Vec2::ZERO, 1.0), |&(_, o, a)| (o, a));
        let moving =
            hold || crop.is_some() || offset.x.abs() > 1e-3 || offset.y.abs() > 1e-3 || opacity < 0.999 || scaled.0 < 0.999;
        if !moving || self.hidden > 0 || self.paint.groups.len() >= 64 {
            return f(self);
        }
        let total = outer_offset + offset;
        let alpha = outer_opacity * opacity.clamp(0.0, 1.0);
        let index = self.paint.groups.len() as u16;
        let ppp = self.pixels_per_point;
        self.paint.groups.push(crate::paint::CacheGroup {
            id: Id::new(("cached layer", Id::new(id).0)).0,
            still: self.still > 0,
            ground: std::mem::take(&mut self.ground_next),
            offset: [total.x * ppp, total.y * ppp],
            opacity: alpha,
            scale: scaled.0,
            radius: scaled.1 * ppp,
            genie: None,
            crop: crop.map(|r| [r.min.x * ppp, r.min.y * ppp, r.max.x * ppp, r.max.y * ppp]),
            under: backdrop
                .map(|(image, r)| (image, [r.min.x * ppp, r.min.y * ppp, r.max.x * ppp, r.max.y * ppp])),
        });
        self.cache_stack.push((index, total, alpha));
        // The screen is laid out at rest: the pointer moves the other way.
        let (pointer, origin) = (self.input.pointer, self.input.press_origin);
        self.input.pointer = pointer.map(|p| p - offset);
        self.input.press_origin = origin - offset;
        let out = f(self);
        self.input.pointer = pointer;
        self.input.press_origin = origin;
        self.cache_stack.pop();
        out
    }

    /// How far the cached layer that `layer` was drawn in moves it this
    /// frame, in points.
    fn layer_offset(&self, layer: usize) -> Vec2 {
        match self.layers.get(layer).and_then(|l| l.group) {
            Some((g, f)) if f == self.frame => self
                .paint
                .groups
                .get(g as usize)
                .map_or(Vec2::ZERO, |c| vec2(c.offset[0], c.offset[1]) / self.pixels_per_point),
            _ => Vec2::ZERO,
        }
    }

    /// Returns a painter for `layer` that clips to `clip`.
    pub fn painter(&mut self, layer: usize, clip: Rect) -> Painter<'_> {
        self.paint.ensure_layer(layer);
        Painter {
            paint: &mut self.paint,
            text: &mut self.text,
            layer,
            clip,
            mask: 0,
            opacity: 1.0,
            hidden: self.hidden > 0,
            warm: self.hidden > 0 && self.warm_text,
        }
    }

    /// Returns a painter for the whole window, behind all widgets.
    pub fn background(&mut self) -> Painter<'_> {
        let l = self.layer(Id::new("background"), Order::Background);
        // The scene texture is padded; cover that too.
        let r = self.screen.expand(64.0);
        self.painter(l, r)
    }

    // ----- input -----

    /// Registers `rect` on `layer` for input and returns what happened to it.
    /// Parts outside `clip` do not react. Only the topmost widget under the
    /// pointer is hovered.
    ///
    /// On a touch screen a widget that is clicked or pressed and is smaller
    /// than [`MIN_TOUCH_TARGET`] reacts to a finger a little beyond its
    /// edges, as far as that size around its center, and never beyond `clip`.
    /// Where such areas overlap, the widget nearest to the finger wins, and a
    /// widget the finger is really on, above it or later in the same layer,
    /// still comes first. [`Response::rect`] stays the rectangle given.
    pub fn interact(&mut self, id: Id, rect: Rect, clip: Rect, layer: usize, sense: Sense) -> Response {
        let grow = matches!(sense, Sense::Click | Sense::Press);
        self.interact_with(id, rect, clip, layer, sense, grow)
    }

    /// Like [`Self::interact`], and a dragged widget grows to
    /// [`MIN_TOUCH_TARGET`] on a touch screen too, such as a switch that is
    /// tapped and slid. Not for thin handles, such as a scroll bar, which
    /// would take the presses of what is beside them.
    pub fn interact_touch(&mut self, id: Id, rect: Rect, clip: Rect, layer: usize, sense: Sense) -> Response {
        self.interact_with(id, rect, clip, layer, sense, sense != Sense::Hover)
    }

    fn interact_with(
        &mut self,
        id: Id,
        rect: Rect,
        clip: Rect,
        layer: usize,
        sense: Sense,
        grow: bool,
    ) -> Response {
        // On a touch screen what reacts to a press waits for the release: the
        // finger may still turn out to scroll.
        let sense = if self.input.touch && sense == Sense::Press { Sense::Click } else { sense };
        if self.hidden > 0 {
            return Response::idle(id, rect, None);
        }
        if self.reveal.is_some_and(|(wanted, _)| wanted == id) {
            self.reveal_rect = Some(rect);
        }
        let visible = rect.intersect(clip);
        if visible.is_positive() {
            let offset = self.layer_offset(layer);
            let size = rect.size();
            let reach = if grow
                && self.input.touch
                && (size.x < MIN_TOUCH_TARGET || size.y < MIN_TOUCH_TARGET)
            {
                Rect::from_center_size(rect.center(), size.max(Vec2::splat(MIN_TOUCH_TARGET))).intersect(clip)
            } else {
                visible
            };
            self.hits.push(Hit {
                id,
                rect: reach.translate(offset),
                real: visible.translate(offset),
                layer,
                sense,
                scroll: 0,
                sideways: false,
                pinch: false,
            });
        }
        let hovered = self.hovered == Some(id) && (self.active.is_none() || self.active == Some(id));
        let held = self.active == Some(id) && (self.input.down || self.input.released);
        let focused = self.focus == Some(id);
        let key_click = (focused
            && self.focus_by_key
            && matches!(sense, Sense::Click | Sense::Press)
            && (self.input.key(Key::Enter) || self.input.key(Key::Space)))
            || (sense != Sense::Hover && self.access_requested(id, &Action::Click));
        let pointer_click = match sense {
            // A claimed press is a drag now, not a click.
            _ if self.claimed == Some(id) => false,
            Sense::Hover => false,
            Sense::Press => held && self.input.pressed,
            Sense::Click | Sense::Drag => held && self.input.released && hovered,
        };
        // The app reacts to a click after this frame has laid out what it
        // showed before, so the next frame has to follow without waiting for
        // more input.
        if (pointer_click || key_click || (held && self.input.released)) && self.hidden == 0 {
            self.repaint = true;
        }
        Response {
            id,
            rect,
            hovered,
            held: held && self.input.down,
            pressed: held && self.input.pressed,
            released: held && self.input.released,
            clicked: pointer_click || key_click,
            long_pressed: false,
            double_clicked: held && self.input.pressed && self.input.double_clicked,
            secondary_clicked: hovered && self.input.secondary_clicked,
            focused,
            changed: false,
            delta: if held { self.input.delta } else { Vec2::ZERO },
            pointer: self.input.pointer,
        }
    }

    /// Sets the insets of the safe area: left, top, right and bottom in
    /// points, then the height of the soft keyboard. The window host sets
    /// them; tests and renders of a phone layout set them by hand.
    pub fn set_insets(&mut self, insets: [f32; 5]) {
        self.insets = insets;
    }

    /// The part of the safe area the soft keyboard leaves free. Place what
    /// must stay in view while typing here, such as menus, dialogs and
    /// sheets. The same as [`Self::safe_area`] while the keyboard is hidden.
    pub fn usable_area(&self) -> Rect {
        let a = self.safe_area;
        // A little room above the keyboard: its toolbar and suggestion row
        // are not always in the height the system reports.
        let gap = if self.keyboard_height > 1.0 { 6.0 } else { 0.0 };
        let bottom = a.max.y.min(self.screen.max.y - self.keyboard_height - gap).max(a.min.y);
        Rect { min: a.min, max: vec2(a.max.x, bottom) }
    }

    /// Returns `true` while a finger scrolls something.
    pub(crate) fn finger_scrolling(&self) -> bool {
        self.pan.as_ref().is_some_and(|p| p.axis.is_some())
    }

    /// Lets `id` take keyboard focus with Tab. Call it every frame the widget is
    /// visible.
    pub fn focusable(&mut self, id: Id) {
        if self.hidden > 0 {
            return;
        }
        self.focus_list.push(id);
        if self.access.on
            && let Some(n) = self.access.nodes.iter_mut().rev().find(|n| n.id == id)
        {
            n.focusable = true;
        }
        if self.focus == Some(id) {
            self.focus_seen = true;
        }
    }
    /// Gives keyboard focus to `id`, or takes it away with `None`.
    pub fn set_focus(&mut self, id: Option<Id>) {
        self.focus = id;
        self.focus_seen = true;
    }
    /// Returns `true` if `id` has focus from the keyboard, which is when the focus
    /// ring shows.
    pub fn shows_focus(&self, id: Id) -> bool {
        self.focus == Some(id) && self.focus_by_key
    }
    fn move_focus(&mut self, dir: i32) {
        if self.focus_list.is_empty() {
            return;
        }
        let n = self.focus_list.len() as i32;
        let at = self.focus.and_then(|f| self.focus_list.iter().position(|x| *x == f));
        let next = match at {
            Some(i) => (i as i32 + dir).rem_euclid(n),
            None if dir > 0 => 0,
            None => n - 1,
        };
        self.focus = Some(self.focus_list[next as usize]);
        self.focus_by_key = true;
        self.reveal = self.focus.map(|id| (id, 3));
    }

    /// Registers a scroll area and returns the wheel movement it receives, on
    /// both axes. `rect` is taken as given, without a clip. Inside a clipped
    /// region use [`Ui::scroll_wheel`](crate::Ui::scroll_wheel), which cuts
    /// it to the clip.
    pub fn scroll_area(&mut self, id: Id, rect: Rect, layer: usize) -> Vec2 {
        self.scroll_area_axes(id, rect, layer, true, true)
    }

    /// Registers a scroll area that scrolls on the given axes and returns the
    /// wheel movement it receives. Movement on the other axis goes to the scroll
    /// area around it, so a horizontal row inside a page leaves vertical scrolling
    /// to the page.
    pub fn scroll_area_axes(&mut self, id: Id, rect: Rect, layer: usize, x: bool, y: bool) -> Vec2 {
        if self.hidden > 0 || !rect.is_positive() {
            return Vec2::ZERO;
        }
        let scroll = x as u8 | (y as u8) << 1;
        let shown = rect.translate(self.layer_offset(layer));
        self.hits.push(Hit {
            id,
            rect: shown,
            real: shown,
            layer,
            sense: Sense::Hover,
            scroll,
            sideways: false,
            pinch: false,
        });
        let s = self.input.scroll;
        vec2(
            if x && self.scroll_target[0] == Some(id) { s.x } else { 0.0 },
            if y && self.scroll_target[1] == Some(id) { s.y } else { 0.0 },
        )
    }

    /// The visible part of the sideways scroll area that has been laid out
    /// around height `y` on `layer` this frame, innermost first. Content
    /// that must not grow past the edge of such a row reads it here: the
    /// clip of the content also covers the room around the area, which is
    /// faded or empty.
    pub fn scroll_view_x(&self, layer: usize, y: f32) -> Option<Rect> {
        let shown = self.hits.iter().rev().find(|h| {
            h.layer == layer && h.scroll & 1 != 0 && h.rect.min.y <= y && y < h.rect.max.y
        })?;
        Some(shown.rect.translate(-self.layer_offset(layer)))
    }

    /// Follows a finger that may scroll: once it moves past the slop over a
    /// scroll area, the press is taken from the widget under it and the
    /// movement scrolls the area. Lifted while moving, it throws the area.
    fn update_pan(&mut self) {
        if !self.input.touch {
            self.pan = None;
            return;
        }
        self.caught = [None; 2];
        if self.pan.as_ref().is_some_and(|p| p.ended) {
            self.pan = None;
        }
        if self.input.pressed {
            let dragged =
                self.active.and_then(|a| self.prev_hits.iter().find(|h| h.id == a && h.sense == Sense::Drag));
            let sideways = dragged.is_some_and(|h| h.sideways);
            let blocked = dragged.is_some() && !sideways;
            // A finger that stops a thrown area does not press what is below.
            if self.gliding.is_some_and(|g| self.scroll_target.contains(&Some(g))) {
                self.active = None;
            }
            self.caught = self.scroll_target;
            self.fling = None;
            self.pan = Some(Pan {
                areas: self.scroll_target,
                blocked,
                sideways,
                axis: None,
                delta: 0.0,
                samples: Vec::new(),
                ended: false,
                last: self.input.press_origin,
            });
        }
        self.gliding = None;
        let Some(pan) = &mut self.pan else { return };
        let p = self.input.pointer.unwrap_or(pan.last);
        pan.last = p;
        if pan.axis.is_none() && !pan.blocked && (self.input.down || self.input.released) {
            let d = p - self.input.press_origin;
            if d.length() > TOUCH_SLOP {
                let a = if d.x.abs() > d.y.abs() { 0 } else { 1 };
                // A slider keeps a sideways finger, even in a row that
                // scrolls sideways; up or down, the page scrolls.
                if pan.areas[a].is_some() && !(pan.sideways && a == 0) {
                    pan.axis = Some(a);
                    // The press becomes a scroll.
                    self.active = None;
                } else {
                    pan.blocked = true;
                }
            }
        }
        pan.delta = 0.0;
        let Some(a) = pan.axis else {
            if !self.input.down {
                self.pan = None;
            }
            return;
        };
        let along = |v: Vec2| if a == 0 { v.x } else { v.y };
        pan.delta = along(self.input.delta);
        self.hovered = None;
        let now = self.time;
        pan.samples.retain(|(t, _)| now - t < 0.1);
        pan.samples.push((now, along(p)));
        self.repaint = true;
        if !self.input.down {
            // Speed over the last tenth of a second. A finger that stopped
            // before it was lifted throws nothing.
            let (t0, p0) = pan.samples[0];
            let (t1, p1) = pan.samples[pan.samples.len() - 1];
            let speed = if t1 - t0 > 0.005 { (p1 - p0) / (t1 - t0) as f32 } else { 0.0 };
            if let Some(id) = pan.areas[a] {
                self.fling = Some((id, a, speed.clamp(-8000.0, 8000.0)));
            }
            // This frame's movement is still delivered.
            pan.ended = true;
        }
    }

    /// The axis and movement of a finger scrolling the area `id` this frame.
    pub(crate) fn touch_pan(&self, id: Id) -> Option<(usize, f32)> {
        let p = self.pan.as_ref()?;
        let a = p.axis?;
        (p.areas[a] == Some(id)).then_some((a, p.delta))
    }

    /// The axis and the speed in points per second of a throw of the area
    /// `id`, once.
    pub(crate) fn take_fling(&mut self, id: Id) -> Option<(usize, f32)> {
        match self.fling {
            Some((f, a, v)) if f == id => {
                self.fling = None;
                Some((a, v))
            }
            _ => None,
        }
    }

    /// A finger went down on the area `id` this frame, which stops a throw.
    pub(crate) fn touch_caught(&self, id: Id) -> bool {
        self.caught.contains(&Some(id))
    }

    /// The area `id` is still moving from a throw.
    pub(crate) fn note_gliding(&mut self, id: Id) {
        self.gliding = Some(id);
    }

    /// Marks the widget `id`, which drags itself, as one that drags only
    /// sideways, such as a slider. On a touch screen a finger that sets off up
    /// or down over it scrolls the area around it instead, as on Android, and
    /// the widget lets go. Call it after interacting, every frame.
    pub fn drags_sideways(&mut self, id: Id) {
        if let Some(h) = self.hits.iter_mut().rev().find(|h| h.id == id) {
            h.sideways = true;
        }
    }

    /// Returns `true` while `id` is being pressed or dragged.
    pub fn is_active(&self, id: Id) -> bool {
        self.active == Some(id)
    }
    /// Makes `id` the target of the current press or drag.
    pub fn grab(&mut self, id: Id) {
        self.active = Some(id);
    }
    /// Returns `true` while any widget is being pressed or dragged.
    pub fn any_active(&self) -> bool {
        self.active.is_some()
    }

    // ----- glass -----

    /// Returns how the glass element `id` should look over what is behind it.
    /// With `adaptive` set, small elements switch between light and dark with the
    /// backdrop. Large surfaces keep the theme appearance.
    #[track_caller]
    pub fn backdrop(&mut self, id: Id, adaptive: bool) -> Backdrop {
        let apple = self.theme.experimental_glass;
        self.backdrop_in(id, adaptive, apple)
    }

    /// [`Self::backdrop`], with Apple's switching levels when `apple` is set.
    #[track_caller]
    fn backdrop_in(&mut self, id: Id, adaptive: bool, apple: bool) -> Backdrop {
        let dark_theme = self.theme.dark;
        let theme_adaptive = self.theme.adaptive;
        let f = self.frame;
        let dt = self.dt;
        let now = self.time;
        let a = self.adapt.entry(id.0).or_insert_with(|| Adapt {
            mean: if dark_theme { 0.1 } else { 0.9 },
            is_dark: dark_theme,
            ..Default::default()
        });
        a.used = f;
        a.used_time = now;
        if !adaptive || !theme_adaptive {
            a.is_dark = dark_theme;
        } else if a.known {
            // Hysteresis keeps the style stable over mid tones. Dark appearance
            // only gives way to really bright content and the other way round.
            let (to_dark, to_light) = match (dark_theme, apple) {
                // Apple's small glass, measured: in the light appearance it is
                // dark up to a backdrop of 48/255 and light from 64/255; in the
                // dark appearance dark up to 224/255 (0.878) and light over
                // pure yellow (0.886) and white.
                (false, true) => (0.20, 0.24),
                (true, true) => (0.86, 0.882),
                (true, false) => (0.62, 0.78),
                (false, false) => (0.30, 0.44),
            };
            if a.is_dark && a.mean > to_light {
                a.is_dark = false;
            } else if !a.is_dark && a.mean < to_dark {
                a.is_dark = true;
            }
        }
        let mut moving = a.dark.step(a.is_dark as u32 as f32, Tuning::new(0.32, 1.0), dt);
        moving |= a.boost.step((a.dev * 4.0).min(1.0), Tuning::new(0.4, 1.0), dt);
        let out =
            Backdrop { darkness: a.dark.value.clamp(0.0, 1.0), shadow_boost: a.boost.value.clamp(0.0, 1.0) };
        if moving {
            self.note_repaint();
            self.repaint = true;
            self.adapting = self.adapting.saturating_add(1);
        }
        out
    }

    /// Feed measurements from the renderer. Returns true when a redraw would
    /// look different.
    pub(crate) fn apply_stats(&mut self, stats: &[(u64, f32, f32)]) -> bool {
        let mut changed = false;
        self.measured.0 = self.measured.0.saturating_add(stats.len() as u32);
        for &(k, mean, dev) in stats {
            if let Some(a) = self.adapt.get_mut(&k) {
                if !a.known {
                    changed = true;
                    a.known = true;
                    // First measurement: adopt without a visible transition,
                    // the tint and the shadow over busy content alike. The
                    // shadow fading in a moment after a screen appears read
                    // as edges darkening late.
                    if a.frame_young(self.frame) {
                        if self.theme.adaptive {
                            a.dark = Spring::default();
                        }
                        a.boost = Spring::default();
                    }
                    a.mean = mean;
                    a.dev = dev;
                    continue;
                }
                if self.frame < self.stats_hold {
                    changed = true;
                    continue;
                }
                // A change too small to see is kept out. Glass next to glass
                // reads its neighbour's shadow: following every hair of
                // change, each moved the other's shadow in turn and the pair
                // was drawn and measured again frame after frame.
                if (a.mean - mean).abs() > 0.012 {
                    a.mean = mean;
                    changed = true;
                    self.measured.1 = self.measured.1.saturating_add(1);
                }
                if (a.dev - dev).abs() > 0.02 {
                    a.dev = dev;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Adapts `glass` to what is behind it and has the backdrop measured for the
    /// next frame. Call it before painting glass you build yourself.
    #[track_caller]
    pub fn prepare_glass(&mut self, id: Id, glass: &mut Glass, adaptive: bool) -> Backdrop {
        // Apple's large glass keeps the appearance whatever is behind it.
        // Glass that stays classic under experimental glass adapts as classic.
        let apple = self.theme.experimental_glass
            && !glass.classic
            && glass.material.style_response >= 0.5
            && !crate::paint::coloured(glass);
        let large = apple
            && glass.shapes.iter().map(|s| s.rect.width().min(s.rect.height())).fold(f32::MAX, f32::min)
                >= crate::material::AppleGlass::LARGE;
        let a = self.backdrop_in(id, adaptive && !large, apple);
        glass.darkness = a.darkness;
        glass.shadow_boost = a.shadow_boost;
        glass.stat_key = Some(id.0);
        a
    }

    // ----- accessibility -----

    /// Turns collecting the accessibility tree on or off. The window host turns it
    /// on when a screen reader asks for the tree.
    pub fn set_accessibility(&mut self, on: bool) {
        self.access.on = on;
        self.repaint = true;
    }
    /// Returns `true` while the accessibility tree is collected.
    pub fn accessibility(&self) -> bool {
        self.access.on
    }

    /// Describes an element for screen readers. Returns `None` while none is
    /// listening, so building labels costs nothing then.
    /// [`Ui::access`](crate::Ui::access) fills in the layer for you.
    pub fn access_node(&mut self, id: Id, role: Role, rect: Rect, layer: usize) -> Option<&mut Node> {
        if !self.access.on || self.hidden > 0 {
            return None;
        }
        let mut n = Node::new(id, role, rect);
        n.layer = layer;
        n.focusable = self.focus_list.contains(&id);
        self.access.nodes.push(n);
        self.access.nodes.last_mut()
    }

    /// Labels the node `id` described this frame, for widgets without text of
    /// their own, such as sliders.
    pub fn access_label(&mut self, id: Id, label: impl Into<String>) {
        if let Some(n) = self.access.nodes.iter_mut().rev().find(|n| n.id == id) {
            n.label = label.into();
        }
    }

    /// Labels every node described since `from` (an index into
    /// [`Self::access_nodes`]) that has no label yet. Settings rows use it to name
    /// the switch or slider at their end.
    pub fn access_label_since(&mut self, from: usize, label: &str) {
        for n in self.access.nodes.iter_mut().skip(from) {
            if n.label.is_empty() && n.role != Role::Label {
                n.label = label.to_string();
            }
        }
    }

    /// Returns the nodes described so far this frame.
    pub fn access_nodes(&self) -> &[Node] {
        &self.access.nodes
    }

    /// Returns `true` if a screen reader asked for `action` on `id` this frame.
    pub fn access_requested(&self, id: Id, action: &Action) -> bool {
        self.access.requests.iter().any(|(i, x)| *i == id && x == action)
    }

    /// Returns the text a screen reader wants to put into the field `id`.
    pub fn take_access_text(&mut self, id: Id) -> Option<String> {
        let i =
            self.access.requests.iter().position(|(i, a)| *i == id && matches!(a, Action::SetValue(_)))?;
        match self.access.requests.remove(i).1 {
            Action::SetValue(s) => Some(s),
            _ => None,
        }
    }

    /// Returns the value a screen reader wants to give the slider or stepper `id`.
    pub fn take_access_number(&mut self, id: Id) -> Option<f64> {
        let i =
            self.access.requests.iter().position(|(i, a)| *i == id && matches!(a, Action::SetNumber(_)))?;
        match self.access.requests.remove(i).1 {
            Action::SetNumber(v) => Some(v),
            _ => None,
        }
    }

    fn access_request(&mut self, id: Id, a: Action) {
        self.repaint = true;
        match &a {
            Action::Focus => {
                self.focus = Some(id);
                self.focus_by_key = true;
                self.reveal = Some((id, 3));
            }
            Action::Blur => {
                if self.focus == Some(id) {
                    self.focus = None;
                }
            }
            // Steps arrive as arrow keys, which every adjustable widget handles.
            Action::Increment | Action::Decrement => {
                self.focus = Some(id);
                self.focus_by_key = true;
                let k = if a == Action::Increment { Key::Right } else { Key::Left };
                self.input.keys.push((k, Default::default()));
            }
            Action::ReplaceSelection(t) => {
                self.focus = Some(id);
                self.input.text.push_str(t);
            }
            Action::Click | Action::SetValue(_) | Action::SetNumber(_) => {}
        }
        self.access.requests.push((id, a));
    }

    /// Returns the full accessibility tree of the last frame for AccessKit.
    pub fn access_update(&self, title: &str) -> accesskit::TreeUpdate {
        let layers: Vec<LayerInfo> = self
            .drawn
            .iter()
            .map(|&i| LayerInfo { index: i, id: self.layers[i].id, order: self.layers[i].order })
            .collect();
        crate::accessibility::tree(
            &self.access.nodes,
            &layers,
            self.focus,
            self.pixels_per_point,
            self.screen,
            title,
        )
    }

    // ----- morphing between views -----

    /// Moves an element from the view that showed it before to the view that
    /// shows it now, such as a cover that grows from a grid into a detail
    /// page.
    ///
    /// Call it every frame the element is drawn, with the same `key` from
    /// every view, the `view` that draws it, and where that view puts it.
    /// Draw the element at the returned rectangle. While the view stays the
    /// same, the result is `rect`. When the view changes, it travels from the
    /// old place to `rect` on a spring. An element that was not drawn for 20
    /// seconds starts over where it is.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn f(ui: &mut Ui, image: ImageId, open: bool) {
    /// let key = Id::new(("cover", 7));
    /// let (view, place) = if open {
    ///     (Id::new("detail"), rect(40.0, 40.0, 320.0, 320.0))
    /// } else {
    ///     (Id::new("grid"), ui.allocate(vec2(120.0, 120.0)))
    /// };
    /// let shown = ui.ctx.morph(key, view, place);
    /// ui.painter().image(shown, 14.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
    /// # }
    /// ```
    pub fn morph(&mut self, key: Id, view: Id, rect: Rect) -> Rect {
        let frame = self.frame;
        let fresh = Morph { view, shape: SpringRect::new(rect), target: rect, moving: false, seen: frame };
        let mut morph = match self.morphs.get(&key) {
            Some(m) if frame - m.seen < 1200 => *m,
            _ => fresh,
        };
        if morph.view != view {
            morph.view = view;
            morph.moving = true;
        } else if morph.moving {
            // The view moved its place while the element travels to it, as
            // when the page scrolls. Carry the element along, so it does not
            // trail behind or drift once it seems to have arrived.
            let carried = rect.center() - morph.target.center();
            morph.shape.center.x.value += carried.x;
            morph.shape.center.y.value += carried.y;
        }
        morph.target = rect;
        let shown = if morph.moving {
            let center = self.tuning(Tuning::new(0.38, 0.86));
            let size = self.tuning(Tuning::new(0.38, 0.94));
            let springing = morph.shape.step(rect, center, size, self.dt);
            // Done once it is a fraction of a point away and nearly still,
            // rather than when the spring has died out completely.
            let s = &morph.shape;
            let off = (s.rect().min - rect.min).abs().max((s.rect().max - rect.max).abs());
            let speed = s.center.velocity().abs().max(s.size.velocity().abs());
            morph.moving = springing && (off.x.max(off.y) > 0.25 || speed.x.max(speed.y) > 8.0);
            self.repaint = true;
            if morph.moving { morph.shape.rect() } else { rect }
        } else {
            morph.shape = SpringRect::new(rect);
            rect
        };
        morph.seen = frame;
        self.morphs.insert(key, morph);
        shown
    }

    /// Returns `true` while the element `key` travels between views.
    pub fn is_morphing(&self, key: Id) -> bool {
        self.morphs.get(&key).is_some_and(|m| m.moving)
    }

    // ----- drag and drop -----

    /// Picks up `payload`. [`Ui::drag_source`](crate::Ui::drag_source) calls it
    /// for you.
    pub fn start_drag(&mut self, source: Id, payload: Box<dyn Any>, grab: Vec2, size: Vec2) {
        self.drag = Some(Drag { source, payload, grab, size });
        self.haptic(crate::haptics::Feel::Press);
        self.active = Some(source);
        self.repaint = true;
    }
    /// Returns the id of the widget being dragged.
    pub fn dragged_id(&self) -> Option<Id> {
        self.drag.as_ref().map(|d| d.source)
    }
    /// Returns the payload being dragged, if it has type `P`.
    pub fn dragged<P: Clone + 'static>(&self) -> Option<P> {
        self.drag.as_ref()?.payload.downcast_ref::<P>().cloned()
    }
    /// Returns where the dragged item is drawn: at the pointer, keeping the
    /// offset where it was grabbed.
    pub fn drag_rect(&self) -> Option<Rect> {
        let d = self.drag.as_ref()?;
        let p = self.input.pointer?;
        Some(Rect::from_min_size(p - d.grab, d.size))
    }
    /// Returns `true` while a payload of type `P` is dragged over `rect`.
    pub fn drag_over<P: 'static>(&self, rect: Rect) -> bool {
        self.hidden == 0
            && self.drag.as_ref().is_some_and(|d| d.payload.is::<P>())
            && self.input.pointer.is_some_and(|p| rect.contains(p))
    }
    /// Returns the payload when it is released over `rect`. Only the first caller
    /// gets it.
    pub fn take_drop<P: 'static>(&mut self, rect: Rect) -> Option<P> {
        if !self.input.released || !self.drag_over::<P>(rect) {
            return None;
        }
        let d = self.drag.take()?;
        self.repaint = true;
        let dropped = d.payload.downcast::<P>().ok().map(|b| *b);
        if dropped.is_some() {
            self.haptic(crate::haptics::Feel::Confirm);
        }
        dropped
    }

    // ----- misc -----

    /// Adds an image of `width` by `height` pixels in RGBA order, 8 bits per
    /// channel, and returns its id. Draw it with [`Ui::image`](crate::Ui::image)
    /// or [`Painter::image`](crate::Painter::image).
    pub fn add_image(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> ImageId {
        let id = ImageId(self.next_image);
        self.next_image += 1;
        self.uploads.push(ImageUpload { id, w: width, h: height, rgba, mipmaps: true, update: false });
        id
    }

    /// Adds a dynamic image (e.g. a video frame) without generating CPU mipmaps.
    pub fn add_dynamic_image(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> ImageId {
        let id = ImageId(self.next_image);
        self.next_image += 1;
        self.uploads.push(ImageUpload { id, w: width, h: height, rgba, mipmaps: false, update: false });
        id
    }

    /// Updates an existing image in place on the GPU (or recreates it if dimensions changed).
    pub fn update_image(&mut self, id: ImageId, width: u32, height: u32, rgba: Vec<u8>) {
        if id.0 == 0 {
            return;
        }
        if let Some(pending) = self.uploads.iter_mut().find(|u| u.id == id) {
            pending.w = width;
            pending.h = height;
            let prev = std::mem::replace(&mut pending.rgba, rgba);
            if !pending.mipmaps || pending.update {
                self.recycle_uploaded_buffer(prev);
            }
            return;
        }
        self.uploads.push(ImageUpload { id, w: width, h: height, rgba, mipmaps: false, update: true });
    }

    /// Takes back a recycled RGBA buffer from a completed dynamic upload or update, if available.
    pub fn take_recycled_image_buffer(&mut self) -> Option<Vec<u8>> {
        self.recycled_image_buffers.pop()
    }

    pub(crate) fn recycle_uploaded_buffer(&mut self, rgba: Vec<u8>) {
        if self.recycled_image_buffers.len() < 4 && rgba.capacity() > 0 {
            self.recycled_image_buffers.push(rgba);
        }
    }

    /// Frees an image added with [`Self::add_image`]. Drawing it afterwards shows
    /// nothing.
    pub fn remove_image(&mut self, id: ImageId) {
        self.removed_images.push(id);
    }

    /// Hides the window. The app keeps running; [`Self::show_window`] brings
    /// it back.
    pub fn hide_window(&mut self) {
        self.host_commands.push(HostCommand::Hide);
    }
    /// Shows the window and brings it to the front.
    pub fn show_window(&mut self) {
        self.host_commands.push(HostCommand::Show);
    }

    /// Puts `text` on the clipboard.
    /// Shows the system's text magnifier over `at`, in points, while a
    /// selection is dragged, and puts it away on `None`. Android has one;
    /// elsewhere this does nothing.
    pub fn magnify(&mut self, at: Option<Vec2>) {
        let px = at.map(|p| ((p.x * self.pixels_per_point) as i32, (p.y * self.pixels_per_point) as i32));
        self.host_commands.push(HostCommand::Magnify(px));
    }

    pub fn copy_text(&mut self, text: impl Into<String>) {
        self.host_commands.push(HostCommand::Copy(text.into()));
    }

    /// Returns the size of `text` in one line at `size` points.
    pub fn measure(&mut self, text: &str, size: f32, weight: Weight) -> Vec2 {
        self.text.layout(text, &TextStyle::new(size).weight(weight)).size
    }

    /// Shows a short message at the top of the window for a few seconds.
    pub fn toast(&mut self, icon: Option<crate::icon::Icon>, text: impl Into<String>) {
        self.toasts.push(crate::widgets::toast::ToastState::new(icon, text.into()));
    }
    /// A toast with a button named `label`; a tap on it makes
    /// [`Context::toast_taken`] return `id` once.
    pub fn toast_with_action(&mut self, icon: Option<crate::icon::Icon>, text: impl Into<String>, label: &str, id: &str) {
        self.toasts.push(crate::widgets::toast::ToastState::new(icon, text.into()).with_action(label.to_string(), id.to_string()));
    }
    /// Whether the button of the toast made with `id` was tapped, once.
    pub fn toast_taken(&mut self, id: &str) -> bool {
        let n = self.toast_taken.len();
        self.toast_taken.retain(|x| x != id);
        self.toast_taken.len() != n
    }
    pub(crate) fn take_toasts(&mut self) -> Vec<crate::widgets::toast::ToastState> {
        std::mem::take(&mut self.toasts)
    }
    pub(crate) fn put_toasts(&mut self, t: Vec<crate::widgets::toast::ToastState>) {
        self.toasts = t;
    }

    /// Something over the page moves as a menu does (a context menu, a
    /// sheet): the page can be held as one picture meanwhile, as under a
    /// menu's morph (see [`Self::morph_near`]).
    pub fn hold_under(&mut self) {
        self.morph_seen = self.frame;
    }

    /// A menu is opening, open or folding, or its button is held, as of
    /// this frame or the last two: what is under it can be held as one
    /// picture meanwhile (see [`Self::cached_layer`]), so only the menu is
    /// drawn again as it moves.
    pub fn morph_near(&self) -> bool {
        self.morph_seen + 2 >= self.frame
    }

    /// Returns `true` if the popup `id` is open.
    pub fn popup_open(&self, id: Id) -> bool {
        self.open_popups.get(&id).copied().unwrap_or(false)
    }
    /// Opens or closes the popup `id`.
    pub fn set_popup(&mut self, id: Id, open: bool) {
        let was = self.popup_open(id);
        self.open_popups.insert(id, open);
        self.repaint = true;
        // A row chosen in the same frame plays its own feel first; the
        // throttle then drops this one.
        if open != was {
            self.haptic(if open { crate::haptics::Feel::Rise } else { crate::haptics::Feel::Fall });
        }
    }

    /// Plays a haptic feel, unless [`Theme::haptics`] is off. See
    /// [`crate::haptics`].
    pub fn haptic(&mut self, feel: crate::haptics::Feel) {
        if self.theme.haptics {
            self.host_commands.push(HostCommand::Haptic(feel));
        }
    }

    /// Plays `count` ticks `gap` milliseconds apart, rising in strength, for
    /// a fan of items spilling out (28 ms suits most).
    pub fn haptic_cascade(&mut self, count: u32, gap: u32) {
        if self.theme.haptics && count > 0 {
            self.host_commands.push(HostCommand::HapticCascade { count, gap });
        }
    }
    /// Opens the popup `id` if it is closed, and closes it if it is open.
    pub fn toggle_popup(&mut self, id: Id) {
        let o = !self.popup_open(id);
        self.set_popup(id, o);
    }

    /// Returns `true` if the pointer was pressed this frame outside `rect`.
    pub fn pressed_outside(&self, rect: Rect) -> bool {
        self.input.pressed && self.input.pointer.is_some_and(|p| !rect.contains(p))
    }

    /// Returns the pointer position, or `fallback` while the pointer is outside
    /// the window.
    pub fn pointer_or(&self, fallback: Vec2) -> Vec2 {
        self.input.pointer.unwrap_or(fallback)
    }
}

impl Adapt {
    fn frame_young(&self, frame: u64) -> bool {
        self.used + 4 >= frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::rect;

    fn frame(ctx: &mut Context, ev: &[Event], f: impl FnOnce(&mut Context)) {
        let t = ctx.time + 1.0 / 60.0;
        ctx.begin_frame(vec2(200.0, 200.0), 1.0, t, ev);
        f(ctx);
        ctx.end_frame();
    }

    #[test]
    fn topmost_layer_gets_the_click() {
        let mut c = Context::new();
        let (low, high) = (Id::new("low"), Id::new("high"));
        let mut got = (false, false);
        let mut run = |c: &mut Context, ev: &[Event]| {
            frame(c, ev, |c| {
                let a = c.layer(Id::new("a"), Order::Content);
                let b = c.layer(Id::new("b"), Order::Popup);
                let r = rect(0.0, 0.0, 100.0, 100.0);
                got.1 |= c.interact(high, r, r, b, Sense::Click).clicked;
                got.0 |= c.interact(low, r, r, a, Sense::Click).clicked;
            });
        };
        run(&mut c, &[Event::PointerMoved(vec2(10.0, 10.0))]);
        run(&mut c, &[Event::PointerDown]);
        run(&mut c, &[Event::PointerUp]);
        assert_eq!(got, (false, true));
    }

    #[test]
    fn tab_moves_focus_and_space_clicks() {
        let mut c = Context::new();
        let (a, b) = (Id::new("a"), Id::new("b"));
        let mut clicked = None;
        let mut run = |c: &mut Context, ev: &[Event]| {
            frame(c, ev, |c| {
                let l = c.layer(Id::new("l"), Order::Content);
                for id in [a, b] {
                    c.focusable(id);
                    if c.interact(id, rect(0.0, 0.0, 9.0, 9.0), Rect::EVERYTHING, l, Sense::Click).clicked {
                        clicked = Some(id);
                    }
                }
            });
        };
        run(&mut c, &[]);
        run(&mut c, &[Event::Key(Key::Tab)]);
        run(&mut c, &[Event::Key(Key::Tab)]);
        run(&mut c, &[Event::Key(Key::Space)]);
        assert_eq!(clicked, Some(b));
    }

    #[test]
    fn glass_flips_with_hysteresis() {
        let mut c = Context::new();
        let id = Id::new("g");
        let settle = |c: &mut Context, luma: f32| {
            let mut d = 0.0;
            for _ in 0..120 {
                c.apply_stats(&[(id.0, luma, 0.0)]);
                frame(c, &[], |c| d = c.backdrop(id, true).darkness);
            }
            d
        };
        assert_eq!(settle(&mut c, 0.9), 0.0);
        assert_eq!(settle(&mut c, 0.36), 0.0);
        assert_eq!(settle(&mut c, 0.1), 1.0);
        assert_eq!(settle(&mut c, 0.36), 1.0);
        assert_eq!(settle(&mut c, 0.6), 0.0);
    }

    #[test]
    fn morph_follows_its_view_and_travels_to_a_new_one() {
        let mut c = Context::new();
        let key = Id::new("cover");
        let (grid, detail) = (Id::new("grid"), Id::new("detail"));
        let small = rect(10.0, 10.0, 50.0, 50.0);
        let large = rect(100.0, 100.0, 200.0, 200.0);
        let mut shown = Rect::default();
        frame(&mut c, &[], |c| shown = c.morph(key, grid, small));
        assert_eq!(shown, small);
        // Same view, new place: follows at once, as when a list scrolls.
        let moved = small.translate(vec2(0.0, 30.0));
        frame(&mut c, &[], |c| shown = c.morph(key, grid, moved));
        assert_eq!(shown, moved);
        // Another view: travels there.
        frame(&mut c, &[], |c| shown = c.morph(key, detail, large));
        assert!(shown.width() < large.width() && shown.min.x < large.min.x, "{shown:?}");
        assert!(c.is_morphing(key));
        for _ in 0..120 {
            frame(&mut c, &[], |c| shown = c.morph(key, detail, large));
        }
        assert_eq!(shown, large);
        assert!(!c.is_morphing(key));
    }
}

/// `RUST_GLASS_REPAINT_LOG=1` prints where the first request for each next
/// frame came from, to find what keeps a window drawing.
fn repaint_log() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RUST_GLASS_REPAINT_LOG").is_some_and(|v| v != "0"))
}
