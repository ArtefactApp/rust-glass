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

#[test]
fn a_dragged_button_leans_and_stretches_only_so_far() {
    use rust_glass::widgets::press::PressEffect;
    let mut ctx = Context::new();
    let mut t = 0.0;
    let mut gel = None;
    // A regular button: rect takes x, y, width and height.
    let rest = rect(100.0, 100.0, 120.0, 36.0);
    let mut frame = |ctx: &mut Context, events: &[Event], gel: &mut Option<PressEffect>| {
        t += 1.0 / 120.0;
        ctx.begin_frame(vec2(800.0, 600.0), 1.0, t, events);
        region(ctx, "page", rect(0.0, 0.0, 800.0, 600.0), |ui| {
            let r = ui.interact(ui.make_id("button"), rest, Sense::Click);
            *gel = Some(PressEffect::update(ui.ctx, &r, 1.0));
        });
        ctx.end_frame();
    };
    // The jelliest style, dragged far across the screen.
    ctx.theme.motion = Some(MotionStyle::JELLY);
    frame(&mut ctx, &[], &mut gel);
    let at = rest.center();
    frame(&mut ctx, &[Event::PointerMoved(at), Event::PointerDown], &mut gel);
    // Held still, it swells; that is the press, not the drag.
    for _ in 0..60 {
        frame(&mut ctx, &[], &mut gel);
    }
    let still = gel.unwrap().rect;
    for i in 1..=60 {
        frame(&mut ctx, &[Event::PointerMoved(at + vec2(8.0 * i as f32, 4.0 * i as f32))], &mut gel);
    }
    let g = gel.unwrap();
    let grown = vec2(g.rect.width() / still.width(), g.rect.height() / still.height());
    let lean = g.rect.center() - rest.center();
    // Dragging far stretches it a tenth at most, at the jelliest style.
    assert!(grown.x < 1.1 && grown.y < 1.1, "stretched by {grown:?} beyond the press");
    assert!(lean.x.abs() <= 12.01 && lean.y.abs() <= 12.01, "leaned {lean:?} towards a finger far away");
}
