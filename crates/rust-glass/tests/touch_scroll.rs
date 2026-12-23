//! A finger that scrolls a page from over a text field or a search button
//! scrolls it: the field takes no focus and the button does not open. A tap
//! still does both.

use rust_glass::input::Event;
use rust_glass::prelude::*;
use rust_glass::widgets::panel::region;
use rust_glass::widgets::press::PressEffect;

#[derive(Default)]
struct Seen {
    focused: bool,
    open: bool,
}

/// Runs a page with a field at y 20..56 and a search button at y 76..112,
/// both in a long page that scrolls, through `events_per_frame`.
fn run(events_per_frame: &[&[Event]]) -> Seen {
    let mut ctx = Context::new();
    let (mut text, mut query) = (String::new(), String::new());
    let mut seen = Seen::default();
    let mut t = 0.0;
    let mut frame = |ctx: &mut Context, events: &[Event], seen: &mut Seen| {
        t += 1.0 / 60.0;
        ctx.begin_frame(vec2(360.0, 640.0), 1.0, t, events);
        region(ctx, "page", rect(0.0, 0.0, 360.0, 640.0), |ui| {
            ScrollArea::new().show(ui, |ui| {
                ui.space(20.0);
                let r = ui.add(TextEdit::new(&mut text));
                seen.focused = r.focused;
                ui.space(20.0);
                seen.open = SearchButton::new(&mut query).show(ui).open;
                for _ in 0..40 {
                    ui.label("Row");
                }
            });
        });
        ctx.end_frame();
    };
    for _ in 0..3 {
        frame(&mut ctx, &[], &mut seen);
    }
    for events in events_per_frame {
        frame(&mut ctx, events, &mut seen);
    }
    for _ in 0..3 {
        frame(&mut ctx, &[], &mut seen);
    }
    seen
}

/// A finger that goes down at `at` and moves up 120 points, then lifts.
fn scroll_from(at: Vec2) -> Seen {
    let mut frames: Vec<Vec<Event>> =
        vec![vec![Event::Touch(true), Event::PointerMoved(at), Event::PointerDown]];
    for k in 1..=12 {
        frames.push(vec![Event::PointerMoved(at - vec2(0.0, 10.0 * k as f32))]);
    }
    frames.push(vec![Event::PointerUp, Event::PointerLeft]);
    let refs: Vec<&[Event]> = frames.iter().map(|f| f.as_slice()).collect();
    run(&refs)
}

fn tap(at: Vec2) -> Seen {
    run(&[
        &[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown],
        &[Event::PointerUp, Event::PointerLeft],
    ])
}

#[test]
fn scrolling_from_a_text_field_does_not_focus_it() {
    assert!(!scroll_from(vec2(100.0, 38.0)).focused);
    assert!(tap(vec2(100.0, 38.0)).focused, "a tap focuses it");
}

#[test]
fn scrolling_from_a_search_button_does_not_open_it() {
    assert!(!scroll_from(vec2(18.0, 94.0)).open);
    assert!(tap(vec2(18.0, 94.0)).open, "a tap opens it");
}

/// The search button in a row inside a card, as the Buttons page has it,
/// under a quick flick: two long moves and the finger is gone.
#[test]
fn a_flick_from_a_search_button_in_a_card_does_not_open_it() {
    let run = |frames: &[&[Event]]| -> bool {
        let mut ctx = Context::new();
        let mut query = String::new();
        let mut open = false;
        let mut t = 0.0;
        let all: Vec<&[Event]> = [&[][..], &[], &[]]
            .into_iter()
            .chain(frames.iter().copied())
            .chain([&[][..], &[], &[]])
            .collect();
        for events in all {
            t += 1.0 / 60.0;
            ctx.begin_frame(vec2(360.0, 640.0), 1.0, t, events);
            region(&mut ctx, "page", rect(0.0, 0.0, 360.0, 640.0), |ui| {
                ScrollArea::new().show(ui, |ui| {
                    ui.space(40.0);
                    ui.card(|ui| {
                        ui.label("The magnifier turns into a search bar.");
                        ui.horizontal(|ui| open = SearchButton::new(&mut query).show(ui).open);
                    });
                    for _ in 0..40 {
                        ui.label("Row");
                    }
                });
            });
            ctx.end_frame();
        }
        open
    };
    // The button sits at about (18 + 18, 40 + 16 + 20 + 18).
    let at = vec2(36.0, 96.0);
    let flick: &[&[Event]] = &[
        &[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown],
        &[Event::PointerMoved(at - vec2(0.0, 60.0))],
        &[Event::PointerMoved(at - vec2(0.0, 140.0)), Event::PointerUp, Event::PointerLeft],
    ];
    assert!(!run(flick), "a flick scrolls");
    let tap: &[&[Event]] = &[
        &[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown],
        &[Event::PointerUp, Event::PointerLeft],
    ];
    assert!(run(tap), "a tap opens it");
}

/// How far a control swells under `frames`, at its widest.
fn swell(frames: &[&[Event]]) -> f32 {
    let mut ctx = Context::new();
    let mut widest: f32 = 0.0;
    let mut t = 0.0;
    let all: Vec<&[Event]> =
        [&[][..], &[], &[]].into_iter().chain(frames.iter().copied()).chain([&[][..]; 30]).collect();
    for events in all {
        t += 1.0 / 120.0;
        ctx.begin_frame(vec2(360.0, 640.0), 1.0, t, events);
        region(&mut ctx, "page", rect(0.0, 0.0, 360.0, 640.0), |ui| {
            ScrollArea::new().show(ui, |ui| {
                let r = ui.allocate_response(vec2(120.0, 44.0), Sense::Click);
                let gel = PressEffect::update(ui.ctx, &r, 1.0);
                widest = widest.max(gel.rect.width() - r.rect.width());
                for _ in 0..40 {
                    ui.label("Row");
                }
            });
        });
        ctx.end_frame();
    }
    widest
}

#[test]
fn a_scroll_from_a_button_does_not_play_its_press() {
    let at = vec2(60.0, 22.0);
    let mut scroll: Vec<Vec<Event>> =
        vec![vec![Event::Touch(true), Event::PointerMoved(at), Event::PointerDown]];
    for k in 1..=12 {
        scroll.push(vec![Event::PointerMoved(at + vec2(0.0, 6.0 * k as f32))]);
    }
    scroll.push(vec![Event::PointerUp, Event::PointerLeft]);
    let scroll: Vec<&[Event]> = scroll.iter().map(|f| f.as_slice()).collect();
    let tap: &[&[Event]] = &[
        &[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown],
        &[Event::PointerUp, Event::PointerLeft],
    ];
    let (scrolled, tapped) = (swell(&scroll), swell(tap));
    assert!(tapped > 1.0, "a tap swells the control: {tapped}");
    assert!(scrolled < tapped * 0.5, "a scroll barely does: {scrolled} against {tapped}");
}
