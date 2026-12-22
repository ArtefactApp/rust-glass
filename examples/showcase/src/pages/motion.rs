//! Motion: the style of springs, the haptic feels, the glass press and the
//! morph menu, with everything to try them.

use rust_glass::context::HostCommand;
use rust_glass::motion::{Curve, MotionStyle};
use rust_glass::prelude::*;

use super::{Page, hint, row, section, value_label};

pub struct State {
    preset: usize,
    curve: usize,
    taps: u32,
    long_presses: u32,
    picked: &'static str,
    /// A page a menu row asked for, taken by the showcase.
    pub goto: Option<Page>,
}

impl Default for State {
    fn default() -> Self {
        Self { preset: 2, curve: 0, taps: 0, long_presses: 0, picked: "nothing yet", goto: None }
    }
}

/// The rows of the test menus.
fn rows(ui: &mut Ui, picked: &mut &'static str) {
    for (icon, name) in [(Icon::Folder, "New Folder"), (Icon::Copy, "Duplicate"), (Icon::Share, "Share")] {
        if ui.add(MenuItem::new(name).icon(icon)).clicked {
            *picked = name;
        }
    }
    ui.separator();
    if ui.add(MenuItem::new("Delete").icon(Icon::Trash).destructive()).clicked {
        *picked = "Delete";
    }
}

pub fn show(state: &mut State, marks: &mut super::Marks, ui: &mut Ui, phone: bool) {
    section(ui, "Motion style", |ui| {
        hint(ui, "How bouncy, quick and lively everything moves. Bouncy is the default.");
        let names: Vec<&str> = MotionStyle::PRESETS.iter().map(|p| p.0).collect();
        let width = ui.available_width().min(360.0);
        if ui.add(Segmented::new(&mut state.preset, &names).width(width)).changed() {
            ui.ctx.theme.motion = Some(MotionStyle::PRESETS[state.preset].1);
        }
        let mut m = ui.ctx.motion();
        let mut changed = false;
        // Every row has the same three columns: the name, the slider, which
        // takes what is left, and the value, right aligned at the end.
        let size = ui.ctx.theme.body_size;
        let name_w = ui.ctx.measure("Duration", size, Weight::Regular).x + 12.0;
        let value_w = ui.ctx.measure("×0.00", size, Weight::Regular).x + 2.0;
        let slider_w = (ui.available_width() - name_w - value_w - 2.0 * ui.spacing).clamp(80.0, 260.0);
        for (name, value, lo, hi) in [
            ("Bounce", &mut m.bounce, 0.0, 1.0),
            ("Speed", &mut m.speed, 0.4, 2.5),
            ("Press", &mut m.press, 0.0, 2.5),
            ("Wobble", &mut m.wobble, 0.0, 3.0),
            ("Stretch", &mut m.stretch, 0.0, 2.5),
            ("Bloom", &mut m.bloom, 0.0, 2.5),
        ] {
            ui.horizontal(|ui| {
                ui.vertical(name_w, |ui| ui.label(name));
                changed |= ui.add(Slider::new(value, lo..=hi).width(slider_w)).changed();
                value_label(ui, value_w, &format!("{value:.2}"), size);
            });
        }
        if changed {
            ui.ctx.theme.motion = Some(m);
        }
        ui.horizontal(|ui| {
            ui.vertical(name_w, |ui| ui.label("Duration"));
            let mut d = ui.ctx.theme.motion_duration;
            if ui.add(Slider::new(&mut d, 0.3..=3.0).width(slider_w)).changed() {
                ui.ctx.theme.motion_duration = d;
            }
            value_label(ui, value_w, &format!("×{d:.2}"), size);
        });
        ui.horizontal(|ui| {
            ui.vertical(name_w, |ui| ui.label("Curve"));
            let names: Vec<&str> = Curve::SCREEN_CURVES.iter().map(|c| c.0).collect();
            let at = Rect::from_min_size(ui.next_pos(), vec2(slider_w, ui.ctx.theme.control_height));
            marks.set("curve picker", at);
            if ComboBox::new(&mut state.curve, &names).width(slider_w).show(ui) {
                ui.ctx.theme.motion_curve = Curve::SCREEN_CURVES[state.curve].1;
            }
        });
        let mut haptics = ui.ctx.theme.haptics;
        if ui.toggle(&mut haptics, "Haptics").changed() {
            ui.ctx.theme.haptics = haptics;
        }
    });

    section(ui, "Haptics", |ui| {
        hint(ui, "Each moment plays one feel. On a phone that supports them they are rich compositions.");
        let cascade = |ui: &mut Ui| {
            if ui.add(Button::new("Cascade of five").small()).clicked() {
                ui.ctx.host_commands.retain(|c| !matches!(c, HostCommand::Haptic(Feel::Tap)));
                ui.ctx.haptic_cascade(5, 28);
            }
        };
        row(ui, "feels", 40.0, |ui| {
            for feel in Feel::ALL {
                if ui.add(Button::new(feel.name()).small()).clicked() {
                    // Only the feel being tried, not the button's own tap.
                    ui.ctx.host_commands.retain(|c| !matches!(c, HostCommand::Haptic(Feel::Tap)));
                    ui.ctx.haptic(feel);
                }
            }
            // Among the others on a phone, where the row scrolls.
            if phone {
                cascade(ui);
            }
        });
        if !phone {
            cascade(ui);
        }
    });

    section(ui, "Press", |ui| {
        hint(ui, "Tap, or rest a finger on Hold me until it blooms.");
        row(ui, "press", 56.0, |ui| {
            if ui.add(Button::new("Tap").prominent()).clicked() {
                state.taps += 1;
            }
            let held = ui.add(Button::new("Hold me").icon(Icon::Star).long_press());
            if held.clicked() {
                state.taps += 1;
            }
            if held.long_pressed {
                state.long_presses += 1;
                ui.ctx.toast(Some(Icon::Star), "Long press");
            }
        });
        let counts = format!("{} taps, {} long presses", state.taps, state.long_presses);
        ui.caption(&counts);
        // On a line of its own, outside any row that scrolls sideways, so a
        // finger dragged across it stays with the button.
        hint(
            ui,
            "Press and drag a finger across this one: the glass leans and stretches towards it, and jiggles when you let go.",
        );
        let width = ui.available_width();
        ui.add(Button::new("Drag across me").large().width(width));
    });

    section(ui, "Morph menus", |ui| {
        hint(
            ui,
            "A drop drips out of the button, spreads and pours into the menu, and flows back the same way.",
        );
        let picked = &mut state.picked;
        ui.horizontal(|ui| {
            MenuButton::new("Left").icon(Icon::Ellipsis).show(ui, |ui| rows(ui, picked));
            MenuButton::new("Tinted").tinted(Color::BLUE).show(ui, |ui| rows(ui, picked));
            // At the far end of the same row on a phone, so it opens from the
            // right edge without a row of its own.
            if phone {
                end_of_row(ui, |ui| {
                    MenuButton::new("").icon(Icon::Ellipsis).show(ui, |ui| rows(ui, picked));
                });
            }
        });
        if !phone {
            ui.horizontal_right(|ui| {
                MenuButton::new("").icon(Icon::Ellipsis).show(ui, |ui| rows(ui, picked));
            });
        }
        let goto = &mut state.goto;
        // Side by side they run past the card on a phone: one above the other.
        let mut buttons = |ui: &mut Ui| {
            MenuButton::new("Go to").icon(Icon::ChevronRight).show(ui, |ui| {
                for page in [Page::Buttons, Page::Text, Page::Settings] {
                    if ui.add(MenuItem::new(page.title())).clicked {
                        *goto = Some(page);
                    }
                }
            });
            // Without a button under it: a long press opens it at the finger.
            let target = ui.add(Button::new("Long press for a menu").long_press());
            context_menu(ui.ctx, &target, 220.0, |ui| rows(ui, picked));
        };
        if phone {
            buttons(ui);
        } else {
            ui.horizontal(buttons);
        }
        let picked = format!("Picked: {}", state.picked);
        ui.caption(&picked);
    });

    section(ui, "Near the bottom", |ui| {
        hint(ui, "A menu with no room below opens upwards.");
        let picked = &mut state.picked;
        ui.horizontal(|ui| {
            MenuButton::new("Opens up").icon(Icon::ChevronUp).show(ui, |ui| rows(ui, picked));
            if phone {
                end_of_row(ui, |ui| {
                    MenuButton::new("").icon(Icon::Ellipsis).show(ui, |ui| rows(ui, picked));
                });
            }
        });
        if !phone {
            ui.horizontal_right(|ui| {
                MenuButton::new("").icon(Icon::Ellipsis).show(ui, |ui| rows(ui, picked));
            });
        }
    });
}

/// Puts what `f` adds at the far end of the row `ui` is laying out. A row
/// counts the gap before its first widget into where its end is, so there is
/// none.
fn end_of_row(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    ui.spacing = 0.0;
    ui.horizontal_right(f);
}
