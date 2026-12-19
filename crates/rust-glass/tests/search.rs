//! The search button opens into a bar that takes the keyboard; Back closes it
//! before anything behind it sees Back, and clears the query.

use rust_glass::input::{Event, Key};
use rust_glass::prelude::*;
use rust_glass::widgets::panel::region;

struct Rig {
    ctx: Context,
    t: f64,
    query: String,
    open: bool,
    submitted: bool,
    rect: Rect,
    /// Back reached the screen behind the search.
    back_behind: bool,
}

impl Rig {
    fn frame(&mut self, events: &[Event]) {
        self.t += 1.0 / 60.0;
        self.ctx.begin_frame(vec2(400.0, 300.0), 1.0, self.t, events);
        let query = &mut self.query;
        let mut out = None;
        region(&mut self.ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
            out = Some(SearchButton::new(query).show(ui));
        });
        let r = out.unwrap();
        (self.open, self.submitted, self.rect) = (r.open, r.submitted, r.response.rect);
        // What the search did not take reaches the screen behind it.
        if self.ctx.input.take_key(Key::Escape) {
            self.back_behind = true;
        }
        self.ctx.end_frame();
    }

    fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(&[]);
        }
    }
}

#[test]
fn the_search_button_opens_takes_text_and_back_closes_it() {
    let mut r = Rig {
        ctx: Context::new(),
        t: 0.0,
        query: String::new(),
        open: false,
        submitted: false,
        rect: Rect::NOTHING,
        back_behind: false,
    };
    r.wait(2);
    let button = r.rect;
    assert!(button.width() < 40.0, "a round button at rest");
    r.frame(&[Event::Touch(true), Event::PointerMoved(button.center()), Event::PointerDown]);
    r.frame(&[Event::PointerUp, Event::PointerLeft]);
    r.wait(60);
    assert!(r.open, "it opened");
    assert!(r.rect.width() > 250.0, "into a bar: {}", r.rect.width());
    r.frame(&[Event::Text("glass".into())]);
    assert_eq!(r.query, "glass", "the field has the keyboard");
    r.frame(&[Event::Key(Key::Enter)]);
    assert!(r.submitted, "Enter submits");
    // Enter let go of the keyboard; a tap on the bar takes it back.
    let bar = vec2(button.min.x + 100.0, button.center().y);
    r.frame(&[Event::PointerMoved(bar), Event::PointerDown]);
    r.frame(&[Event::PointerUp, Event::PointerLeft]);
    r.frame(&[Event::Key(Key::Escape)]);
    assert!(!r.back_behind, "Back closed the screen behind the search");
    assert!(r.query.is_empty(), "closing clears the query");
    r.wait(60);
    assert!(!r.open, "it closed");
    assert!(r.rect.width() < 40.0, "back into the button: {}", r.rect.width());
    r.frame(&[Event::Key(Key::Escape)]);
    assert!(r.back_behind, "closed, Back goes to the screen behind");
}
