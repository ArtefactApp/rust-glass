//! The morph menu: a chosen row acts only once the menu has folded back.

use rust_glass::input::Event;
use rust_glass::prelude::*;
use rust_glass::widgets::panel::region;

#[test]
fn a_chosen_row_acts_after_the_fold_lands() {
    let mut ctx = Context::new();
    let mut t = 0.0;
    let mut picked_at = None;
    let mut chosen_at = None;
    let frame = |ctx: &mut Context, events: &[Event], t: f64, picked: &mut bool, open: &mut bool| {
        ctx.begin_frame(vec2(600.0, 500.0), 1.0, t, events);
        region(ctx, "page", rect(0.0, 0.0, 600.0, 500.0), |ui| {
            let r = MenuButton::new("Options").show(ui, |ui| {
                ui.add(MenuItem::new("First"));
                if ui.add(MenuItem::new("Second")).clicked {
                    *picked = true;
                }
            });
            *open = ui.ctx.popup_open(r.id);
        });
        ctx.end_frame();
    };
    let (mut picked, mut open) = (false, false);
    for _ in 0..2 {
        t += 1.0 / 120.0;
        frame(&mut ctx, &[], t, &mut picked, &mut open);
    }
    // Open the menu.
    let button = vec2(40.0, 18.0);
    t += 1.0 / 120.0;
    frame(&mut ctx, &[Event::PointerMoved(button), Event::PointerDown], t, &mut picked, &mut open);
    t += 1.0 / 120.0;
    frame(&mut ctx, &[Event::PointerUp], t, &mut picked, &mut open);
    t += 1.0 / 120.0;
    frame(&mut ctx, &[Event::PointerMoved(vec2(500.0, 450.0))], t, &mut picked, &mut open);
    assert!(open, "the menu opened");
    for _ in 0..240 {
        t += 1.0 / 120.0;
        frame(&mut ctx, &[], t, &mut picked, &mut open);
    }
    // The second row is the third 36 point row below the top of the menu,
    // which covers the button: about 8 + 36 + 2 + 18 points down.
    let row = vec2(80.0, 64.0);
    t += 1.0 / 120.0;
    frame(&mut ctx, &[Event::PointerMoved(row), Event::PointerDown], t, &mut picked, &mut open);
    t += 1.0 / 120.0;
    frame(&mut ctx, &[Event::PointerUp], t, &mut picked, &mut open);
    chosen_at = chosen_at.or(Some(t));
    assert!(!picked, "the action waits for the fold");
    assert!(!open, "the menu closes");
    for _ in 0..240 {
        t += 1.0 / 120.0;
        frame(&mut ctx, &[], t, &mut picked, &mut open);
        if picked && picked_at.is_none() {
            picked_at = Some(t);
        }
    }
    let after = picked_at.expect("the row acted") - chosen_at.unwrap();
    // Folded at morphChosen's pace: a few tenths of a second, not at once.
    assert!((0.1..0.8).contains(&after), "acted {after} s after the tap");
}

#[test]
fn the_color_picker_opens_and_stays_open() {
    let mut ctx = Context::new();
    let mut color = Color::BLUE;
    let mut t = 0.0;
    let mut open = false;
    let mut frame = |ctx: &mut Context, events: &[Event], open: &mut bool| {
        t += 1.0 / 120.0;
        ctx.begin_frame(vec2(600.0, 500.0), 1.0, t, events);
        region(ctx, "page", rect(0.0, 0.0, 600.0, 500.0), |ui| {
            let r = ui.add(ColorPicker::new(&mut color));
            *open = ui.ctx.popup_open(r.id);
        });
        ctx.end_frame();
    };
    for _ in 0..2 {
        frame(&mut ctx, &[], &mut open);
    }
    let swatch = vec2(23.0, 15.0);
    frame(&mut ctx, &[Event::Touch(true), Event::PointerMoved(swatch), Event::PointerDown], &mut open);
    frame(&mut ctx, &[Event::PointerUp, Event::PointerLeft], &mut open);
    for i in 0..120 {
        frame(&mut ctx, &[], &mut open);
        assert!(open, "closed again after {i} frames");
    }
}

#[test]
fn holding_anything_still_opens_its_context_menu() {
    let mut ctx = Context::new();
    let mut t = 0.0;
    let mut open = false;
    let mut frame = |ctx: &mut Context, events: &[Event], open: &mut bool| {
        t += 1.0 / 120.0;
        ctx.begin_frame(vec2(600.0, 500.0), 1.0, t, events);
        region(ctx, "page", rect(0.0, 0.0, 600.0, 500.0), |ui| {
            let card = rect(20.0, 20.0, 300.0, 120.0);
            let id = ui.make_id("card");
            let r = ui.interact(id, card, Sense::Click);
            context_menu(ui.ctx, &r, 200.0, |ui| {
                ui.add(MenuItem::new("Open"));
            });
            *open = ui.ctx.popup_open(id.with("ctx"));
        });
        ctx.end_frame();
    };
    frame(&mut ctx, &[], &mut open);
    let at = vec2(100.0, 60.0);
    frame(&mut ctx, &[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown], &mut open);
    for _ in 0..30 {
        frame(&mut ctx, &[], &mut open);
    }
    assert!(!open, "opened before a long press");
    for _ in 0..40 {
        frame(&mut ctx, &[], &mut open);
    }
    assert!(open, "a long press did not open it");
    frame(&mut ctx, &[Event::PointerUp, Event::PointerLeft], &mut open);
    for _ in 0..30 {
        frame(&mut ctx, &[], &mut open);
    }
    assert!(open, "letting go closed it");
}

#[test]
fn a_morph_opens_at_once_and_settles() {
    let mut ctx = Context::new();
    let mut color = Color::BLUE;
    let mut t = 0.0;
    let mut p = 0.0;
    let mut frame = |ctx: &mut Context, events: &[Event], p: &mut f32| {
        t += 1.0 / 120.0;
        ctx.begin_frame(vec2(600.0, 500.0), 1.0, t, events);
        region(ctx, "page", rect(0.0, 0.0, 600.0, 500.0), |ui| {
            let r = ui.add(ColorPicker::new(&mut color));
            *p = rust_glass::widgets::popup::popup_progress(ui.ctx, r.id);
        });
        ctx.end_frame();
    };
    for _ in 0..2 {
        frame(&mut ctx, &[], &mut p);
    }
    let swatch = vec2(23.0, 15.0);
    frame(&mut ctx, &[Event::Touch(true), Event::PointerMoved(swatch), Event::PointerDown], &mut p);
    frame(&mut ctx, &[Event::PointerUp, Event::PointerLeft], &mut p);
    // It sets off at once: no pause between the tap and the drop.
    frame(&mut ctx, &[], &mut p);
    frame(&mut ctx, &[], &mut p);
    assert!(p > 0.01, "still at {p} two frames after the tap");
    let mut last = p;
    let mut landed = None;
    let mut still = None;
    for i in 0..240 {
        frame(&mut ctx, &[], &mut p);
        if landed.is_none() {
            assert!(p >= last, "went back from {last} to {p} at frame {i}, before landing");
            if p >= 0.999 {
                landed = Some(i);
            }
        } else {
            // The landing gives a little, and no more.
            assert!(p > 0.99, "fell back to {p} at frame {i} after landing");
        }
        if landed.is_some() && p == 1.0 && last == 1.0 && still.is_none() {
            still = Some(i);
        }
        last = p;
    }
    let landed = landed.expect("never landed");
    assert!((12..75).contains(&landed), "landed after {landed} frames");
    let still = still.expect("never came to rest");
    assert!(still < 150, "still moving {still} frames after the tap");
    assert_eq!(p, 1.0, "moved after coming to rest");
}
