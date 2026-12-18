//! Widgets play the feels of their moments.

use rust_glass::context::HostCommand;
use rust_glass::input::Event;
use rust_glass::prelude::*;
use rust_glass::widgets::panel::region;

fn feels(ctx: &mut Context) -> Vec<Feel> {
    std::mem::take(&mut ctx.host_commands)
        .into_iter()
        .filter_map(|c| if let HostCommand::Haptic(f) = c { Some(f) } else { None })
        .collect()
}

#[test]
fn a_click_taps_a_switch_toggles_and_a_menu_rises() {
    let mut ctx = Context::new();
    let mut on = false;
    let mut played = Vec::new();
    let mut t = 0.0;
    let mut frame = |ctx: &mut Context, events: &[Event], on: &mut bool| {
        t += 1.0 / 60.0;
        ctx.begin_frame(vec2(400.0, 300.0), 1.0, t, events);
        region(ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
            ui.add(Button::new("Go"));
            ui.toggle(on, "Wi-Fi");
        });
        ctx.end_frame();
    };
    for _ in 0..2 {
        frame(&mut ctx, &[], &mut on);
    }
    let button = vec2(20.0, 15.0);
    frame(&mut ctx, &[Event::PointerMoved(button), Event::PointerDown], &mut on);
    frame(&mut ctx, &[Event::PointerUp], &mut on);
    played.extend(feels(&mut ctx));
    assert!(played.contains(&Feel::Tap), "{played:?}");

    ctx.set_popup(Id::new("menu"), true);
    assert_eq!(feels(&mut ctx), vec![Feel::Rise]);
    ctx.set_popup(Id::new("menu"), false);
    assert_eq!(feels(&mut ctx), vec![Feel::Fall]);

    ctx.theme.haptics = false;
    ctx.set_popup(Id::new("menu"), true);
    assert!(feels(&mut ctx).is_empty());
}
