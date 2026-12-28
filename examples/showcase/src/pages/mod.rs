//! The pages of the showcase. Each module draws one page and owns its state.

mod buttons;
mod controls;
mod feedback;
mod lab;
mod lists;
mod menus;
mod motion;
mod player;
mod selection;
mod settings;
mod text;
mod waves;
mod windows;

use std::collections::HashMap;
use std::rc::Rc;

use rust_glass::accessibility::Role;
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;

use crate::Showcase;

/// A page of the showcase, in sidebar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Player,
    Buttons,
    Controls,
    Selection,
    Text,
    Menus,
    Feedback,
    Windows,
    Lists,
    Settings,
    Lab,
    Motion,
    Waves,
}

impl Page {
    pub const ALL: [Page; 13] = [
        Page::Player,
        Page::Buttons,
        Page::Controls,
        Page::Selection,
        Page::Text,
        Page::Menus,
        Page::Feedback,
        Page::Windows,
        Page::Lists,
        Page::Settings,
        Page::Lab,
        Page::Motion,
        Page::Waves,
    ];

    /// Icon and title of every page, for the sidebar.
    pub const NAVIGATION: [(Icon, &'static str); 13] = [
        (Icon::Music, "Player"),
        (Icon::Drop, "Buttons"),
        (Icon::Sliders, "Sliders & Switches"),
        (Icon::Layers, "Segments & Tabs"),
        (Icon::Keyboard, "Text Fields"),
        (Icon::Ellipsis, "Menus & Pickers"),
        (Icon::Bell, "Feedback"),
        (Icon::Window, "Windows & Sheets"),
        (Icon::Grid, "Lists & Drag"),
        (Icon::Gear, "Settings"),
        (Icon::Palette, "Material Lab"),
        (Icon::Star, "Motion & Haptics"),
        (Icon::Flash, "Distortion Waves"),
    ];

    pub fn title(self) -> &'static str {
        Self::NAVIGATION[self as usize].1
    }
}

/// Rectangles of widgets that the capture code presses and drags.
#[derive(Default)]
pub struct Marks(HashMap<&'static str, Rect>);

impl Marks {
    pub fn set(&mut self, name: &'static str, rect: Rect) {
        self.0.insert(name, rect);
    }

    /// Rectangle of a marked widget. Panics if the widget was never drawn.
    pub fn rect(&self, name: &str) -> Rect {
        *self.0.get(name).unwrap_or_else(|| panic!("nothing marked as {name}"))
    }
}

/// State of every page, so it survives switching pages.
pub struct State {
    /// The phone layout shows the page: no entrance blur.
    pub phone: bool,
    /// The picture behind the pages is dark, so text drawn straight on it is
    /// light, whatever the theme says.
    pub backdrop_dark: bool,
    shown: Option<Page>,
    /// Runs from 0 to 1 while a page appears.
    appear: Spring,
    pub marks: Marks,
    player: player::State,
    buttons: buttons::State,
    controls: controls::State,
    selection: selection::State,
    text: text::State,
    menus: menus::State,
    feedback: feedback::State,
    windows: windows::State,
    lists: lists::State,
    settings: settings::State,
    pub lab: lab::State,
    pub motion: motion::State,
    waves: waves::State,
}

impl Default for State {
    fn default() -> Self {
        Self {
            phone: false,
            backdrop_dark: false,
            shown: None,
            appear: Spring::new(1.0),
            marks: Marks::default(),
            player: Default::default(),
            buttons: Default::default(),
            controls: Default::default(),
            selection: Default::default(),
            text: Default::default(),
            menus: Default::default(),
            feedback: Default::default(),
            windows: Default::default(),
            lists: Default::default(),
            settings: Default::default(),
            lab: Default::default(),
            motion: Default::default(),
            waves: Default::default(),
        }
    }
}

/// Draws the current page into `area`, the window right of the sidebar.
pub fn show(app: &mut Showcase, ctx: &mut Context, info: &FrameInfo, area: Rect) {
    let page = app.page;
    show_page(app, ctx, info, area, page);
}

/// Draws `page` into `area`.
pub fn show_page(app: &mut Showcase, ctx: &mut Context, info: &FrameInfo, area: Rect, page: Page) {
    let state = &mut app.pages;
    let phone = state.phone;
    match page {
        Page::Player => player::show(&mut state.player, &mut state.marks, &app.covers, ctx, area, phone),
        Page::Lab => lab::show(&mut state.lab, ctx, info, area),
        Page::Waves => waves::show(&mut state.waves, ctx, area),
        page => scrolling_page(state, ctx, area, page, info.gpu.quality != Quality::Full),
    }
    windows::overlays(&mut state.windows, &state.marks, ctx, area, page == Page::Windows, phone);
    // A menu row of the Motion page asked for another page.
    if let Some(p) = app.pages.motion.goto.take() {
        app.page = p;
        if app.pages.phone {
            app.nav.open = Some(p);
        }
        ctx.request_repaint();
    }
}

/// A page that is a title and a column of sections. `slow` when the GPU does
/// not keep up at full quality.
fn scrolling_page(state: &mut State, ctx: &mut Context, area: Rect, page: Page, slow: bool) {
    // A new page forms out of nothing: it slides up a little and fades in.
    if state.shown != Some(page) {
        state.shown = Some(page);
        state.appear = Spring::new(0.0);
    }
    let tuning = ctx.tuning(Tuning::new(0.42, 1.0));
    if state.appear.step(1.0, tuning, ctx.dt) {
        ctx.request_repaint();
    }
    // On a phone the page slides in as a whole; it needs no entrance of its
    // own, and the blur of one costs too much there.
    let phone = state.phone;
    let appear = if phone { 1.0 } else { state.appear.value };
    // A phone has the same margin on both sides. A window keeps the gap the
    // sidebar leaves on the left, and a gutter on the right for the scroll bar.
    let (left, right) = if phone { (PHONE_MARGIN, PHONE_MARGIN) } else { (14.0, 10.0) };
    let rect = Rect { min: area.min + vec2(left, 0.0), max: area.max - vec2(right, 0.0) };
    let offset = vec2(0.0, 12.0 * (1.0 - appear));
    let dark = state.backdrop_dark;
    let marks = &mut state.marks;
    let mut draw = |ctx: &mut Context, rect: Rect, opacity: f32| {
        region(ctx, ("page", page as usize), rect, |ui| {
            ui.opacity = opacity;
            ScrollArea::new().fade(36.0, 36.0).insets(34.0, 40.0).show(ui, |ui| {
                // A touch screen's scroll bar floats over the margin.
                if !phone {
                    ui.max_rect.max.x -= 18.0;
                }
                ui.spacing = 14.0;
                page_title(ui, page.title(), dark);
                match page {
                    Page::Buttons => buttons::show(&mut state.buttons, marks, ui, phone),
                    Page::Controls => controls::show(&mut state.controls, marks, ui, phone),
                    Page::Selection => selection::show(&mut state.selection, marks, ui),
                    Page::Text => text::show(&mut state.text, ui, phone),
                    Page::Menus => menus::show(&mut state.menus, marks, ui, phone),
                    Page::Feedback => feedback::show(&mut state.feedback, marks, ui),
                    Page::Windows => windows::show(&mut state.windows, marks, ui, phone),
                    Page::Lists => lists::show(&mut state.lists, marks, ui, phone),
                    Page::Settings => settings::show(&mut state.settings, ui),
                    Page::Motion => motion::show(&mut state.motion, marks, ui, phone),
                    Page::Player | Page::Lab | Page::Waves => {}
                }
            });
        });
    };
    if slow {
        // Drawn once and then only moved and faded, without the blur it
        // forms out of. All its glass on every frame is too much here, most
        // of all after a page so light that the GPU has slowed down.
        ctx.cached_layer("scrolling page", offset, appear, |ctx| draw(ctx, rect, 1.0));
    } else {
        draw(ctx, rect.translate(offset), appear);
    }
}

/// Margin at both sides of a page on a phone, in points.
pub(crate) const PHONE_MARGIN: f32 = 16.0;

/// The page title, large, straight on the wallpaper.
fn page_title(ui: &mut Ui, title: &str, dark: bool) {
    let style = TextStyle::new(ui.ctx.theme.title_size + 4.0).weight(Weight::Bold);
    on_wallpaper(ui, title, style, dark, 1.0);
}

/// Adds text that sits straight on the wallpaper, not on a card. Its colour
/// follows the picture behind it (`dark`), not the light or dark theme, so a
/// light theme over a dark picture still reads. `strength` fades the ink, for
/// secondary text.
pub(crate) fn on_wallpaper(ui: &mut Ui, text: &str, style: TextStyle, dark: bool, strength: f32) -> Rect {
    let layout = ui.layout_text(text, &style);
    let rect = ui.allocate(layout.size);
    let ink = Surface::Content { dark }.text_color().fade(strength);
    shaded_text(ui, rect.min, &layout, ink, dark);
    let id = ui.next_id();
    if let Some(node) = ui.access(id, Role::Label, rect) {
        node.label(text);
    }
    rect
}

use std::f32::consts::FRAC_1_SQRT_2;

/// Offsets of the shade's copies on a ring, in units of its radius.
const RING: [(f32, f32); 8] = [
    (1.0, 0.0),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (0.0, 1.0),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (-1.0, 0.0),
    (-FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (0.0, -1.0),
    (FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
];
/// The same, turned by half a step, so the rings do not line up.
const RING_TURNED: [(f32, f32); 8] = [
    (0.9239, 0.3827),
    (0.3827, 0.9239),
    (-0.3827, 0.9239),
    (-0.9239, 0.3827),
    (-0.9239, -0.3827),
    (-0.3827, -0.9239),
    (0.3827, -0.9239),
    (0.9239, -0.3827),
];

/// Draws `layout` in `ink` with a soft shadow of the opposite tone, a few
/// points wide. The shadow is the glyphs again, a little apart on three rings
/// and each faint: no blur pass, and every copy is the same raster, so the
/// glyph cache holds one picture of each letter.
fn shaded_text(ui: &mut Ui, at: Vec2, layout: &Rc<TextLayout>, ink: Color, dark: bool) {
    let shade = if dark { Color::black(0.30) } else { Color::white(0.30) };
    let ppp = ui.ctx.pixels_per_point;
    // Whole pixels, so the copies fall on the same raster.
    let snap = |v: f32| (v * ppp).round() / ppp;
    let mut painter = ui.painter();
    painter.text(at + vec2(0.0, snap(1.0)), layout, shade.fade(0.5));
    let faint = shade.fade(0.07 * ink.a);
    for (radius, ring) in [(1.5, &RING), (3.5, &RING_TURNED), (6.0, &RING)] {
        for (x, y) in ring {
            painter.text(at + vec2(snap(x * radius), snap(y * radius + 1.0)), layout, faint);
        }
    }
    painter.text(at, layout, ink);
}

/// A hairline between the rows of a list that starts `inset` points in, where
/// the text does, as on iOS.
pub(crate) fn inset_separator(ui: &mut Ui, inset: f32) {
    let line = ui.surface.separator_color();
    let rect = ui.allocate(vec2(ui.available_width(), 1.0));
    ui.painter().fill(Rect { min: rect.min + vec2(inset, 0.0), max: rect.max }, 0.0, line);
}

/// A value at the end of a row, right aligned in a column `width` wide so the
/// values of several rows line up.
pub(crate) fn value_label(ui: &mut Ui, width: f32, text: &str, size: f32) {
    let layout = ui.layout_text(text, &TextStyle::new(size));
    let color = ui.surface.secondary_color();
    let rect = ui.allocate(vec2(width, layout.size.y));
    ui.painter().text(vec2(rect.max.x - layout.size.x, rect.min.y), &layout, color);
}

/// Blur of a page's content when it starts to appear, in points.
const APPEAR_BLUR: f32 = 8.0;

/// A titled card, like [`rust_glass::prelude::section`], that comes into
/// focus while its page appears. The page sets the opacity of the `Ui` as it
/// appears, and the blur follows it.
fn section(ui: &mut Ui, title: &str, f: impl FnOnce(&mut Ui)) {
    let appear = ui.opacity;
    let (_, rect) = ui.scope(|ui| rust_glass::prelude::section(ui, title, f));
    ui.painter().blur(rect, 20.0, APPEAR_BLUR * (1.0 - appear));
}

/// Controls side by side. Where they do not fit, as on a phone, the row
/// scrolls sideways instead, `height` points high.
fn row(ui: &mut Ui, id: &'static str, height: f32, f: impl FnOnce(&mut Ui)) {
    if ui.available_width() >= 560.0 {
        ui.horizontal(f);
    } else {
        // The row reaches the edges of its card, and its content starts at
        // the card's padding: at rest the controls are where they always
        // are, and scrolled they fade out at the card's edge instead of
        // being cut off in the middle of the card.
        const PAD: f32 = 18.0;
        ui.padded(vec2(-PAD, 0.0), |ui| {
            ScrollArea::horizontal().id(id).height(height).fade_sides(PAD, PAD).hide_bars().show(ui, |ui| {
                ui.space(PAD);
                f(ui);
                ui.space(PAD);
            });
        });
    }
}

/// A short explanation under a section title.
fn hint(ui: &mut Ui, text: &str) {
    let style = TextStyle::new(ui.ctx.theme.body_size - 1.0);
    let color = ui.surface.secondary_color();
    ui.styled_text(text, style, color);
}
