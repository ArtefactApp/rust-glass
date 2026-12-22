use rust_glass::prelude::*;

use super::{hint, section};

/// The notes at the start, for a window and for a touch screen.
const NOTES: &str =
    "Fields of several lines wrap and scroll.\nSelect with the mouse or Shift and the arrow keys.";
const NOTES_TOUCH: &str = "Fields of several lines wrap and scroll.\nTouch and hold a word to select it.";

pub struct State {
    query: String,
    name: String,
    password: String,
    notes: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            query: String::new(),
            name: "Liquid".into(),
            password: "glasshouse".into(),
            notes: NOTES.into(),
        }
    }
}

pub fn show(state: &mut State, ui: &mut Ui, phone: bool) {
    // The start text names what the layout has: a finger or a mouse.
    if phone && state.notes == NOTES {
        state.notes = NOTES_TOUCH.into();
    } else if !phone && state.notes == NOTES_TOUCH {
        state.notes = NOTES.into();
    }
    section(ui, "Search", |ui| {
        ui.search_field(&mut state.query, "Search");
    });

    section(ui, "One line", |ui| {
        let how = if phone {
            "Input methods show their text at the caret."
        } else {
            "Ctrl+Z undoes a word at a time. Input methods show their text at the caret."
        };
        hint(ui, how);
        ui.add(TextEdit::new(&mut state.name).hint("Name").icon(Icon::User));
        ui.add(TextEdit::new(&mut state.password).hint("Password").password().icon(Icon::Eye));
    });

    section(ui, "Several lines", |ui| {
        ui.add(TextEdit::new(&mut state.notes).hint("Notes").rows(5));
    });

    section(ui, "Text styles", |ui| {
        ui.heading("Heading");
        ui.subheading("Subheading");
        ui.strong("Strong");
        ui.label("Body text in the interface font of the platform. It wraps and shapes any script: مرحبا, 你好, नमस्ते, 👋🏽");
        ui.secondary("Secondary");
        ui.caption("Caption");
    });
}
