use rust_glass::prelude::*;

use super::{Marks, hint, section};

pub struct State {
    inspector_open: bool,
    palette_open: bool,
    sheet_open: bool,
    opacity: f32,
    snap: bool,
    period: usize,
    progress: f32,
    sheet_volume: f32,
    sheet_notifications: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            inspector_open: true,
            palette_open: true,
            sheet_open: false,
            opacity: 0.5,
            snap: true,
            period: 1,
            progress: 0.6,
            sheet_volume: 0.4,
            sheet_notifications: true,
        }
    }
}

/// Gap between the card and the windows below it, and between the windows,
/// in points.
const GAP: f32 = 14.0;
/// Height of the Inspector once it has laid out its content, for putting the
/// Palette below it: a window only tells its own state how tall it is.
const INSPECTOR_HEIGHT: f32 = 254.0;

pub fn show(state: &mut State, marks: &mut Marks, ui: &mut Ui, phone: bool) {
    // The windows start below the card, wherever it ended up.
    let (_, card) = ui.scope(|ui| windows_card(state, marks, ui, phone));
    marks.set("windows card", card);
}

fn windows_card(state: &mut State, marks: &mut Marks, ui: &mut Ui, phone: bool) {
    section(ui, "Windows and sheets", |ui| {
        let how = if phone {
            "Drag a window by its title. Double tap the title to fold it. Tap a window to raise it."
        } else {
            "Drag a window by its title. Double click the title to fold it. Click a window to raise it."
        };
        hint(ui, how);
        // On a phone the three share the width of the card equally.
        let narrow = ui.available_width() < 420.0;
        let each = (ui.available_width() - 2.0 * ui.spacing) / 3.0;
        let sized = |b: Button<'static>| if narrow { b.width(each).small() } else { b };
        ui.horizontal(|ui| {
            if ui.add(sized(Button::new("Inspector"))).clicked() {
                state.inspector_open = !state.inspector_open;
            }
            if ui.add(sized(Button::new("Palette"))).clicked() {
                state.palette_open = !state.palette_open;
            }
            let sheet = ui.add(sized(Button::new("Open Sheet").prominent()));
            marks.set("sheet button", sheet.rect);
            if sheet.clicked() {
                state.sheet_open = true;
            }
        });
    });
}

/// Windows and the sheet. They float above the page, so they are drawn
/// outside its scroll area.
pub fn overlays(state: &mut State, marks: &Marks, ctx: &mut Context, area: Rect, visible: bool, phone: bool) {
    let narrow = area.width() < 600.0;
    let inspector_w = 300.0f32.min(area.width() - 28.0);
    // On a phone the windows start one above the other, centered, below the
    // card with the same gap between all three. Before the card has been laid
    // out (it is the first pass of a frame) they wait, or they would start on
    // top of it.
    let placed = if !visible {
        None
    } else if !narrow {
        Some((vec2(area.min.x + 40.0, 250.0), vec2(area.min.x + 380.0, 290.0), 260.0))
    } else {
        let card = marks.rect("windows card");
        let palette_w = (area.width() - 48.0).min(260.0);
        let y = card.max.y + GAP;
        (card.height() > 1.0).then(|| {
            let center = area.center().x;
            (
                vec2(center - inspector_w * 0.5, y),
                vec2(center - palette_w * 0.5, y + INSPECTOR_HEIGHT + GAP),
                palette_w,
            )
        })
    };
    if let Some((inspector_at, palette_at, palette_w)) = placed {
        Window::new("Inspector")
            .pos(inspector_at)
            .width(inspector_w)
            .open(&mut state.inspector_open)
            .show(ctx, |ui| {
                ui.label("Opacity");
                ui.add(Slider::new(&mut state.opacity, 0.0..=1.0));
                ui.toggle(&mut state.snap, "Snap to grid");
                ui.segmented(&mut state.period, &["Day", "Week", "Month"]);
                ui.horizontal(|ui| {
                    ui.button("Cancel");
                    ui.prominent_button("Apply");
                });
            });
        Window::new("Palette").pos(palette_at).width(palette_w).open(&mut state.palette_open).show(
            ctx,
            |ui| {
                ui.grid(4, 10.0, |ui, i| {
                    let color = [Color::RED, Color::ORANGE, Color::GREEN, Color::BLUE][i];
                    let width = ui.available_width();
                    ui.add(Button::icon_only(Icon::Drop).tinted(color).width(width));
                });
                ui.label("Windows bend the light of the windows below them.");
                ui.progress(state.progress);
            },
        );
    }
    let width = 520.0_f32.min(ctx.screen.width() - 28.0);
    sheet(ctx, Id::new("sheet"), &mut state.sheet_open, width, 330.0, |ui| {
        ui.subheading("Sheet");
        let how = if phone {
            "Drag it down by the handle, or tap outside, to close it."
        } else {
            "Drag it down by the handle, or click outside, to close it."
        };
        ui.secondary(how);
        ui.add(Slider::new(&mut state.sheet_volume, 0.0..=1.0));
        ui.toggle(&mut state.sheet_notifications, "Notifications");
    });
}
