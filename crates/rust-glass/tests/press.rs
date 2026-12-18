//! The glass press: long presses, quick taps and the beat of Back.

use rust_glass::input::Event;
use rust_glass::prelude::*;
use rust_glass::widgets::panel::region;

struct Rig {
    ctx: Context,
    t: f64,
}

impl Rig {
    fn new() -> Self {
        let mut r = Rig { ctx: Context::new(), t: 0.0 };
        for _ in 0..2 {
            r.frame(&[], |_| {});
        }
        r
    }
    /// A frame 1/120 s after the last with a long-pressable and a Back button.
    fn frame(&mut self, events: &[Event], mut seen: impl FnMut((Response, Response))) {
        self.t += 1.0 / 120.0;
        self.ctx.begin_frame(vec2(400.0, 300.0), 1.0, self.t, events);
        region(&mut self.ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
            let a = ui.add(Button::new("Hold").long_press());
            let b = ui.add(Button::new("Back").back_beat());
            seen((a, b));
        });
        self.ctx.end_frame();
    }
}

#[test]
fn a_long_press_reports_on_release_and_a_tap_still_clicks() {
    let mut rig = Rig::new();
    let at = vec2(20.0, 15.0);
    let (mut clicked, mut long) = (false, false);
    rig.frame(&[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown], |_| {});
    // Rest the finger for half a second.
    for _ in 0..60 {
        rig.frame(&[], |_| {});
    }
    rig.frame(&[Event::PointerUp], |(a, _)| {
        clicked |= a.clicked;
        long |= a.long_pressed;
    });
    assert!(long && !clicked, "long {long}, clicked {clicked}");

    let (mut clicked, mut long) = (false, false);
    for _ in 0..30 {
        rig.frame(&[], |_| {});
    }
    rig.frame(&[Event::PointerMoved(at), Event::PointerDown], |_| {});
    rig.frame(&[Event::PointerUp], |(a, _)| {
        clicked |= a.clicked;
        long |= a.long_pressed;
    });
    assert!(clicked && !long);
}

#[test]
fn back_clicks_one_beat_after_the_tap() {
    let mut rig = Rig::new();
    let at = vec2(20.0, 51.0);
    let mut when = None;
    rig.frame(&[Event::PointerMoved(at), Event::PointerDown], |_| {});
    let tapped = rig.t;
    rig.frame(&[Event::PointerUp], |_| {});
    for _ in 0..60 {
        rig.frame(&[], |(_, b)| {
            if b.clicked && when.is_none() {
                when = Some(0.0);
            }
        });
        if when == Some(0.0) {
            when = Some(rig.t - tapped);
        }
    }
    let after = when.expect("Back clicked");
    assert!((0.29..0.33).contains(&after), "clicked {after} s after the tap");
}
