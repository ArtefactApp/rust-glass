//! Two fingers pinch a canvas inside a page that scrolls: the pinch takes
//! the press from the widget under the first finger and from the page, and
//! ends when a finger lifts. One finger works as it always did, the wheel
//! with ctrl zooms the canvas, and a row held still for a long press can be
//! dragged instead of scrolling the page.

use rust_glass::context::{Pinch, PinchPhase};
use rust_glass::input::{Event, Modifiers, TouchPhase};
use rust_glass::prelude::*;
use rust_glass::widgets::panel::region;

/// What the page saw in one frame.
#[derive(Clone, Debug, Default)]
struct Seen {
    pinch: Option<Pinch>,
    /// Top of the canvas on screen: it moves when the page scrolls.
    canvas_top: f32,
    clicked: bool,
    canvas_held: bool,
    row_claimed: bool,
    row_claim_frame: bool,
    row_delta: Vec2,
    row_clicked: bool,
}

/// A page that scrolls, with a canvas at y 20..320 that pinches and drags,
/// and below it a row at y 340..384 that can be picked up with a long press.
struct Page {
    ctx: Context,
    t: f64,
}

impl Page {
    fn new() -> Self {
        let mut p = Self { ctx: Context::new(), t: 0.0 };
        for _ in 0..3 {
            p.frame(&[]);
        }
        p
    }

    fn frame_after(&mut self, dt: f64, events: &[Event]) -> Seen {
        self.t += dt;
        let ctx = &mut self.ctx;
        ctx.begin_frame(vec2(360.0, 640.0), 1.0, self.t, events);
        let mut seen = Seen::default();
        region(ctx, "page", rect(0.0, 0.0, 360.0, 640.0), |ui| {
            ScrollArea::new().show(ui, |ui| {
                ui.space(20.0);
                let canvas = ui.allocate(vec2(300.0, 300.0));
                seen.canvas_top = canvas.min.y;
                let id = ui.make_id("canvas");
                let r = ui.interact(id, canvas, Sense::Click);
                seen.clicked = r.clicked;
                seen.canvas_held = r.held;
                seen.pinch = ui.pinch(id, canvas);
                ui.space(20.0);
                let row = ui.allocate(vec2(300.0, 44.0));
                let row_id = ui.make_id("row");
                let r = ui.interact(row_id, row, Sense::Click);
                seen.row_claim_frame = ui.ctx.claim_after_long_press(&r);
                seen.row_claimed = ui.ctx.is_claimed(row_id);
                seen.row_delta = r.delta;
                seen.row_clicked = r.clicked;
                for _ in 0..40 {
                    ui.label("Row");
                }
            });
        });
        ctx.end_frame();
        seen
    }

    fn frame(&mut self, events: &[Event]) -> Seen {
        self.frame_after(1.0 / 60.0, events)
    }
}

/// The events the window host sends for a finger. The first finger down
/// also drives the pointer.
fn down(id: u64, at: Vec2, primary: bool) -> Vec<Event> {
    let mut e = Vec::new();
    if primary {
        e.extend([Event::Touch(true), Event::PointerMoved(at), Event::PointerDown]);
    }
    e.push(Event::Finger { id, phase: TouchPhase::Started, pos: at });
    e
}

fn moved(id: u64, at: Vec2, primary: bool) -> Vec<Event> {
    let mut e = Vec::new();
    if primary {
        e.push(Event::PointerMoved(at));
    }
    e.push(Event::Finger { id, phase: TouchPhase::Moved, pos: at });
    e
}

fn up(id: u64, at: Vec2, primary: bool) -> Vec<Event> {
    let mut e = Vec::new();
    if primary {
        e.extend([Event::PointerMoved(at), Event::PointerUp, Event::PointerLeft]);
    }
    e.push(Event::Finger { id, phase: TouchPhase::Ended, pos: at });
    e
}

#[test]
fn two_fingers_pinch_the_canvas_and_not_the_page() {
    let mut page = Page::new();
    let top = page.frame(&[]).canvas_top;
    let (a, b) = (vec2(150.0, 150.0), vec2(170.0, 170.0));
    let s = page.frame(&down(0, a, true));
    assert!(s.pinch.is_none() && s.canvas_held, "one finger presses the canvas");
    let s = page.frame(&down(1, b, false));
    let p = s.pinch.expect("the second finger starts a pinch");
    assert_eq!(p.phase, PinchPhase::Started);
    assert!(p.touch && p.scale_delta == 1.0);
    assert!(!s.canvas_held, "the pinch takes the press");

    // Spread apart and drift down: the page must not scroll.
    let mut scale = 1.0;
    let mut pan = Vec2::ZERO;
    for k in 1..=10 {
        let d = 3.0 * k as f32;
        let mut e = moved(0, a - vec2(d, d) + vec2(0.0, 2.0 * k as f32), true);
        e.extend(moved(1, b + vec2(d, d) + vec2(0.0, 2.0 * k as f32), false));
        let s = page.frame(&e);
        let p = s.pinch.expect("pinching");
        assert_eq!(p.phase, PinchPhase::Moved);
        scale *= p.scale_delta;
        pan += p.pan_delta;
        assert_eq!(s.canvas_top, top, "the page does not scroll under a pinch");
    }
    // From 20 * sqrt 2 apart to 80 * sqrt 2.
    assert!((scale - 4.0).abs() < 1e-3, "scale {scale}");
    assert!((pan - vec2(0.0, 20.0)).length() < 1e-3, "pan {pan:?}");

    // The second finger lifts: the pinch ends there.
    let s = page.frame(&up(1, b + vec2(30.0, 50.0), false));
    assert_eq!(s.pinch.map(|p| p.phase), Some(PinchPhase::Ended));
    // The first finger moves on alone: no pinch, no scroll, no press.
    let s = page.frame(&moved(0, a + vec2(0.0, -80.0), true));
    assert!(s.pinch.is_none());
    assert!(!s.canvas_held);
    let s = page.frame(&up(0, a + vec2(0.0, -90.0), true));
    assert!(!s.clicked, "a pinch does not click");
    for _ in 0..30 {
        assert_eq!(page.frame(&[]).canvas_top, top, "nor throw the page");
    }
}

#[test]
fn a_cancelled_finger_ends_the_pinch() {
    let mut page = Page::new();
    let (a, b) = (vec2(150.0, 150.0), vec2(200.0, 150.0));
    page.frame(&down(0, a, true));
    page.frame(&down(1, b, false));
    let s = page.frame(&[Event::Finger { id: 1, phase: TouchPhase::Cancelled, pos: Vec2::ZERO }]);
    let p = s.pinch.expect("the end is delivered");
    assert_eq!(p.phase, PinchPhase::Ended);
    assert_eq!(p.scale_delta, 1.0);
    assert!(page.frame(&[]).pinch.is_none());
}

#[test]
fn one_finger_taps_and_scrolls_as_before() {
    // The same gestures with and without the finger events the host now
    // sends: everything a widget sees is the same.
    let run = |with_fingers: bool| {
        let mut page = Page::new();
        let keep = |e: Vec<Event>| -> Vec<Event> {
            e.into_iter().filter(|e| with_fingers || !matches!(e, Event::Finger { .. })).collect()
        };
        let mut log = Vec::new();
        // A tap on the canvas.
        let at = vec2(100.0, 100.0);
        log.push(page.frame(&keep(down(0, at, true))).clicked);
        log.push(page.frame(&keep(up(0, at, true))).clicked);
        // A scroll and a throw.
        page.frame(&keep(down(3, at, true)));
        let mut tops = Vec::new();
        for k in 1..=8 {
            tops.push(page.frame(&keep(moved(3, at - vec2(0.0, 12.0 * k as f32), true))).canvas_top);
        }
        page.frame(&keep(up(3, at - vec2(0.0, 100.0), true)));
        for _ in 0..20 {
            tops.push(page.frame(&[]).canvas_top);
        }
        (log, tops)
    };
    let (taps, tops) = run(true);
    assert_eq!(taps, vec![false, true], "a tap clicks");
    assert!(tops[7] < tops[0] - 50.0, "the finger scrolls the page: {tops:?}");
    assert_eq!(run(false), (taps, tops));
}

#[test]
fn ctrl_and_the_wheel_zoom_the_canvas_and_do_not_scroll() {
    let mut page = Page::new();
    let top = page.frame(&[]).canvas_top;
    let at = vec2(150.0, 150.0);
    page.frame(&[Event::PointerMoved(at)]);
    let ctrl = Modifiers { ctrl: true, command: !cfg!(target_os = "macos"), ..Default::default() };
    let s = page.frame(&[Event::Modifiers(ctrl), Event::Scroll(vec2(0.0, 56.0))]);
    let p = s.pinch.expect("ctrl and the wheel zoom");
    assert!(!p.touch && p.scale_delta > 1.05 && p.scale_delta < 1.15, "{}", p.scale_delta);
    assert_eq!(p.center, at);
    let s = page.frame(&[Event::Scroll(vec2(0.0, -56.0))]);
    assert!(s.pinch.unwrap().scale_delta < 1.0, "the wheel back zooms out");
    page.frame(&[]);
    assert_eq!(page.frame(&[]).canvas_top, top, "the page did not scroll");

    // A touchpad's pinch zooms too.
    let s = page.frame(&[Event::Modifiers(Modifiers::default()), Event::Zoom(1.25)]);
    assert_eq!(s.pinch.map(|p| p.scale_delta), Some(1.25));

    // Without ctrl the wheel scrolls the page and does not zoom.
    let s = page.frame(&[Event::Scroll(vec2(0.0, -56.0))]);
    assert!(s.pinch.is_none());
    let mut moved = false;
    for _ in 0..30 {
        moved |= page.frame(&[]).canvas_top < top - 10.0;
    }
    assert!(moved, "the wheel scrolls");
}

#[test]
fn a_long_press_claims_the_row_from_the_page() {
    let at = vec2(100.0, 360.0);
    // Held still past the long press, then dragged up.
    let mut page = Page::new();
    let top = page.frame(&[]).canvas_top;
    page.frame(&down(0, at, true));
    let mut claimed_in = None;
    for k in 0..40 {
        let s = page.frame(&[]);
        if s.row_claim_frame {
            claimed_in = Some(k);
            break;
        }
    }
    let k = claimed_in.expect("the long press claims the row");
    assert!((20..=27).contains(&k), "after about 0.4 s, not {k} frames");
    let mut moved = Vec2::ZERO;
    for k in 1..=10 {
        let s = page.frame(&moved_primary(at - vec2(0.0, 10.0 * k as f32)));
        assert!(s.row_claimed);
        moved += s.row_delta;
        assert_eq!(s.canvas_top, top, "the page does not scroll");
    }
    assert_eq!(moved, vec2(0.0, -100.0), "the row gets the movement");
    // A second finger does not pinch while the row is held.
    assert!(page.frame(&down(1, vec2(150.0, 150.0), false)).pinch.is_none());
    let s = page.frame(&up(0, at - vec2(0.0, 100.0), true));
    assert!(!s.row_clicked, "dropping the row is not a click");
    assert!(!page.frame(&[]).row_claimed);

    // Moved at once, the same finger scrolls the page and claims nothing.
    let mut page = Page::new();
    page.frame(&down(0, at, true));
    let mut claimed = false;
    for k in 1..=10 {
        claimed |= page.frame(&moved_primary(at - vec2(0.0, 10.0 * k as f32))).row_claimed;
    }
    for _ in 0..30 {
        claimed |= page.frame(&[]).row_claimed;
    }
    assert!(!claimed);
    assert!(page.frame(&[]).canvas_top < top - 50.0, "it scrolled");
}

fn moved_primary(at: Vec2) -> Vec<Event> {
    moved(0, at, true)
}
