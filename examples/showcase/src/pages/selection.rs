use rust_glass::prelude::*;

use super::{Marks, hint, section};

const TABS: [(Icon, &str); 4] =
    [(Icon::Home, "Home"), (Icon::Grid, "New"), (Icon::Music, "Library"), (Icon::Search, "Search")];

#[derive(Default)]
pub struct State {
    library: usize,
    period: usize,
    filter: usize,
    tab: usize,
    on_glass_period: usize,
    on_glass_level: f32,
    on_glass_switch: bool,
}

pub fn show(state: &mut State, marks: &mut Marks, ui: &mut Ui) {
    section(ui, "Segmented controls", |ui| {
        let tap = if ui.ctx.input.touch { "Tap" } else { "Click" };
        hint(ui, &format!("{tap} a segment, or drag the selection. It lifts into a lens on the way."));
        let library = ui.segmented(&mut state.library, &["For You", "Library"]);
        marks.set("segmented control", library.rect);
        ui.segmented(&mut state.period, &["Day", "Week", "Month", "Year"]);
        ui.add(Segmented::new(&mut state.filter, &["All", "Invitations", "Photos", "Files", "Links"]).fit());
    });

    section(ui, "Tab bar", |ui| {
        hint(ui, "Drag across the bar. The selection lifts into a clear blob that stands out from it.");
        let space = ui.allocate(vec2(ui.available_width(), 96.0));
        // Centered in a narrow section, as on a phone; at the left otherwise.
        let x = (space.min.x + 230.0).min(space.center().x);
        let center = vec2(x, space.center().y);
        // Part of the page: it scrolls and fades with it, and the floating
        // bars stay above it. Out of view it is not drawn.
        let bar = Rect::from_center_size(center, vec2(325.0, 62.0));
        if ui.clip.intersects(&bar) {
            TabBar::new(&mut state.tab, &TABS).max_width(space.width()).show_in(
                ui,
                Id::new("demo tab bar"),
                center,
            );
        }
        marks.set("tab bar", bar);
    });

    section(ui, "On a glass panel", |ui| {
        hint(ui, "Controls take their colors from the glass below them.");
        let material = ui.ctx.theme.thick;
        ui.glass_panel(material, |ui| {
            ui.segmented(&mut state.on_glass_period, &["Day", "Week", "Month", "Year"]);
            ui.add(Slider::new(&mut state.on_glass_level, 0.0..=1.0));
            ui.toggle(&mut state.on_glass_switch, "Switch on glass");
        });
    });
}
