//! The showcase on a phone, laid out like a component gallery app: a home
//! screen with a card for every page, and each page full screen behind a
//! glass back button. The back gesture returns to the home screen.

use std::rc::Rc;

use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;

use crate::Showcase;
use crate::art;
use crate::pages::{self, Page};

/// The showcase uses this layout when the window is narrower than this, or
/// shorter than [`PHONE_HEIGHT`], in points.
pub const PHONE_WIDTH: f32 = 600.0;
/// See [`PHONE_WIDTH`].
pub const PHONE_HEIGHT: f32 = 480.0;

/// Height of the bar with the back button, in points.
const BAR: f32 = 56.0;

/// Where the phone layout is: the home screen, or a page over it.
pub struct Nav {
    /// The page shown, or `None` for the home screen.
    pub open: Option<Page>,
    /// The page last opened. It is still drawn while it slides away.
    shown: Option<Page>,
    /// 0 on the home screen, 1 on a page.
    t: Spring,
}

impl Default for Nav {
    fn default() -> Self {
        Self { open: None, shown: None, t: Spring::new(0.0) }
    }
}

/// One line about each page, in the order of [`Page::ALL`].
const ABOUT: [&str; 13] = [
    "Album grid, mini player and tab bar",
    "Glass, tinted and plain buttons",
    "Sliders, switches and steppers",
    "Segmented controls and tabs",
    "Fields, search and passwords",
    "Menus, pickers and popovers",
    "Progress, toasts and alerts",
    "Windows, sheets and dialogs",
    "Lists, tables and reordering",
    "Rows of a settings screen",
    "Every glass material, side by side",
    "Springs, haptics, the press and the morph menu",
    "A payment sent on a wave of light",
];

/// Returns `true` when the screen is the size of a phone.
pub fn is_phone(ctx: &Context) -> bool {
    ctx.screen.width() < PHONE_WIDTH || ctx.screen.height() < PHONE_HEIGHT
}

pub fn show(app: &mut Showcase, ctx: &mut Context, info: &FrameInfo) {
    let width = ctx.screen.width();
    if let Some(p) = app.nav.open {
        app.nav.shown = Some(p);
    }
    // A page slides in from the right; the home screen moves a little to
    // the left and fades, as on Android.
    let target = app.nav.open.is_some() as u32 as f32;
    let tuning = ctx.tuning(Tuning::new(0.34, 1.0));
    if app.nav.t.step_within(target, tuning, ctx.dt, 0.0005) {
        ctx.request_repaint();
    }
    let t = app.nav.t.value.clamp(0.0, 1.0);
    // Each screen is drawn at rest. While it moves, it is drawn once into a
    // texture and only composited after that, so a slide costs a frame of
    // compositing and not a frame of the whole screen.
    // The screen a tap or Back is about to bring in is drawn from that very
    // frame, still out of sight, so its first drawing, the costly one, lands
    // before the slide and not on its first frame.
    if t < 0.999 || app.nav.open.is_none() {
        ctx.cached_layer("home", vec2(-0.25 * width * t, 0.0), 1.0 - t, |ctx| home(app, ctx));
    }
    match app.nav.shown {
        Some(page) if t > 0.001 || app.nav.open.is_some() => {
            ctx.cached_layer("page", vec2(width * (1.0 - t), 0.0), 1.0, |ctx| {
                page_screen(app, ctx, info, page)
            });
        }
        _ => app.nav.shown = None,
    }

    // Back: what the page did not take closes it; on the home screen it
    // leaves the app.
    if ctx.input.take_key(Key::Escape) {
        if app.nav.open.is_some() {
            app.nav.open = None;
            // The slide back starts on the next frame: ask for it now, or
            // the screen waits for the next touch. Laid out again, this frame
            // already draws the home screen, out of sight.
            ctx.request_repaint();
            ctx.request_relayout();
        } else if cfg!(target_os = "android") {
            ctx.host_commands.push(rust_glass::context::HostCommand::Close);
        }
    }
}

/// The area a page lays itself out in: the safe area below the bar, and
/// above the soft keyboard.
fn page_area(ctx: &Context) -> Rect {
    let safe = ctx.safe_area;
    let bottom = safe.max.y.min(ctx.screen.max.y - ctx.keyboard_height);
    Rect { min: vec2(safe.min.x, safe.min.y + BAR), max: vec2(safe.max.x, bottom) }
}

fn page_screen(app: &mut Showcase, ctx: &mut Context, info: &FrameInfo, page: Page) {
    let area = page_area(ctx);
    app.pages.phone = true;
    pages::show_page(app, ctx, info, area, page);

    let safe = ctx.safe_area;
    let bar = Rect { min: safe.min + vec2(12.0, 6.0), max: vec2(safe.max.x - 12.0, safe.min.y + BAR - 4.0) };
    let dark = app.pages.backdrop_dark;
    region(ctx, "phone bar", bar, |ui| {
        ui.horizontal(|ui| {
            // The press is seen before the page leaves.
            if ui.add(Button::new("").icon(Icon::ChevronLeft).back_beat()).clicked() {
                app.nav.open = None;
                ui.ctx.request_repaint();
                ui.ctx.request_relayout();
            }
            // Scrolling pages show their title large below the bar.
            if matches!(page, Page::Player | Page::Lab) {
                let style = TextStyle::new(ui.ctx.theme.body_size + 2.0).weight(Weight::Semibold);
                pages::on_wallpaper(ui, page.title(), style, dark, 1.0);
            }
        });
    });
}

fn home(app: &mut Showcase, ctx: &mut Context) {
    let safe = ctx.safe_area;
    let bottom = safe.max.y.min(ctx.screen.max.y - ctx.keyboard_height);
    let rect = Rect { min: safe.min, max: vec2(safe.max.x, bottom) };
    let dark = app.pages.backdrop_dark;
    region(ctx, "home", rect, |ui| {
        ScrollArea::new().id("home").fade(28.0, 28.0).show(ui, |ui| {
            ui.padded(vec2(pages::PHONE_MARGIN, 0.0), |ui| {
                ui.spacing = 12.0;
                ui.space(20.0);
                // The title and the line under it are on the wallpaper, not on
                // a card.
                let title = TextStyle::new(ui.ctx.theme.title_size + 10.0).weight(Weight::Bold);
                pages::on_wallpaper(ui, "rust-glass", title, dark, 1.0);
                let sub = TextStyle::new(ui.ctx.theme.body_size);
                pages::on_wallpaper(ui, "Liquid glass components", sub, dark, 0.78);
                ui.space(4.0);

                let columns = ((ui.available_width() + 12.0) / 172.0).floor().clamp(2.0, 4.0) as usize;
                let card_w = (ui.available_width() - 12.0 * (columns - 1) as f32) / columns as f32;
                for start in (0..Page::ALL.len()).step_by(columns) {
                    // A row is as tall as its tallest card, whatever the width
                    // of the phone and its font.
                    let end = (start + columns).min(Page::ALL.len());
                    let h = (start..end).map(|i| card_text(ui, i, card_w).2).fold(0.0, f32::max);
                    ui.grid(columns, 12.0, |ui, column| {
                        let i = start + column;
                        if i < Page::ALL.len() && card(ui, i, h) {
                            app.nav.open = Some(Page::ALL[i]);
                            ui.ctx.request_repaint();
                            // Laid out again, this frame already draws the
                            // page, out of sight.
                            ui.ctx.request_relayout();
                        }
                    });
                }
                ui.space(4.0);
                appearance(app, ui);
                ui.space(24.0);
            });
        });
    });
}

/// The text of card `i` laid out for a card `w` wide, both lines wrapping
/// inside it, and the height of the card that holds it.
fn card_text(ui: &mut Ui, i: usize, w: f32) -> (Rc<TextLayout>, Rc<TextLayout>, f32) {
    let inner = (w - 28.0).max(40.0);
    let title = Page::NAVIGATION[i].1;
    let name =
        ui.layout_text(title, &TextStyle::new(ui.ctx.theme.body_size).weight(Weight::Semibold).wrap(inner));
    let about = ui.layout_text(ABOUT[i], &TextStyle::new(ui.ctx.theme.body_size - 2.0).wrap(inner));
    let h = (60.0 + name.size.y + 2.0 + about.size.y + 14.0).max(118.0);
    (name, about, h)
}

/// A card `h` tall that opens a page. Returns `true` when tapped.
fn card(ui: &mut Ui, i: usize, h: f32) -> bool {
    let icon = Page::NAVIGATION[i].0;
    let w = ui.available_width();
    let r = ui.allocate_response(vec2(w, h), Sense::Click);
    if r.hovered() {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    // A flat card sinks a little under the finger.
    let sink = rust_glass::widgets::press::flat_press(ui.ctx, &r);
    let rect = r.rect.scale_from_center(sink, sink);
    let dark = ui.ctx.theme.dark;
    // Reduce Transparency keeps the tone and drops what shows through.
    let solid = ui.ctx.theme.reduce_transparency;
    let fill = ui.ctx.theme.background_color().alpha(if solid { 1.0 } else if dark { 0.78 } else { 0.86 });
    let accent = ui.ctx.theme.accent;
    let text = ui.surface.text_color();
    let secondary = ui.surface.secondary_color();
    let (name, about, _) = card_text(ui, i, w);
    let mut p = ui.painter();
    p.fill(rect, 22.0, fill);
    let badge = Rect::from_min_size(rect.min + vec2(14.0, 14.0), vec2(36.0, 36.0));
    p.fill(badge, Corner::Capsule, accent.alpha(0.16));
    p.icon(badge.center(), 19.0, icon, accent);
    p.text(rect.min + vec2(14.0, 60.0), &name, text);
    p.text(rect.min + vec2(14.0, 60.0 + name.size.y + 2.0), &about, secondary);
    r.clicked
}

/// Glass tint, light or dark, and the wallpaper: the controls of the
/// desktop sidebar.
fn appearance(app: &mut Showcase, ui: &mut Ui) {
    rust_glass::prelude::section(ui, "Appearance", |ui| {
        ui.spacing = 8.0;
        ui.caption("Glass: clear to tinted");
        let mut tint = ui.ctx.theme.glass_tint;
        if ui.slider(&mut tint, 0.0..=1.0).changed() {
            ui.ctx.theme.glass_tint = tint;
        }
        let width = ui.available_width();
        ui.add(Segmented::new(&mut app.appearance, &["Auto", "Light", "Dark"]).width(width));
        ui.caption("Wallpaper");
        let names: Vec<&str> = art::WALLPAPERS.iter().map(|w| w.name).collect();
        ComboBox::new(&mut app.wallpaper, &names).width(width).show(ui);
    });
}
