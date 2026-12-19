//! A finger on a slider in a page that scrolls: up or down it scrolls the
//! page and leaves the value alone; sideways it slides; a tap sets the value.

use rust_glass::input::Event;
use rust_glass::prelude::*;
use rust_glass::widgets::panel::region;

struct Rig {
    ctx: Context,
    t: f64,
    value: f32,
    /// Where the slider is on screen.
    slider: Rect,
}

impl Rig {
    fn new() -> Self {
        let mut r = Rig { ctx: Context::new(), t: 0.0, value: 0.5, slider: Rect::NOTHING };
        for _ in 0..3 {
            r.frame(&[]);
        }
        r
    }

    fn frame(&mut self, events: &[Event]) {
        self.t += 1.0 / 60.0;
        self.ctx.begin_frame(vec2(360.0, 640.0), 1.0, self.t, events);
        let (value, slider) = (&mut self.value, &mut self.slider);
        region(&mut self.ctx, "page", rect(0.0, 0.0, 360.0, 640.0), |ui| {
            ScrollArea::new().show(ui, |ui| {
                for _ in 0..4 {
                    ui.label("Row");
                }
                *slider = ui.add(Slider::new(value, 0.0..=1.0).width(300.0)).rect;
                for _ in 0..60 {
                    ui.label("Row");
                }
            });
        });
        self.ctx.end_frame();
    }

    /// A finger goes down at `at`, moves by `by` in `steps` frames and lifts.
    fn swipe(&mut self, at: Vec2, by: Vec2, steps: usize) {
        self.frame(&[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown]);
        for i in 1..=steps {
            self.frame(&[Event::PointerMoved(at + by * (i as f32 / steps as f32))]);
        }
        self.frame(&[Event::PointerUp, Event::PointerLeft]);
        for _ in 0..30 {
            self.frame(&[]);
        }
    }
}

#[test]
fn a_finger_scrolling_over_a_slider_leaves_its_value_alone() {
    let mut r = Rig::new();
    let top = r.slider.min.y;
    // Beside the thumb, then up the page.
    let at = vec2(r.slider.min.x + 40.0, r.slider.center().y);
    r.swipe(at, vec2(6.0, -120.0), 8);
    assert_eq!(r.value, 0.5, "the value changed while scrolling");
    assert!(r.slider.min.y < top - 60.0, "the page did not scroll: {} then {}", top, r.slider.min.y);
}

#[test]
fn a_finger_sliding_sideways_moves_the_value() {
    let mut r = Rig::new();
    let top = r.slider.min.y;
    let at = r.slider.center();
    r.swipe(at, vec2(90.0, 4.0), 8);
    assert!(r.value > 0.7, "the value did not follow: {}", r.value);
    assert_eq!(r.slider.min.y, top, "the page scrolled");
}

#[test]
fn a_tap_beside_the_thumb_sets_the_value_there() {
    let mut r = Rig::new();
    let at = vec2(r.slider.min.x + 30.0, r.slider.center().y);
    r.swipe(at, Vec2::ZERO, 1);
    assert!(r.value < 0.15, "a tap near the start gave {}", r.value);
}
