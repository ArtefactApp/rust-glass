use rust_glass::prelude::*;

use super::{inset_separator, section};

/// Where the text of a row starts, after the icon: the hairlines between rows
/// start there, as on iOS.
const TEXT_AT: f32 = 40.0;

pub struct State {
    airplane_mode: bool,
    wifi: bool,
    bluetooth: bool,
    volume: f32,
    text_size: i32,
}

impl Default for State {
    fn default() -> Self {
        Self { airplane_mode: false, wifi: true, bluetooth: true, volume: 0.6, text_size: 3 }
    }
}

pub fn show(state: &mut State, ui: &mut Ui) {
    section(ui, "General", |ui| {
        ui.spacing = 4.0;
        SettingsRow::new("Airplane Mode").icon(Icon::Plane, Color::ORANGE).show(ui, |ui| {
            ui.add(Toggle::new(&mut state.airplane_mode));
        });
        inset_separator(ui, TEXT_AT);
        SettingsRow::new("Wi-Fi").icon(Icon::Wifi, Color::BLUE).show(ui, |ui| {
            ui.add(Toggle::new(&mut state.wifi));
        });
        inset_separator(ui, TEXT_AT);
        SettingsRow::new("Bluetooth").icon(Icon::Bluetooth, Color::BLUE).show(ui, |ui| {
            ui.add(Toggle::new(&mut state.bluetooth));
        });
        inset_separator(ui, TEXT_AT);
        // As wide as the row leaves beside the icon and the title, up to 180
        // points: on a phone 180 runs past the margin.
        let title = ui.ctx.measure("Volume", ui.ctx.theme.body_size, Weight::Regular).x;
        let width = (ui.available_width() - TEXT_AT - title - 16.0).clamp(80.0, 180.0);
        SettingsRow::new("Volume").icon(Icon::Volume, Color::PINK).show(ui, |ui| {
            ui.add(Slider::new(&mut state.volume, 0.0..=1.0).width(width).tint(Color::PINK));
        });
        inset_separator(ui, TEXT_AT);
        SettingsRow::new("Text Size").icon(Icon::Sun, Color::INDIGO).show(ui, |ui| {
            ui.add(Stepper::new(&mut state.text_size, 0..=10));
        });
    });

    // These rows change the real theme of the showcase.
    section(ui, "Liquid Glass", |ui| {
        let mut experimental = ui.ctx.theme.experimental_glass;
        SettingsRow::new("Experimental liquid glass").icon(Icon::Drop, Color::BLUE).show(ui, |ui| {
            ui.add(Toggle::new(&mut experimental));
        });
        ui.ctx.theme.experimental_glass = experimental;
        if experimental {
            // Clear to tinted, as iOS 27's Liquid Glass setting.
            let mut tint = ui.ctx.theme.experimental_tint;
            ui.horizontal(|ui| {
                let style = TextStyle::new(ui.ctx.theme.caption_size);
                let right = ui.layout_text("Tinted", &style).size.x;
                ui.caption("Clear");
                let width = (ui.available_width() - right - ui.spacing).max(40.0);
                ui.add(Slider::new(&mut tint, 0.0..=1.0).width(width));
                ui.caption("Tinted");
            });
            ui.ctx.theme.experimental_tint = tint;
            // How far its edge bends, and how thick it looks.
            let mut bend = ui.ctx.theme.experimental_refraction;
            let mut depth = ui.ctx.theme.experimental_depth;
            for (name, v) in [("Refraction", &mut bend), ("Thickness", &mut depth)] {
                ui.horizontal(|ui| {
                    ui.vertical(84.0, |ui| ui.caption(name));
                    let width = (ui.available_width()).max(40.0);
                    ui.add(Slider::new(v, 0.0..=2.0).width(width));
                });
            }
            ui.ctx.theme.experimental_refraction = bend;
            ui.ctx.theme.experimental_depth = depth;
        }
        ui.caption("The glass every control, bar and sheet is made of. Lite draws fastest.");
        // The style in use is lit; none is when it was tuned in the Material Lab.
        let styles = !ui.ctx.theme.experimental_glass;
        ui.add_enabled(styles, |ui| {
            ui.horizontal(|ui| {
                for (name, style) in GlassStyle::PRESETS {
                    let on = ui.ctx.theme.glass_style == style;
                    let button =
                        if on { Button::new(name).small().prominent() } else { Button::new(name).small() };
                    if ui.add(button).clicked() {
                        ui.ctx.theme.glass_style = style;
                    }
                }
            });
        });
    });
    let mut theme = ui.ctx.theme.clone();
    section(ui, "Accessibility", |ui| {
        ui.spacing = 4.0;
        SettingsRow::new("Reduce Transparency").icon(Icon::Eye, Color::BLUE).show(ui, |ui| {
            ui.add(Toggle::new(&mut theme.reduce_transparency));
        });
        inset_separator(ui, TEXT_AT);
        SettingsRow::new("Reduce Motion").icon(Icon::Flash, Color::GREEN).show(ui, |ui| {
            ui.add(Toggle::new(&mut theme.reduce_motion));
        });
        inset_separator(ui, TEXT_AT);
        SettingsRow::new("Increase Contrast").icon(Icon::Moon, Color::gray(0.35)).show(ui, |ui| {
            ui.add(Toggle::new(&mut theme.increase_contrast));
        });
        inset_separator(ui, TEXT_AT);
        SettingsRow::new("Adapt Glass to Background").icon(Icon::Drop, Color::TEAL).show(ui, |ui| {
            ui.add(Toggle::new(&mut theme.adaptive));
        });
    });
    ui.ctx.theme = theme;
}
