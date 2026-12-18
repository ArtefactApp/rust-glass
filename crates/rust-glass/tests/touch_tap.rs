//! A quick tap on a touch screen clicks a button inside nested scroll areas.

use rust_glass::input::Event;
use rust_glass::prelude::*;
use rust_glass::widgets::panel::region;

fn run(events_per_frame: &[&[Event]]) -> bool {
    let mut ctx = Context::new();
    let mut clicked = false;
    let mut t = 0.0;
    let mut frame = |ctx: &mut Context, events: &[Event], clicked: &mut bool| {
        t += 1.0 / 60.0;
        ctx.begin_frame(vec2(360.0, 640.0), 1.0, t, events);
        region(ctx, "page", rect(0.0, 0.0, 360.0, 640.0), |ui| {
            ScrollArea::new().show(ui, |ui| {
                ui.label("Title");
                ScrollArea::horizontal().id("row").height(48.0).show(ui, |ui| {
                    *clicked |= ui.add(Button::new("Tap")).clicked();
                    ui.add(Button::new("Another long button"));
                    ui.add(Button::new("And one more long button"));
                    ui.add(Button::new("And the last long button"));
                });
                for _ in 0..30 {
                    ui.label("Row");
                }
            });
        });
        ctx.end_frame();
    };
    for _ in 0..3 {
        frame(&mut ctx, &[], &mut clicked);
    }
    for events in events_per_frame {
        frame(&mut ctx, events, &mut clicked);
    }
    for _ in 0..3 {
        frame(&mut ctx, &[], &mut clicked);
    }
    clicked
}

#[test]
fn a_tap_in_one_frame_clicks_inside_nested_scroll_areas() {
    let at = vec2(25.0, 45.0);
    let slow: &[&[Event]] = &[
        &[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown],
        &[Event::PointerUp, Event::PointerLeft],
    ];
    assert!(run(slow), "a tap over two frames");
    let quick: &[&[Event]] = &[&[
        Event::Touch(true),
        Event::PointerMoved(at),
        Event::PointerDown,
        Event::PointerUp,
        Event::PointerLeft,
    ]];
    assert!(run(quick), "a tap within one frame");
}
