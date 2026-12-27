use rust_glass::prelude::*;
use rust_glass::widgets::menu::{MenuActions, menu_divider};

use super::{Marks, hint, section};

pub struct State {
    sort_by_date: bool,
    size: usize,
    color: Color,
}

impl Default for State {
    fn default() -> Self {
        Self { sort_by_date: false, size: 1, color: Color::INDIGO }
    }
}

pub fn show(state: &mut State, marks: &mut Marks, ui: &mut Ui, phone: bool) {
    section(ui, "Menus", |ui| {
        hint(ui, "The button turns into the menu. Press, slide to an item and release to pick it.");
        ui.horizontal(|ui| {
            let mut close = false;
            let options = MenuButton::new("Options").icon(Icon::Sliders).show(ui, |ui| {
                // A phone has no keys to press the shortcuts with.
                let (new_folder, duplicate) = if phone { ("", "") } else { ("Ctrl N", "Ctrl D") };
                let item = MenuItem::new("New Folder").icon(Icon::Folder).shortcut(new_folder);
                close |= ui.add(item).clicked();
                let item = MenuItem::new("Duplicate").icon(Icon::Copy).shortcut(duplicate);
                close |= ui.add(item).clicked();
                close |= ui.add(MenuItem::new("Share").icon(Icon::Share)).clicked();
                ui.separator();
                for (by_date, name) in [(false, "Sort by Name"), (true, "Sort by Date")] {
                    if ui.add(MenuItem::new(name).checked(state.sort_by_date == by_date)).clicked() {
                        state.sort_by_date = by_date;
                        close = true;
                    }
                }
                ui.separator();
                close |= ui.add(MenuItem::new("Delete").icon(Icon::Trash).destructive()).clicked();
            });
            marks.set("options menu", options.rect);
            if close {
                ui.ctx.set_popup(options.id, false);
            }

            let mut close = false;
            let more = MenuButton::new("").icon(Icon::Ellipsis).menu_width(180.0).show(ui, |ui| {
                for (icon, name) in
                    [(Icon::Heart, "Favorite"), (Icon::Download, "Download"), (Icon::Link, "Copy Link")]
                {
                    close |= ui.add(MenuItem::new(name).icon(icon)).clicked();
                }
            });
            if close {
                ui.ctx.set_popup(more.id, false);
            }
        });
    });

    section(ui, "Combo box", |ui| {
        ComboBox::new(&mut state.size, &["Small", "Medium", "Large", "Extra Large"]).width(190.0).show(ui);
    });

    section(ui, "Color picker", |ui| {
        ui.horizontal(|ui| {
            ui.color_picker(&mut state.color);
            let hex = format!("#{:06X}", state.color.to_hex());
            ui.label(&hex);
            ui.add(Button::new("Tinted with it").tinted(state.color));
        });
    });

    section(ui, "Context menu", |ui| {
        let touch = cfg!(target_os = "android") || ui.ctx.input.touch;
        hint(ui, if touch { "Press and hold the card." } else { "Right click the card." });
        let rect = ui.allocate(vec2(ui.available_width().min(420.0), 120.0));
        let id = ui.make_id("context menu card");
        let response = ui.interact(id, rect, Sense::Click);
        let other = Color::from_hsv(state.color.to_hsv().0 + 0.12, 0.7, 0.9);
        ui.painter().gradient(rect, 22.0, state.color, other, vec2(0.7, 0.7));
        // The layout of iOS context menus: quick actions on top, groups of
        // rows between thin dividers, a chevron on rows that lead on, and the
        // destructive row last.
        context_menu(ui.ctx, &response, 232.0, |ui| {
            let actions = [(Icon::Copy, "Copy"), (Icon::Layers, "Duplicate"), (Icon::Eye, "Hide")];
            MenuActions::new(&actions).show(ui);
            menu_divider(ui);
            ui.add(MenuItem::new("Open").icon(Icon::Window));
            ui.add(MenuItem::new("Rename").icon(Icon::Pencil));
            menu_divider(ui);
            ui.add(MenuItem::new("Add To").icon(Icon::Folder).chevron());
            ui.add(MenuItem::new("Print").icon(Icon::Download).disabled(true));
            menu_divider(ui);
            ui.add(MenuItem::new("Move to Trash").icon(Icon::Trash).destructive());
        });
    });
}
