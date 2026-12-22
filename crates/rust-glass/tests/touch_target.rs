//! On a touch screen a control smaller than a finger reacts a little beyond
//! its edges, as far as 44 points around its center. Where such areas
//! overlap, the control nearest to the finger wins; a control the finger is
//! really on, above it or later in its layer, still comes first.

use rust_glass::context::MIN_TOUCH_TARGET;
use rust_glass::input::Event;
use rust_glass::prelude::*;

type Draw<'a> = &'a dyn Fn(&mut Context, &mut Vec<&'static str>);

/// Taps at `at`, with a finger or a mouse, over what `draw` shows every
/// frame, and returns the names that were clicked.
fn tap(touch: bool, at: Vec2, draw: Draw) -> Vec<&'static str> {
    let mut ctx = Context::new();
    let mut clicked = Vec::new();
    let mut t = 0.0;
    let mut frame = |ctx: &mut Context, events: &[Event], clicked: &mut Vec<&'static str>| {
        t += 1.0 / 60.0;
        ctx.begin_frame(vec2(400.0, 300.0), 1.0, t, events);
        draw(ctx, clicked);
        ctx.end_frame();
    };
    frame(&mut ctx, &[Event::Touch(touch)], &mut clicked);
    frame(&mut ctx, &[], &mut clicked);
    frame(&mut ctx, &[Event::PointerMoved(at)], &mut clicked);
    frame(&mut ctx, &[Event::PointerDown], &mut clicked);
    frame(&mut ctx, &[Event::PointerUp], &mut clicked);
    frame(&mut ctx, &[], &mut clicked);
    clicked
}

fn button(ctx: &mut Context, layer: usize, name: &'static str, r: Rect, clicked: &mut Vec<&'static str>) {
    if ctx.interact(Id::new(name), r, Rect::EVERYTHING, layer, Sense::Click).clicked {
        clicked.push(name);
    }
}

#[test]
fn a_small_control_reacts_around_its_edges_to_a_finger_only() {
    let small = rect(100.0, 100.0, 20.0, 20.0);
    let draw = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let layer = ctx.layer(Id::new("page"), Order::Content);
        button(ctx, layer, "small", small, clicked);
    };
    // 5 points left of it, within the 44 point reach around its center.
    let near = vec2(95.0, 110.0);
    assert_eq!(tap(true, near, &draw), ["small"], "a finger beside it");
    assert!(tap(false, near, &draw).is_empty(), "a mouse has to hit it");
    // The reach stops at 44 points: 12 points from the edge is out of it.
    assert!(tap(true, vec2(87.0, 110.0), &draw).is_empty(), "past the reach");
    assert_eq!(tap(true, vec2(110.0, 110.0), &draw), ["small"], "on it");
    // Above and below it too.
    assert_eq!(tap(true, vec2(110.0, 128.0), &draw), ["small"], "below it");
}

#[test]
fn the_rectangle_of_the_response_stays_what_was_given() {
    let mut ctx = Context::new();
    ctx.begin_frame(vec2(400.0, 300.0), 1.0, 0.0, &[Event::Touch(true)]);
    let layer = ctx.layer(Id::new("page"), Order::Content);
    let r = rect(100.0, 100.0, 20.0, 20.0);
    let res = ctx.interact(Id::new("small"), r, Rect::EVERYTHING, layer, Sense::Click);
    assert_eq!(res.rect, r);
    assert_eq!(MIN_TOUCH_TARGET, 44.0);
}

#[test]
fn where_two_reaches_overlap_the_nearer_control_wins() {
    let draw = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let layer = ctx.layer(Id::new("page"), Order::Content);
        button(ctx, layer, "left", rect(100.0, 100.0, 20.0, 20.0), clicked);
        button(ctx, layer, "right", rect(130.0, 100.0, 20.0, 20.0), clicked);
    };
    // Between them, 4 points from the left one and 6 from the right one.
    assert_eq!(tap(true, vec2(124.0, 110.0), &draw), ["left"]);
    assert_eq!(tap(true, vec2(126.0, 110.0), &draw), ["right"]);
    // Past the right one's far edge, the left one is out of reach.
    assert_eq!(tap(true, vec2(155.0, 110.0), &draw), ["right"]);
}

#[test]
fn a_control_the_finger_is_really_on_comes_before_one_it_only_nearly_hit() {
    // The row comes after the small control in its layer, so it is above it.
    let above = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let layer = ctx.layer(Id::new("page"), Order::Content);
        button(ctx, layer, "small", rect(100.0, 100.0, 20.0, 20.0), clicked);
        button(ctx, layer, "row", rect(121.0, 90.0, 180.0, 60.0), clicked);
    };
    assert_eq!(tap(true, vec2(125.0, 110.0), &above), ["row"]);
    // The row is behind it: the small control takes the part of the row
    // that its reach covers, and the row the rest.
    let below = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let layer = ctx.layer(Id::new("page"), Order::Content);
        button(ctx, layer, "row", rect(0.0, 90.0, 300.0, 60.0), clicked);
        button(ctx, layer, "small", rect(100.0, 100.0, 20.0, 20.0), clicked);
    };
    assert_eq!(tap(true, vec2(125.0, 110.0), &below), ["small"]);
    assert_eq!(tap(true, vec2(200.0, 110.0), &below), ["row"]);
}

#[test]
fn a_layer_above_blocks_the_reach_of_a_control_below_it() {
    let draw = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let page = ctx.layer(Id::new("page"), Order::Content);
        let top = ctx.layer(Id::new("popup"), Order::Popup);
        button(ctx, page, "small", rect(100.0, 100.0, 20.0, 20.0), clicked);
        button(ctx, top, "menu", rect(121.0, 90.0, 100.0, 60.0), clicked);
    };
    assert_eq!(tap(true, vec2(125.0, 110.0), &draw), ["menu"]);
}

#[test]
fn the_reach_stops_at_the_clip() {
    let draw = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let layer = ctx.layer(Id::new("page"), Order::Content);
        let clip = rect(0.0, 0.0, 120.0, 300.0);
        if ctx.interact(Id::new("small"), rect(100.0, 100.0, 20.0, 20.0), clip, layer, Sense::Click).clicked {
            clicked.push("small");
        }
    };
    assert_eq!(tap(true, vec2(105.0, 125.0), &draw), ["small"], "inside the clip");
    assert!(tap(true, vec2(125.0, 110.0), &draw).is_empty(), "outside the clip");
}

#[test]
fn only_clicks_grow_unless_a_dragged_control_asks() {
    let small = rect(100.0, 100.0, 20.0, 20.0);
    let drag = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let layer = ctx.layer(Id::new("page"), Order::Content);
        if ctx.interact(Id::new("handle"), small, Rect::EVERYTHING, layer, Sense::Drag).clicked {
            clicked.push("handle");
        }
    };
    assert!(tap(true, vec2(95.0, 110.0), &drag).is_empty(), "a thin handle keeps its size");
    let touch = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let layer = ctx.layer(Id::new("page"), Order::Content);
        if ctx.interact_touch(Id::new("switch"), small, Rect::EVERYTHING, layer, Sense::Drag).clicked {
            clicked.push("switch");
        }
    };
    assert_eq!(tap(true, vec2(95.0, 110.0), &touch), ["switch"]);
    let hover = |ctx: &mut Context, clicked: &mut Vec<&'static str>| {
        let layer = ctx.layer(Id::new("page"), Order::Content);
        if ctx.interact(Id::new("block"), small, Rect::EVERYTHING, layer, Sense::Hover).hovered {
            clicked.push("block");
        }
    };
    assert!(tap(true, vec2(95.0, 110.0), &hover).is_empty(), "a blocker keeps its size");
}
