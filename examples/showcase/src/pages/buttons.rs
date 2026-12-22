use rust_glass::prelude::*;

use super::{Marks, hint, row, section};

pub struct State {
    liked: bool,
    query: String,
}

impl Default for State {
    fn default() -> Self {
        Self { liked: true, query: String::new() }
    }
}

pub fn show(state: &mut State, marks: &mut Marks, ui: &mut Ui, phone: bool) {
    section(ui, "Styles", |ui| {
        hint(ui, "Glass buttons swell and stretch towards the pointer while pressed.");
        row(ui, "styles", 48.0, |ui| {
            let regular = ui.add(Button::new("Regular").icon(Icon::Drop));
            marks.set("regular button", regular.rect);
            ui.add(Button::new("Prominent").prominent());
            ui.add(Button::new("Clear").clear());
            ui.add(Button::new("Plain").plain());
            ui.add_enabled(false, |ui| ui.add(Button::new("Disabled")));
        });
    });

    section(ui, "Sizes", |ui| {
        row(ui, "sizes", 58.0, |ui| {
            ui.add(Button::new("Small").small());
            ui.add(Button::new("Regular"));
            ui.add(Button::new("Large").large().icon(Icon::Star));
        });
    });

    section(ui, "Tinted", |ui| {
        row(ui, "tinted", 48.0, |ui| {
            let colors = [
                ("Red", Color::RED),
                ("Orange", Color::ORANGE),
                ("Green", Color::GREEN),
                ("Teal", Color::TEAL),
                ("Indigo", Color::INDIGO),
                ("Pink", Color::PINK),
            ];
            for (name, color) in colors {
                ui.add(Button::new(name).tinted(color));
            }
        });
    });

    section(ui, "Icon buttons", |ui| {
        // A finger has no hover to show a name with.
        let how = if phone {
            "The heart stays on when tapped."
        } else {
            "Hover a button to see its name. The heart stays on when clicked."
        };
        hint(ui, how);
        row(ui, "icons", 58.0, |ui| {
            for icon in [Icon::Plus, Icon::Share, Icon::Trash] {
                ui.add(Button::icon_only(icon)).on_hover_text(ui, icon.name());
            }
            ui.add(Button::icon_only(Icon::Phone).large().tinted(Color::GREEN));
            if ui.add(Button::icon_only(Icon::Heart).large().selected(state.liked)).clicked() {
                state.liked = !state.liked;
            }
        });
        // The magnifier stretches into a search bar across the card.
        hint(ui, "The magnifier turns into a search bar.");
        let r = ui.horizontal(|ui| ui.add(SearchButton::new(&mut state.query).hint("Search buttons")));
        marks.set("search button", Rect::from_min_size(r.rect.min, vec2(r.rect.height(), r.rect.height())));
    });

    section(ui, "Button groups", |ui| {
        hint(ui, "Related actions share one piece of glass.");
        row(ui, "groups", 48.0, |ui| {
            ButtonGroup::new(&[(Icon::ChevronLeft, "Back"), (Icon::ChevronRight, "Forward")]).show(ui);
            ButtonGroup::new(&[
                (Icon::Share, "Share"),
                (Icon::Copy, "Copy"),
                (Icon::Pencil, "Edit"),
                (Icon::Ellipsis, "More"),
            ])
            .show(ui);
        });
    });

    section(ui, "Split button", |ui| {
        hint(ui, "Press the plus. It splits into drops that pull apart and fuse again when it closes.");
        let items = [
            (Icon::Camera, Color::ORANGE),
            (Icon::Photo, Color::GREEN),
            (Icon::Music, Color::PINK),
            (Icon::Mail, Color::BLUE),
        ];
        // Centered where the drops need the whole card, as on a phone.
        let narrow = ui.available_width() < 560.0;
        let (picked, rect) = ui.scope(|ui| {
            if narrow {
                ui.horizontal_centered(|ui| SplitButton::new(Icon::Plus, &items).show(ui))
            } else {
                SplitButton::new(Icon::Plus, &items).show(ui)
            }
        });
        marks.set("split button", Rect::from_min_size(rect.min, vec2(rect.height(), rect.height())));
        if let Some(i) = picked {
            ui.ctx.toast(Some(Icon::Check), ["Camera", "Photo", "Music", "Mail"][i]);
        }
    });

    section(ui, "Links", |ui| {
        ui.hyperlink("rust-glass on GitHub", "https://github.com/ArtefactApp/rust-glass");
    });
}
