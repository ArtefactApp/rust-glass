//! Popups and tooltips. A popup grows out of the control that opened it.
//!
//! The morph follows iOS 26 frame by frame (measured from screen recordings
//! of the system's menus): on release the button's glass turns into the
//! menu's and a drop falls out of it towards where the menu goes, hanging
//! from the button by a neck that drains; the drop grows into the menu
//! while its corners stay round, overshoots a little and settles. Closing,
//! the content fades at once and the glass turns back into the button's in
//! one crossfade over the whole fold; the body sags away from the button for
//! a moment and is then drawn back into it, joined by a neck as the button
//! reappears, pushed a little past its place, from where it settles once and
//! comes to rest exactly. The morph plays the same in every motion style.

use crate::animation::{Spring2d, Tuning};
use crate::color::Color;
use crate::context::{Context, Id, Order, Response, Sense};
use crate::geometry::{Rect, Vec2, lerp, smoothstep, vec2};
use crate::input::Key;
use crate::material::{Corner, Glass, GlassShape, Material};
use crate::paint::Painter;
use crate::text::{TextStyle, Weight};
use crate::ui::Ui;
use crate::widgets::scroll::ScrollArea;

/// How a popup is closing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Close {
    /// Open, or opening.
    #[default]
    No,
    /// A press outside, Back or Escape: it flows back into its button.
    Dismissed,
    /// A row was chosen: it flows back the same way, and the row's action
    /// runs once it has landed.
    Chosen,
    /// Its button moved away or changed size, or the window did: it fades
    /// out where it is.
    Gone,
}

#[derive(Clone, Copy, Default)]
struct PopupState {
    /// The body of the morph: its center and its size, in points, each on a
    /// spring of its own, as the two travel at different speeds.
    center: Spring2d,
    body: Spring2d,
    /// When the opening or the closing began.
    since: f64,
    /// The first step of the opening or closing gives the body its kick.
    kick: bool,
    /// The button's shape when the opening set off, swollen by the press as
    /// it may be: the drop leaves it, and what is left of it drains.
    from: Rect,
    /// The opening set off from the button at rest, so it drips. One that
    /// takes over a fold half way carries on from where the body is.
    drips: bool,
    /// The body's corner radius and how formed the menu was when the
    /// closing began, which the closing goes on from.
    close_radius: f32,
    close_form: f32,
    /// The menu's size, measured from its rows.
    size: Vec2,
    live: bool,
    /// The frame the fold landed in: its glass is still painted in it.
    ended: u64,
    anchor: Rect,
    screen: Vec2,
    close: Close,
    /// The row chosen, delivered once the fold has landed.
    chosen: Option<Id>,
    deliver: Option<Id>,
    gone_at: f64,
    /// Frame in which it opened, so the opening click does not close it.
    born: u64,
    /// The way the last fold pushed the button, for the button's settle
    /// after it, see [`morph_button`].
    fold_dir: Vec2,
    /// When the last fold began, for what the button shows of itself after
    /// it, see [`morph_button`].
    fold_since: f64,
    /// The last frame the menu was prepared while its button was held, and
    /// how many frames of this press did it.
    prepared: (u64, u8),
}

/// The opening, measured: the body's center falls towards the menu's on
/// this spring, swinging past it by about an eighth of the way...
const OPEN_FALL: Tuning = Tuning::new(0.321, 0.559);
/// ...while it moves across on this one...
const OPEN_ACROSS: Tuning = Tuning::new(0.361, 0.711);
/// ...and its size grows on this one, a moment later, so the drop leaves the
/// button before it swells.
const OPEN_SIZE: Tuning = Tuning::new(0.338, 0.689);
const SIZE_DELAY: f32 = 0.025;
/// The drop sets off with the speed its springs have this long after
/// leaving the button from rest, in seconds: one frame at 120 Hz.
const OPEN_LEAD: f32 = 1.0 / 120.0;
/// The closing: the body's center goes back on this spring...
const CLOSE_CENTER: Tuning = Tuning::new(0.38, 0.8);
/// ...and it shrinks on this one, without a swing.
const CLOSE_SIZE: Tuning = Tuning::new(0.36, 0.82);
/// The body first sags away from the button, at this speed, in points per
/// second, before it is drawn back into it.
const CLOSE_KICK: Vec2 = vec2(220.0, 1450.0);
const CLOSE_DELAY: f32 = 0.012;
/// Corner radius of the menu at rest, in points.
pub(crate) const MENU_RADIUS: f32 = 34.0;
/// Corner radius the body takes while it folds back.
const CLOSE_RADIUS: f32 = 56.0;
/// How strongly the body, the draining button and the neck between them
/// fuse, in points.
const FUSE: f32 = 18.0;
/// Positions and sizes of the body stop this close to their target, in points.
const BODY_REST: f32 = 0.05;
/// When the opening content shows, how blurred and how large, by the time
/// since the opening began, in seconds.
const SHOW_FROM: f32 = 0.105;
const SHOW_TO: f32 = 0.165;
const CONTENT_BLUR: f32 = 9.0;
/// The body keeps round corners until then, and takes the menu's after it.
const CORNERS_FROM: f32 = 0.143;
const CONTENT_SCALE: f32 = 0.16;
/// The rows are at their size from then on.
const SCALE_TO: f32 = 0.40;
/// The button comes back during the last part of the fold.
const HEAD_FROM: f32 = 0.13;
/// The button is whole again by then.
const HEAD_FULL: f32 = 0.2;
const HEAD_TO: f32 = 0.26;
/// The button takes the rest of the body in between these times of the fold.
const ABSORB_FROM: f32 = 0.18;
const ABSORB_TO: f32 = 0.30;
/// After a fold the button sits this far past its place, in points, and
/// settles back in this time, once, without a swing, coming to rest exactly.
const SETTLE_LIFT: f32 = 4.5;
const SETTLE_TIME: f32 = 0.30;
/// The button's glyph or label comes back as the button forms again at the
/// head of the fold, over as short a time as the opening takes to hide it,
/// coming into focus: later, the button showed as an empty drop for a few
/// frames before its label returned.
const GLYPH_FROM: f32 = HEAD_FROM;
const GLYPH_TO: f32 = HEAD_FULL;
const GLYPH_BLUR: f32 = 3.0;

/// How fast every morph between a button and its menu plays: its springs
/// and its times, opening and closing alike, 20 % faster than measured from
/// the system's menus (the owner asked for 15 to 25 %). Damping is kept, so
/// the swing past the menu's place and the settle are the same, only sooner.
const SPEED: f32 = 1.2;

/// Seconds of the morph since `since`, at [`SPEED`].
fn morph_secs(now: f64, since: f64) -> f32 {
    (now - since) as f32 * SPEED
}

/// A painter above the morph of the popup `id`, for the label of a button
/// that has handed its glass over (see [`hand_over`]): under the morph's
/// glass the label would be blurred by it.
pub fn over_morph<'a>(ui: &'a mut Ui<'_>, id: Id) -> Painter<'a> {
    let layer = ui.ctx.layer(id.with("over morph"), Order::Toast);
    // The mask too, or a label in the fading edge of a scroll area would
    // come to full strength once its menu opens.
    let (clip, mask, opacity) = (ui.clip, ui.mask, ui.opacity);
    let mut p = ui.ctx.painter(layer, clip);
    p.mask = mask;
    p.opacity = opacity;
    p
}

/// Runs `f`, which draws part of the button of popup `id` (its glyph, label
/// or fill), above the popup's morph while the morph is out or folding, and
/// where `ui` draws otherwise. Drawn under the morph, a button coming back
/// as its menu folded into it was seen through the menu's glass, bent and
/// blurred, until the fold ended.
pub fn above_morph<R>(ui: &mut Ui<'_>, id: Id, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let s: PopupState = ui.ctx.get(id.with("popup"));
    // In the landing frame too, or what is drawn after the popup goes under
    // the glass that is still painted: a frame of smear at the end.
    if !(s.live || s.ended == ui.ctx.frame || ui.ctx.popup_open(id)) {
        return f(ui);
    }
    let layer = ui.ctx.layer(id.with("over morph"), Order::Toast);
    let saved = std::mem::replace(&mut ui.layer, layer);
    let out = f(ui);
    ui.layer = saved;
    out
}

/// Whether the button `id` has handed its glass to its morph this frame (see
/// [`hand_over`]).
fn handed(ctx: &mut Context, id: Id) -> bool {
    ctx.get::<Option<u64>>(id.with("handed")) == Some(ctx.frame)
}

/// Called by a button whose popup morphs out of it: returns `true` while the
/// popup is out, and the button then draws no glass of its own (it keeps its
/// label, which the morph covers), as the morph is the button. The button
/// asks before it draws, every frame.
pub fn hand_over(ctx: &mut Context, id: Id) -> bool {
    let s: PopupState = ctx.get(id.with("popup"));
    let out = s.live || ctx.popup_open(id);
    if out {
        ctx.set(id.with("handed"), Some(ctx.frame));
    }
    out
}

/// The look of the glass of a button that has handed it over: its material
/// and its shade over what is behind it. The morph lands in exactly that, so
/// the button takes its glass back without a step in color or shade. A
/// button that is a fill on a glass surface has a material that draws just
/// that fill.
#[derive(Clone, Copy)]
struct Look {
    frame: u64,
    material: Material,
    darkness: f32,
    shadow_boost: f32,
    fill: bool,
}

/// Called by a button that has handed its glass over (see [`hand_over`]),
/// every frame, with the material and the prepared glass it would draw.
pub fn publish_look(ctx: &mut Context, id: Id, material: Material, glass: &Glass) {
    let look = Look {
        frame: ctx.frame,
        material,
        darkness: glass.darkness,
        shadow_boost: glass.shadow_boost,
        fill: false,
    };
    ctx.set(id.with("look"), Some(look));
}

/// Like [`publish_look`], for a button that is a fill of `color` on a glass
/// surface rather than glass of its own. The morph turns into that fill as
/// it folds, and the button's fill takes over from it as the two meet (see
/// [`MorphButton::base`]).
pub fn publish_fill(ctx: &mut Context, id: Id, color: Color) {
    let mut material = Material::blur(0.0).tinted(color);
    material.tint_follow = 0.0;
    let look = Look { frame: ctx.frame, material, darkness: 0.0, shadow_boost: 0.0, fill: true };
    ctx.set(id.with("look"), Some(look));
}

/// How far a popup has formed, 0 to 1: it rises over the first fifth of a
/// second of the opening and falls over the fold. Anything a button draws
/// over its morph fades out with it.
pub fn popup_progress(ctx: &mut Context, id: Id) -> f32 {
    let s: PopupState = ctx.get(id.with("popup"));
    if !s.live {
        return 0.0;
    }
    let t = morph_secs(ctx.time, s.since);
    match s.close {
        Close::No => {
            let start = if s.drips { 0.0 } else { 0.5 };
            (start + (1.0 - start) * smoothstep(0.0, 0.2, t)).clamp(0.0, 1.0)
        }
        Close::Gone => 1.0 - (morph_secs(ctx.time, s.gone_at) / 0.150).clamp(0.0, 1.0),
        _ => 1.0 - smoothstep(0.0, HEAD_TO, t),
    }
}

/// How far the folding menu has nudged its button past its place: a button
/// drawn by hand moves by this, as the library's own do, or the two part.
pub fn fold_offset(ctx: &mut Context, id: Id) -> Vec2 {
    morph_button(ctx, id).offset
}

/// How opaque a button that is a flat fill draws it while its menu is out or
/// folding: it crosses over with the morph, as the library's own buttons do.
pub fn fill_alpha(ctx: &mut Context, id: Id) -> f32 {
    if hand_over(ctx, id) { morph_button(ctx, id).base } else { 1.0 }
}

/// How opaque a button that morphs into its menu draws its own symbol: it
/// fades as the menu opens (gone by `gone` of the way), and on the close it
/// waits for the glass to land, so symbol and glass come back together.
pub fn glyph_alpha(ctx: &mut Context, id: Id, gone: f32) -> f32 {
    let t = popup_progress(ctx, id);
    let m = morph_button(ctx, id);
    // Closing, one rule all the way: switching to the opening's as the fold
    // ended dimmed the glyph for a frame.
    if m.folding || !ctx.popup_open(id) { m.glyph } else { (1.0 - crate::geometry::smoothstep(0.0, gone, t)).min(m.glyph) }
}

/// What a button whose popup morphs out of it shows of itself: how much of
/// its glyph or label, from 0 to 1, and how blurred it is, in points; how
/// much of its fill shows under the morph, from 0 to 1 (see
/// [`publish_fill`]); and how far the fold pushes it from its place.
/// `folding` is set from the start of a fold until the glyph is back.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MorphButton {
    pub glyph: f32,
    pub blur: f32,
    pub base: f32,
    pub offset: Vec2,
    pub folding: bool,
    /// Opening, how far the morph's body has carried the label from its
    /// place: the label travels with it as it fades, as it comes back with
    /// the fold on the close.
    pub travel: Vec2,
}

/// See [`MorphButton`]. The glyph is gone while the popup is out and comes
/// back once the fold has joined the button, fading in as it comes into
/// focus. A fill comes back under the morph as the morph, by then in the
/// fill's look, takes the rest of its body in and fades over it. The button
/// is pushed a little past its place as the fold joins it and settles back
/// once, without a swing, coming to rest exactly; nothing of it moves after
/// that.
pub(crate) fn morph_button(ctx: &mut Context, id: Id) -> MorphButton {
    let s: PopupState = ctx.get(id.with("popup"));
    let now = ctx.time;
    let open = ctx.popup_open(id);
    let reduce = ctx.theme.reduce_motion;
    let mut out =
        MorphButton { glyph: 1.0, blur: 0.0, base: 1.0, offset: Vec2::ZERO, folding: false, travel: Vec2::ZERO };
    if s.live && s.close == Close::Gone {
        out.glyph = (morph_secs(now, s.gone_at) / 0.150).clamp(0.0, 1.0);
        out.base = out.glyph;
        return out;
    }
    if (s.live && s.close == Close::No) || open {
        out.glyph = 0.0;
        out.base = 0.0;
        if s.live && s.close == Close::No && !reduce {
            out.travel = s.center.value() - s.anchor.center();
        }
        return out;
    }
    let t = morph_secs(now, s.fold_since);
    if s.fold_since <= 0.0 || !(0.0..=HEAD_TO + SETTLE_TIME).contains(&t) {
        return out;
    }
    let k = smoothstep(GLYPH_FROM, GLYPH_TO, t);
    out.glyph = if reduce { smoothstep(0.1, 0.25, t) } else { k };
    out.blur = if reduce { 0.0 } else { GLYPH_BLUR * (1.0 - k) };
    out.base = if s.live { smoothstep(ABSORB_FROM, ABSORB_TO, t) } else { 1.0 };
    out.folding = t < GLYPH_TO + 0.02;
    if !reduce {
        out.offset = s.fold_dir * head_lift(t);
    }
    ctx.request_repaint();
    out
}

/// How far the morph's look has turned from the menu's back into the
/// button's, from 0 to 1, at `t` seconds into the fold: one smooth crossfade
/// over the whole fold, which ends with no speed left as the fold lands, so
/// the button takes over without a step in tint, blur, rim or shadow.
fn fold_back(t: f32) -> f32 {
    smoothstep(0.0, ABSORB_TO, t)
}

/// How far the closing has pushed the button past its place, in points, at
/// `t` seconds into the fold: nothing until the fold joins it, then the
/// lift, from which it settles back once, as a critically damped spring
/// would, but coming to rest exactly, at a set time, with no speed left.
fn head_lift(t: f32) -> f32 {
    if t < HEAD_TO {
        SETTLE_LIFT * smoothstep(HEAD_FROM + 0.05, HEAD_TO, t)
    } else {
        let x = ((t - HEAD_TO) / SETTLE_TIME).min(1.0);
        SETTLE_LIFT * (1.0 - x).powi(3) * (1.0 + 3.0 * x)
    }
}

/// Gives a spring a speed towards (`sign` 1) or away from (-1) `target`,
/// on each axis at most `kick`, and never so much that a short trip flies
/// far past its end.
fn kick_towards(s: &mut Spring2d, target: Vec2, kick: Vec2, sign: f32, tuning: Tuning) {
    let w = std::f32::consts::TAU / tuning.response.max(0.01);
    let d = target - s.value();
    let speed = |dist: f32, most: f32| sign * dist.signum() * most.min(0.95 * w * dist.abs());
    s.x.velocity = speed(d.x, kick.x);
    s.y.velocity = speed(d.y, kick.y);
}

/// Glass that morphs out of `anchor`, its button, while
/// [`Context::popup_open`] is set for `id`: a drop drips out of the button
/// and grows into the menu, swinging a little as it lands. Dismissed, it
/// folds back into the button; a chosen
/// [`MenuItem`](crate::widgets::menu::MenuItem) folds it back the same way
/// and reports its click once the button is back.
pub fn popup(ctx: &mut Context, id: Id, anchor: Rect, width: f32, f: impl FnOnce(&mut Ui)) {
    let open = ctx.popup_open(id);
    let key = id.with("popup");
    let mut s: PopupState = ctx.get(key);
    // The row chosen in the last fold reports its click now that the button
    // is back.
    if let Some(item) = s.deliver.take() {
        ctx.set(key, s);
        deliver(ctx, key, item, width, f);
        return;
    }
    if !open && !s.live {
        // While its button is held the menu is made ready out of sight where
        // it will open: its text shaped and rasterized and its size measured.
        // The opening's first frames then cost no more than the rest, and the
        // drop sets off towards the menu's real size. It still opens on the
        // release.
        // Twice a press: the second lays out at the size the first measured.
        if ctx.active == Some(id) {
            ctx.morph_seen = ctx.frame;
            if s.prepared.0 + 1 != ctx.frame {
                s.prepared.1 = 0;
            }
            if s.prepared.1 < 2 {
                prepare(ctx, key, &mut s, anchor, width, f);
                s.prepared.1 += 1;
            }
            s.prepared.0 = ctx.frame;
            ctx.set(key, s);
        }
        return;
    }
    ctx.morph_seen = ctx.frame;
    let now = ctx.time;
    // The button's shape now, swollen by the press as it may be: the drop
    // sets off from it, while the menu's place stays that of the button at
    // rest, so the menu does not slide as the swelling goes down.
    let current: Option<(u64, Rect)> = ctx.get(id.with("shape"));
    let button = current.filter(|c| c.0 + 1 >= ctx.frame).map_or(anchor, |c| c.1);
    if open && (!s.live || s.close != Close::No) {
        if !s.live {
            s = PopupState {
                center: Spring2d::new(button.center()),
                body: Spring2d::new(button.size()),
                from: button,
                drips: true,
                size: s.size,
                live: true,
                anchor,
                screen: ctx.screen.size(),
                born: ctx.frame,
                fold_dir: s.fold_dir,
                fold_since: s.fold_since,
                ..Default::default()
            };
        } else {
            // Opened again while folding: the body carries on from where it
            // is, without a drip.
            s.drips = false;
        }
        s.since = now;
        s.kick = true;
        s.close = Close::No;
        s.chosen = None;
    }
    // The button changed size or the window did: there is nothing to fold
    // back into, so the morph fades out where it is.
    // A press never changes the anchor this much; a real resize does.
    let grown = (anchor.size() - s.anchor.size()).abs();
    let anchor_resized = grown.x > s.anchor.width() / 3.0 || grown.y > s.anchor.height() / 3.0;
    let resized = anchor_resized || (ctx.screen.size() - s.screen).length() > 1.0;
    if resized && s.close != Close::Gone {
        s.close = Close::Gone;
        s.gone_at = now;
        if open {
            ctx.set_popup(id, false);
        }
    }
    // Stay glued to an anchor that scrolls or moves with its window.
    let moved = anchor.min - s.anchor.min;
    let anchor = if s.close == Close::Gone { s.anchor.translate(moved) } else { anchor };
    if s.close != Close::Gone && moved.length() > 0.0 {
        // The whole morph moves with its button.
        s.center.x.value += moved.x;
        s.center.y.value += moved.y;
        s.from = s.from.translate(moved);
    }
    s.anchor = anchor;
    // Where the morph leaves from and folds back into: the anchor, or the
    // control a menu placed elsewhere grows out of (see [`popup_from`]).
    let home: Option<(u64, Rect)> = ctx.get(id.with("home"));
    let home = home.filter(|h| h.0 + 1 >= ctx.frame).map_or(anchor, |h| h.1);
    let size = if s.size == Vec2::ZERO { vec2(width, 60.0) } else { s.size };
    // Below the button if it fits, otherwise above, clear of system bars and
    // of the keyboard. A menu taller than that shows as much as fits, and
    // its rows scroll.
    let area = ctx.usable_area();
    let most = (area.height() - 16.0).max(60.0);
    let scrolls = size.y > most;
    let full = place(anchor, vec2(size.x, size.y.min(most)), area);

    // Closing: from the opening as far as it got.
    if !open && s.close == Close::No {
        start_close(&mut s, Close::Dismissed, now);
    }

    let reduce = ctx.theme.reduce_motion;
    let t = morph_secs(now, s.since);
    let dt = ctx.dt * SPEED;
    // Folding back, the body comes from the menu's side and pushes the
    // button a little past its place, from where the two settle together.
    // Pushed straight up or down, the way the menu lies from the button.
    let head_dir = vec2(0.0, if home.center().y <= full.center().y { -1.0 } else { 1.0 });
    let lift = if reduce { 0.0 } else { head_lift(t) };
    let head = home.center() + head_dir * lift;
    let moving = match s.close {
        Close::No => {
            let (fall, across, ts) = (ctx.tuning(OPEN_FALL), ctx.tuning(OPEN_ACROSS), ctx.tuning(OPEN_SIZE));
            // The drop leaves already moving, at the speed its springs reach
            // a frame after setting off from rest: from rest it barely moved
            // in the first frames after the press, which read as a stop.
            if std::mem::take(&mut s.kick) && s.drips && !reduce {
                let lead = |tuning: Tuning, d: f32| (std::f32::consts::TAU / tuning.response).powi(2) * d * OPEN_LEAD;
                s.center.x.velocity = lead(across, full.center().x - s.center.x.value);
                s.center.y.velocity = lead(fall, full.center().y - s.center.y.value);
            }
            let a = s.center.x.step_within(full.center().x, across, dt, BODY_REST);
            let b = s.center.y.step_within(full.center().y, fall, dt, BODY_REST);
            // Out of the button the drop swells a moment after it sets off:
            // its size eases in over twice that time, so on average it lags by
            // as much, with no frame where it holds still.
            let run = if s.drips && !reduce { dt * smoothstep(0.0, 2.0 * SIZE_DELAY, t + dt) } else { dt };
            let c = if run > 0.0 { s.body.step_within(full.size(), ts, run, BODY_REST) } else { true };
            a | b | c
        }
        Close::Dismissed | Close::Chosen => {
            let (tc, ts) = (ctx.tuning(CLOSE_CENTER), ctx.tuning(CLOSE_SIZE));
            // The content fades and the glass clears at once; the body sets
            // off a moment later.
            let run = if reduce { dt } else { (t - CLOSE_DELAY).clamp(0.0, dt) };
            if run > 0.0 {
                if std::mem::take(&mut s.kick) && !reduce {
                    kick_towards(&mut s.center, home.center(), CLOSE_KICK, -1.0, tc);
                }
                let a = s.center.step_within(head, tc, run, BODY_REST);
                let b = s.body.step_within(home.size(), ts, run, BODY_REST);
                a | b
            } else {
                true
            }
        }
        Close::Gone => false,
    };
    // Melting away: a morph whose button is gone fades over 150 ms.
    let gone = if s.close == Close::Gone { 1.0 - morph_secs(now, s.gone_at) / 0.150 } else { 1.0 };
    // Folded back once the body is the button and the button is whole.
    // The button takes the rest of the body in over the last part of the
    // fold, so the fold ends on time however far the body still had to go.
    let absorb = if s.close == Close::Dismissed || s.close == Close::Chosen {
        smoothstep(ABSORB_FROM, ABSORB_TO, t)
    } else {
        0.0
    };
    let landed = |_: &PopupState| t >= ABSORB_TO;
    let finished =
        (s.close == Close::Dismissed || s.close == Close::Chosen) && (landed(&s) || !moving && t > 1.0);
    if gone <= 0.0 {
        s.live = false;
        if s.close == Close::Chosen {
            s.deliver = s.chosen.take();
        }
        ctx.set(key, s);
        ctx.request_repaint();
        return;
    }
    if moving || s.close != Close::No || t < 0.6 {
        ctx.request_repaint();
    }

    let body = Rect::from_center_size(s.center.value(), s.body.value().max(Vec2::splat(1.0)));
    let joined = Rect::from_center_size(head, home.size());
    let body = if absorb > 0.0 { body.lerp(&joined, absorb) } else { body };
    let body_size = body.size();
    let half_min = body_size.x.min(body_size.y) * 0.5;
    // How formed the menu is: its corners, its frost and its content. The
    // opening's comes in on time, the closing's goes from where it was.
    let (radius, form) = match s.close {
        Close::No => {
            let corners = if reduce { 1.0 } else { 1.0 - (-((t - CORNERS_FROM).max(0.0)) / 0.055).exp() };
            // A rounded square as the glass turns, round as it drips, then
            // the menu's corners as it fills out.
            let round = if s.drips { lerp(0.72, 1.0, smoothstep(0.0, 0.04, t)) } else { 1.0 };
            let r = lerp(half_min * round, MENU_RADIUS.min(half_min), corners);
            let form = if s.drips { smoothstep(0.065, 0.245, t) } else { smoothstep(0.0, 0.12, t) };
            (r, form)
        }
        _ => {
            let k = smoothstep(0.0, 0.075, t);
            let r = lerp(s.close_radius, CLOSE_RADIUS, k).min(half_min);
            (r, s.close_form * (1.0 - smoothstep(0.0, 0.03, t)))
        }
    };
    let young = ctx.frame <= s.born + 1;
    let layer = ctx.layer(key, Order::Popup);
    // A press outside an open menu only dismisses it, as on iOS: a catch
    // over the whole window takes the press, so what is under the menu does
    // not act on it, and the page behind does not scroll. It comes before the
    // menu's own areas, which win where they overlap it. The opening press is
    // over by the second frame.
    if open && !young && s.close == Close::No {
        ctx.interact(key.with("catch"), Rect::EVERYTHING, Rect::EVERYTHING, layer, Sense::Hover);
    }
    // Each by itself, not the box round both.
    ctx.interact(key.with("block"), body, Rect::EVERYTHING, layer, Sense::Hover);
    ctx.interact(key.with("block home"), home, Rect::EVERYTHING, layer, Sense::Hover);

    // The glass: the menu's from the first frame, white over what is behind
    // it; it frosts as it forms. Closing, the frost goes at once and the
    // glass clears, then turns back into the button's.
    let from_button = handed(ctx, id);
    let menu = ctx.theme.menu;
    let mut mat = menu;
    let closing = matches!(s.close, Close::Dismissed | Close::Chosen);
    // Folding, its look turns back into the button's in one crossfade over
    // the whole fold: tint, blur, rim, outline and shadow together.
    let back = if closing { fold_back(t) } else { 0.0 };
    // It starts as the button, in the user's glass style, and becomes a menu
    // that reads in every style: a Lite or Crystal menu would not.
    mat.style_response = if closing { lerp(1.0 - s.close_form, 1.0, back) } else { 1.0 - form };
    if closing {
        // Folding, it keeps its frost as it sets off, so nothing behind it
        // reads through while it is large, and clears into the button's
        // glass as it shrinks.
        mat.blur = menu.blur * lerp(0.35, 1.0, s.close_form);
    } else {
        let frost = smoothstep(0.085, 0.245, t);
        mat.blur = menu.blur * lerp(0.08, 1.0, frost);
        // The drop bends what is behind it strongly while it travels; the
        // menu's edge bends little.
        mat.refraction = menu.refraction * lerp(3.0, 1.0, smoothstep(0.1, 0.35, t));
    }
    // A solid tinted button stays solid at the button's end and holds its
    // tint through the last half of the fold.
    let tint: Option<Color> = ctx.get(id.with("tint"));
    if let Some(c) = tint {
        let solid = match s.close {
            Close::No if s.drips => 1.0 - smoothstep(0.0, 0.16, t),
            Close::No => 0.0,
            _ => back,
        };
        mat = mat.lerp(&crate::widgets::button::tinted(mat, c), solid);
    }
    // Out of a button the morph is the button from the start; out of nothing
    // (a context menu at the finger) it fades in as it grows, and out as it
    // folds. Folding into a button that is a fill, it is in the fill's look
    // by the time it takes the rest of its body in, and fades out over the
    // fill coming back under it.
    let look = if from_button {
        ctx.get::<Option<Look>>(id.with("look")).filter(|l| l.frame + 1 >= ctx.frame)
    } else {
        None
    };
    let presence = match (from_button, closing) {
        (true, true) if look.is_some_and(|l| l.fill) => 1.0 - absorb,
        (true, _) => 1.0,
        (false, false) => popup_presence(t / 0.6),
        (false, true) => 1.0 - back,
    } * gone.clamp(0.0, 1.0);

    // The shapes: the body; while it drips, what is left of the button, and a
    // smaller drop between the two that makes the body taper towards the
    // button like an egg; while it folds back, the button coming back.
    let mut shapes = Vec::with_capacity(3);
    let mut fuse = FUSE;
    if s.close == Close::No && s.drips && !reduce {
        // What is left of the button drains into the drop as it sets off.
        let left = 1.0 - smoothstep(0.0, 0.025, t);
        if left > 0.02 {
            let r = Rect::from_center_size(s.from.center(), s.from.size() * left);
            shapes.push(GlassShape::new(r, Corner::Radius(s.from.width().min(s.from.height()) * 0.36)));
        }
        // The neck: the drop hangs from the button's middle at first, then
        // lets go and its tip follows it, an egg's narrow end towards the
        // button, until it rounds out.
        let tail = 1.0 - smoothstep(0.05, 0.13, t);
        if tail > 0.02 {
            let toward = s.from.center() - body.center();
            let reach = toward.length().max(1e-3);
            let edge = body.center() + toward * ((half_min * 0.55).min(reach) / reach);
            let at = s.from.center().lerp(edge, smoothstep(0.03, 0.1, t));
            let d = (s.from.width().min(s.from.height()) * 0.34 * tail).max(1.0);
            shapes.push(GlassShape::new(Rect::from_center_size(at, Vec2::splat(d)), Corner::Capsule));
            fuse = FUSE + 8.0 * tail;
        }
    }
    if closing && !reduce {
        let grow = smoothstep(HEAD_FROM, HEAD_FULL, t);
        if grow > 0.01 {
            // The body's tip reaches up to the button's place and the button
            // swells back there, hanging the rest of the body from it by a
            // neck, pushed a little past its place the way the body comes.
            let toward = head - body.center();
            let reach = toward.length().max(1e-3);
            let tip = body.center() + toward * ((half_min * 0.8).min(reach) / reach);
            let at = tip.lerp(head, smoothstep(HEAD_FROM, HEAD_FROM + 0.05, t));
            // A small round drop first, whatever the button's shape, so a long
            // pill does not squash in from nothing.
            let seed = Vec2::splat(home.width().min(home.height()) * 0.5);
            let size = seed.lerp(home.size(), grow);
            shapes.push(GlassShape::new(Rect::from_center_size(at, size), Corner::Capsule));
        }
    }
    shapes.push(GlassShape::new(body, Corner::Apple(radius)));
    // Two shapes fused where they overlap swell past both: as the button
    // takes the body in the fusing lets go, so the button lands at its own
    // size instead of shrinking into it a moment later.
    if closing {
        fuse = (FUSE * (1.0 - absorb)).max(0.001);
    }
    let mut g = Glass::group(shapes, mat).fuse(fuse).presence(presence);
    g.cast_shadow = true;
    // Its backdrop is captured once over the whole way it travels, from its
    // button to the menu and a swing past it, and kept while what is under it
    // holds still: it captured on every frame as it grew.
    g.capture_hint = Some(full.union(home).union(body).expand(24.0));
    // Glass grows thicker and more solid with size; a two row menu takes what
    // a long one has, so every menu looks alike.
    let own = g.shapes.iter().map(|s| s.rect.width().min(s.rect.height()) * 0.5).fold(f32::MAX, f32::min);
    g.depth_half = Some(own.max(lerp(own, MENU_LOOK_HALF, form * (1.0 - back))));
    let a = ctx.prepare_glass(key, &mut g, false);
    // At the button's end it is the button's glass exactly: its material,
    // tint and shade over what is behind it. Without it the button, taking
    // its glass back, changed color a moment after the fold landed (a color
    // swatch went dark, Crystal glass went to Default and back). Opening, it
    // is the menu's glass from the first frame, as on iOS.
    if let Some(look) = look
        && back > 0.0
    {
        let mut button = look.material;
        // The menu's shadow goes as the button's glass comes back.
        button.shadow = 0.0;
        g.material = g.material.lerp(&button, back);
        g.darkness += (look.darkness - g.darkness) * back;
        g.shadow_boost += (look.shadow_boost - g.shadow_boost) * back;
        // A button with nothing of its own (a tool's picture): the drop fades
        // out as it arrives, or it shows as a grey dot for a moment.
        if look.fill && look.material.tint.is_none_or(|c| c.a <= 0.0) {
            g.presence *= 1.0 - back;
        }
    }
    ctx.painter(layer, Rect::EVERYTHING).glass(&g);

    // The rows are laid out once, at the menu's resting place, and drawn
    // over the body: centered on it, larger at first and settling to their
    // size, sharpening and coming in as the body grows. Closing, they fade
    // at once, a little larger and blurred.
    let (show, blur, scale) = match s.close {
        Close::No => {
            let start = if s.drips { 0.0 } else { -SHOW_FROM };
            let tt = t - start;
            let show = smoothstep(SHOW_FROM, SHOW_TO, tt);
            let blur = CONTENT_BLUR * (1.0 - smoothstep(0.11, 0.21, tt));
            // Larger as they come in, settling to their size by a set time,
            // with no creeping tail.
            let u = ((tt - SHOW_FROM) / (SCALE_TO - SHOW_FROM)).clamp(0.0, 1.0);
            let scale = 1.0 + CONTENT_SCALE * (1.0 - u).powf(1.5);
            (show, blur, if reduce { 1.0 } else { scale })
        }
        _ => {
            // No blur: over the clearing glass it would frost what is behind.
            let fade = 1.0 - smoothstep(0.0, 0.04, t);
            (s.close_form * fade, 0.0, 1.0 + 0.05 * smoothstep(0.0, 0.05, t))
        }
    };
    let show = show * gone.clamp(0.0, 1.0);
    let mut used = size;
    if open || show > 0.004 {
        let inner =
            Rect { min: full.min + vec2(MENU_INSET, MENU_PAD), max: full.max - vec2(MENU_INSET, 0.0) };
        let mut ui = Ui::new(ctx, layer, key, inner);
        ui.max_rect.max.y = 1.0e5;
        // The rows show only on the glass under them.
        let reveal = body.shrink(1.0);
        ui.clip = reveal;
        ui.mask = ui.painter().add_mask(reveal, (radius - 1.0).max(0.0), false, Default::default());
        ui.opacity = show;
        ui.surface = a.surface();
        ui.spacing = 0.0;
        ui.ctx.popup_stack.push(key);
        let outer_fit = std::mem::replace(&mut ui.ctx.menu_fit, 0.0);
        let first = ui.ctx.paint.layers.get(layer).map_or(0, |l| l.shapes.len());
        // The height the rows want, which a scroll area inside the menu
        // hides when the menu is capped.
        let mut rows = 0.0;
        if scrolls {
            let h = full.height() - 2.0 * MENU_PAD;
            ScrollArea::new().id("rows").height(h).fade(14.0, 14.0).show(&mut ui, |ui| {
                f(ui);
                rows = ui.used().height();
            });
        } else {
            f(&mut ui);
            rows = ui.used().height();
        }
        let fit = std::mem::replace(&mut ui.ctx.menu_fit, outer_fit);
        ui.ctx.popup_stack.pop();
        // Draw the rows over the body: moved with it and scaled about its
        // middle. Their clip and mask are the body's, which stay put.
        // While they scale they move freely with the body. At their size they
        // move by whole pixels only: text creeping by fractions of a pixel as
        // the body settles shimmers, sharp in one frame and soft in the next.
        // Once the body is within a pixel of its place they stay put, so they
        // do not step to and fro as its last swing dies out.
        let ppp = ui.ctx.pixels_per_point;
        let raw = (body.center() - full.center()) * ppp;
        let at_size = (scale - 1.0).abs() < 1e-4;
        let settled = s.close == Close::No && at_size && raw.x.abs() < 0.75 && raw.y.abs() < 0.75;
        let shift = if settled {
            Vec2::ZERO
        } else if at_size {
            raw.round_px() / ppp
        } else {
            raw / ppp
        };
        if show > 0.004 && (shift.length() > 0.0 || (scale - 1.0).abs() > 1e-4) {
            let pivot = full.center() * ppp;
            let to = (full.center() + shift) * ppp;
            if let Some(l) = ui.ctx.paint.layers.get_mut(layer) {
                for sh in &mut l.shapes[first..] {
                    crate::paint::transform_shape(sh, pivot, to, scale);
                }
            }
        }
        // As wide as asked, and never narrower than its rows need, within
        // the screen. It settles while the rows are still hidden.
        let widest = (ui.ctx.safe_area.width() - 16.0).max(width);
        used = vec2(width.max(fit).min(widest), rows + 2.0 * MENU_PAD);
    }
    // A row was chosen: fold back, and report it once landed.
    if let Some(item) = ctx.chosen_row.take() {
        start_close(&mut s, Close::Chosen, now);
        s.chosen = Some(item);
        if open {
            ctx.set_popup(id, false);
        }
        ctx.request_repaint();
    }
    // The content comes into focus as the menu opens. The blur goes with
    // the content, so it never outlasts it.
    let corner = Corner::Apple((radius - 1.0).max(0.0));
    content_blur(
        &mut ctx.painter(layer, Rect::EVERYTHING),
        body.shrink(1.0),
        corner,
        blur,
        presence * show.sqrt(),
    );
    if (used - s.size).length() > 0.5 {
        s.size = used;
        ctx.request_repaint();
    }
    if closing {
        // The button goes on settling from where the fold pushes it.
        s.fold_dir = if reduce { Vec2::ZERO } else { head_dir };
    }
    if finished {
        s.live = false;
        s.ended = ctx.frame;
        if s.close == Close::Chosen {
            s.deliver = s.chosen.take();
        }
        ctx.request_repaint();
    }
    ctx.set(key, s);
    if open && !young && s.close == Close::No {
        // Anywhere off the menu, its own button's place included: a second
        // tap where the menu came from shuts it.
        let outside = ctx.pressed_outside(body);
        if outside || ctx.input.take_key(Key::Escape) {
            ctx.set_popup(id, false);
        }
    }
}

/// [`popup`] for a control whose menu is placed by `anchor` but grows out of
/// `home` and folds back into it, as a title's menu drops from beside the
/// title. The control publishes `home` as its shape, and calls
/// [`hand_over`] and, having no glass of its own, [`publish_plain`].
pub fn popup_from(ctx: &mut Context, id: Id, anchor: Rect, home: Rect, width: f32, f: impl FnOnce(&mut Ui)) {
    ctx.set(id.with("home"), Some((ctx.frame, home)));
    popup(ctx, id, anchor, width, f);
}

/// Called every frame, while its menu is out, by a control that has no glass
/// of its own (a title) and has handed its morph over: the fold clears and
/// fades as it lands rather than turning into glass that is not there.
pub fn publish_plain(ctx: &mut Context, id: Id) {
    publish_fill(ctx, id, Color::TRANSPARENT);
}

/// Half the short side of the menu whose glass every menu wears, in points.
const MENU_LOOK_HALF: f32 = 90.0;
/// Space above the first row and below the last, in points.
pub(crate) const MENU_PAD: f32 = 9.0;
/// The rows of a menu are laid out this far in from its sides, in points;
/// menu rows draw and take presses out to the edges.
pub(crate) const MENU_INSET: f32 = 8.0;

/// Lays the menu out where it will open, hidden, while its button is held:
/// see [`popup`]. Text and icons go into the atlas, and the measured size
/// is kept for the opening.
fn prepare(ctx: &mut Context, key: Id, s: &mut PopupState, anchor: Rect, width: f32, f: impl FnOnce(&mut Ui)) {
    let size = if s.size == Vec2::ZERO { vec2(width, 60.0) } else { s.size };
    let area = ctx.usable_area();
    let most = (area.height() - 16.0).max(60.0);
    let full = place(anchor, vec2(size.x, size.y.min(most)), area);
    let saved = ctx.enter_hidden();
    let layer = ctx.layer(key, Order::Popup);
    let warm = std::mem::replace(&mut ctx.warm_text, size.y <= most);
    let inner = Rect { min: full.min + vec2(MENU_INSET, MENU_PAD), max: full.max - vec2(MENU_INSET, 0.0) };
    let mut ui = Ui::new(ctx, layer, key, inner);
    ui.max_rect.max.y = 1.0e5;
    ui.clip = full;
    ui.spacing = 0.0;
    ui.ctx.popup_stack.push(key);
    let outer_fit = std::mem::replace(&mut ui.ctx.menu_fit, 0.0);
    f(&mut ui);
    let rows = ui.used().height();
    let fit = std::mem::replace(&mut ui.ctx.menu_fit, outer_fit);
    ui.ctx.popup_stack.pop();
    let widest = (ui.ctx.safe_area.width() - 16.0).max(width);
    s.size = vec2(width.max(fit).min(widest), rows + 2.0 * MENU_PAD);
    ctx.warm_text = warm;
    ctx.leave_hidden(saved);
}

/// Starts the fold of `s` from wherever the opening got to.
fn start_close(s: &mut PopupState, how: Close, now: f64) {
    if s.close == Close::Gone || s.close == how {
        return;
    }
    let t = morph_secs(now, s.since);
    let size = s.body.value().max(Vec2::splat(1.0));
    let half_min = size.x.min(size.y) * 0.5;
    if s.close == Close::No {
        let corners = 1.0 - (-((t - CORNERS_FROM).max(0.0)) / 0.055).exp();
        s.close_radius = lerp(half_min, MENU_RADIUS.min(half_min), corners);
        let form = if s.drips { smoothstep(0.065, 0.245, t) } else { smoothstep(0.0, 0.12, t) };
        // How much of the content showed.
        let show = smoothstep(SHOW_FROM, SHOW_TO, if s.drips { t } else { t + SHOW_FROM });
        s.close_form = form.max(show);
        s.kick = true;
    }
    s.close = how;
    s.since = now;
    s.fold_since = now;
}

/// Runs the content of a closed popup once, unseen, so the row chosen
/// before it folded reports its click.
fn deliver(ctx: &mut Context, key: Id, item: Id, width: f32, f: impl FnOnce(&mut Ui)) {
    let layer = ctx.layer(key, Order::Popup);
    let far = Rect::from_min_size(vec2(-1.0e5, -1.0e5), vec2(width, 1.0e4));
    let mut ui = Ui::new(ctx, layer, key, far);
    ui.opacity = 0.0;
    ui.clip = far;
    ui.ctx.delivering = Some(item);
    ui.ctx.popup_stack.push(key);
    f(&mut ui);
    ui.ctx.popup_stack.pop();
    ui.ctx.delivering = None;
    ui.ctx.request_repaint();
}

/// Blur radius of the content of an overlay that has just started to form.
pub(crate) const BLUR_WHILE_FORMING: f32 = 10.0;

/// How present the liquid glass of a popup is at progress `t`: it takes over
/// from the button's glass early. A menu button fades its own glass with
/// `1 - popup_presence(t)`.
pub(crate) fn popup_presence(t: f32) -> f32 {
    smoothstep(0.0, 0.12, t)
}

/// Blurs what is under `rect` by `radius`, mixed in at `presence`, so the
/// blur of an overlay fades out together with the overlay.
pub(crate) fn forming_blur(p: &mut Painter, rect: Rect, corner: Corner, radius: f32, presence: f32) {
    if radius < 0.5 || presence <= 0.001 {
        return;
    }
    let opacity = std::mem::replace(&mut p.opacity, 1.0);
    p.glass(&Glass::new(rect, corner, Material::blur(radius)).presence(presence));
    p.opacity = opacity;
}

/// Blurs the rows of a forming menu, like [`forming_blur`], always at full
/// resolution: the half resolution inside of large blurred glass, switched
/// on and off as the radius passes its threshold, changed how the text under
/// it looked from one frame to the next.
fn content_blur(p: &mut Painter, rect: Rect, corner: Corner, radius: f32, presence: f32) {
    if radius < 0.5 || presence <= 0.001 {
        return;
    }
    let opacity = std::mem::replace(&mut p.opacity, 1.0);
    let mut g = Glass::new(rect, corner, Material::blur(radius)).presence(presence);
    g.full_resolution = true;
    p.glass(&g);
    p.opacity = opacity;
}

/// Below the anchor if it fits, otherwise above, always inside the screen.
fn place(anchor: Rect, size: Vec2, screen: Rect) -> Rect {
    let below = anchor.max.y + 6.0 + size.y <= screen.max.y - 8.0;
    let y = if below || anchor.min.y - size.y < 8.0 { anchor.min.y } else { anchor.max.y - size.y };
    let x = if anchor.center().x > screen.center().x { anchor.max.x - size.x } else { anchor.min.x };
    Rect::from_min_size(vec2(x, y), size).clamp_inside(screen.shrink(8.0))
}

/// Shows `text` in a small bubble above `anchor` after the pointer rests on
/// it. Call it every frame the anchor is hovered.
pub fn tooltip(ctx: &mut Context, id: Id, anchor: Rect, text: &str) {
    if text.is_empty() {
        return;
    }
    let key = id.with("tooltip");
    #[derive(Clone, Copy, Default)]
    struct Since {
        t: f64,
        frame: u64,
    }
    let mut s: Since = ctx.get(key);
    if s.frame + 1 < ctx.frame {
        s.t = ctx.time;
    }
    s.frame = ctx.frame;
    ctx.set(key, s);
    let wait = 0.45;
    if ctx.input.down {
        return;
    }
    let t = ((ctx.time - s.t - wait) / 0.16).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    if t <= 0.0 {
        return;
    }
    // Above the keyboard and clear of the system bars, and never wider than
    // that: a long text is cut.
    let area = ctx.usable_area().shrink(6.0);
    let style = TextStyle::new(12.0).weight(Weight::Medium);
    let mut l = ctx.text.layout(text, &style);
    if l.size.x + 22.0 > area.width() {
        l = ctx.text.layout(text, &style.truncate((area.width() - 22.0).max(20.0)));
    }
    let size = l.size + vec2(22.0, 13.0);
    let mut c = vec2(anchor.center().x, anchor.min.y - 8.0 - size.y * 0.5);
    if c.y - size.y * 0.5 < area.min.y {
        c.y = anchor.max.y + 8.0 + size.y * 0.5;
    }
    let r = Rect::from_center_size(c, size).clamp_inside(area);
    let e = smoothstep(0.0, 1.0, t);
    let r = r.scale_from_center(0.9 + 0.1 * e, 0.9 + 0.1 * e);
    let layer = ctx.layer(Id::new("tooltip"), Order::Tooltip);
    let mut g = Glass::new(r, Corner::Capsule, ctx.theme.thick).presence(e);
    g.material.shadow_radius = 14.0;
    g.material.shadow_y = 5.0;
    let a = ctx.prepare_glass(key, &mut g, false);
    let mut p = ctx.painter(layer, Rect::EVERYTHING);
    p.glass(&g);
    p.text_centered(r, &l, a.surface().text_color().fade(e), 1.0);
}

impl Response {
    /// Show a tooltip while hovered.
    pub fn on_hover_text(self, ui: &mut Ui, text: &str) -> Response {
        if self.hovered {
            tooltip(ui.ctx, self.id, self.rect, text);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::rect;
    use crate::input::Event;
    use crate::widgets::button::Button;
    use crate::widgets::menu::{MenuButton, MenuItem};
    use crate::widgets::panel::region;

    struct Rig {
        ctx: Context,
        t: f64,
        rows: usize,
        menu: Rect,
        below: Rect,
        below_clicked: bool,
        picked: bool,
    }

    impl Rig {
        fn new(rows: usize) -> Self {
            let mut ctx = Context::new();
            ctx.set_insets([0.0, 40.0, 0.0, 16.0, 0.0]);
            Rig {
                ctx,
                t: 0.0,
                rows,
                menu: Rect::NOTHING,
                below: Rect::NOTHING,
                below_clicked: false,
                picked: false,
            }
        }

        fn frame(&mut self, events: &[Event]) {
            self.t += 1.0 / 60.0;
            self.ctx.begin_frame(vec2(360.0, 420.0), 1.0, self.t, events);
            let rows = self.rows;
            let (mut menu, mut below, mut clicked, mut picked) = (self.menu, self.below, false, false);
            region(&mut self.ctx, "page", rect(0.0, 40.0, 360.0, 380.0), |ui| {
                menu = MenuButton::new("Menu")
                    .show(ui, |ui| {
                        for i in 0..rows {
                            picked |= ui.add(MenuItem::new(&format!("Row {i}"))).clicked;
                        }
                    })
                    .rect;
                ui.space(250.0);
                let b = ui.add(Button::new("Below"));
                (below, clicked) = (b.rect, b.clicked);
            });
            (self.menu, self.below) = (menu, below);
            self.below_clicked |= clicked;
            self.picked |= picked;
            self.ctx.end_frame();
        }

        fn wait(&mut self, frames: usize) {
            for _ in 0..frames {
                self.frame(&[]);
            }
        }

        fn tap(&mut self, at: Vec2) {
            self.frame(&[Event::PointerMoved(at)]);
            self.frame(&[Event::PointerDown]);
            self.frame(&[Event::PointerUp]);
        }

        /// The glass shapes drawn in the last frame, in points.
        fn shapes(&self) -> Vec<Rect> {
            let d = &self.ctx.paint.data;
            d.gshapes
                .iter()
                .map(|g| {
                    Rect::from_center_size(vec2(g.center[0], g.center[1]), vec2(g.half[0], g.half[1]) * 2.0)
                })
                .collect()
        }
    }

    #[test]
    fn a_press_outside_an_open_menu_only_dismisses_it() {
        let mut r = Rig::new(3);
        r.wait(3);
        // Without a menu the button below takes a tap.
        r.tap(r.below.center());
        r.wait(3);
        assert!(r.below_clicked, "the button works");
        r.below_clicked = false;
        r.tap(r.menu.center());
        r.wait(90);
        let shown = r.shapes();
        assert!(shown.iter().any(|s| s.height() > 80.0), "the menu is out: {shown:?}");
        // A tap on the button below dismisses the menu and does nothing else.
        r.tap(r.below.center());
        r.wait(3);
        assert!(!r.below_clicked, "the press went through the menu's catch");
        r.wait(90);
        assert!(r.shapes().iter().all(|s| s.height() < 80.0), "the menu is gone");
        // And the button works again.
        r.tap(r.below.center());
        r.wait(3);
        assert!(r.below_clicked, "the button works again");
        assert!(!r.picked);
    }

    #[test]
    fn a_menu_taller_than_the_screen_stays_inside_it() {
        let mut r = Rig::new(40);
        r.wait(3);
        r.tap(r.menu.center());
        r.wait(180);
        let usable = r.ctx.usable_area();
        let menus: Vec<Rect> = r.shapes().into_iter().filter(|s| s.height() > 80.0).collect();
        assert_eq!(menus.len(), 1, "{menus:?}");
        let m = menus[0];
        assert!(m.min.y >= usable.min.y + 7.0 && m.max.y <= usable.max.y - 7.0, "{m:?} in {usable:?}");
    }

    #[test]
    fn the_keyboard_takes_room_from_where_a_menu_may_go() {
        let mut r = Rig::new(40);
        r.ctx.set_insets([0.0, 40.0, 0.0, 16.0, 200.0]);
        r.wait(3);
        r.tap(r.menu.center());
        r.wait(180);
        let usable = r.ctx.usable_area();
        assert!(usable.max.y <= 420.0 - 200.0 + 0.5, "{usable:?}");
        let m = r.shapes().into_iter().find(|s| s.height() > 80.0).expect("the menu is out");
        assert!(m.max.y <= usable.max.y - 7.0, "{m:?} in {usable:?}");
    }

    #[test]
    fn the_morph_opens_and_folds_back_as_measured() {
        // The body's trip, in points, against the iOS recordings: about a
        // tenth of a second in it is near the menu's size, it overshoots a
        // few percent and is still within a point of rest after 0.45 s.
        let mut r = Rig::new(8);
        r.wait(3);
        r.tap(r.menu.center());
        let tallest = |r: &Rig| r.shapes().iter().map(|s| s.height()).fold(0.0, f32::max);
        let mut heights = Vec::new();
        for _ in 0..40 {
            r.frame(&[]);
            heights.push(tallest(&r));
        }
        let rest = *heights.last().unwrap();
        let peak = heights.iter().cloned().fold(0.0, f32::max);
        assert!(peak > rest * 1.01 && peak < rest * 1.08, "a small overshoot: {peak} over {rest}");
        let at = |s: f32| heights[(s * 60.0) as usize - 1];
        assert!(at(0.2) > rest * 0.9, "{heights:?}");
        // Dismissed, it is back in the button within about 0.3 s.
        r.tap(vec2(300.0, 300.0));
        r.wait(24);
        assert!(r.shapes().iter().all(|s| s.height() < 80.0), "folded: {:?}", r.shapes());
    }

    #[test]
    fn the_fold_settles_once_and_then_nothing_moves() {
        // In every motion style alike, the button the menu folds back into
        // keeps its size, comes back towards its place in every frame and
        // never goes away from it again, and is exactly at rest once the
        // settle is over, with nothing moving after that.
        let mut runs = Vec::new();
        for (name, style) in crate::motion::MotionStyle::PRESETS {
            let mut r = Rig::new(4);
            r.ctx.theme.motion = Some(style);
            r.wait(3);
            r.tap(r.menu.center());
            r.wait(60);
            r.tap(vec2(300.0, 300.0));
            let rest = r.menu;
            let mut trail = Vec::new();
            for _ in 0..60 {
                r.frame(&[]);
                let near = |s: &Rect| (s.center() - rest.center()).length();
                let s = r.shapes().into_iter().min_by(|a, b| near(a).total_cmp(&near(b))).unwrap();
                trail.push(s);
            }
            // The fold has landed by 0.3 s; the settle is over by 0.56 s.
            let landed = &trail[20..];
            let lift = (landed[0].center() - rest.center()).length();
            assert!(lift > 1.0, "{name}: the fold pushed the button past its place: {lift}");
            for w in landed.windows(2) {
                let (a, b) = (w[0], w[1]);
                assert!((b.size() - rest.size()).length() < 1e-3, "{name}: the button keeps its size: {b:?}");
                let (da, db) = ((a.center() - rest.center()).length(), (b.center() - rest.center()).length());
                assert!(db <= da + 1e-4, "{name}: never away from its place again: {da} then {db}");
            }
            for s in &trail[36..] {
                assert!((s.center() - rest.center()).length() < 1e-4, "{name}: at rest: {s:?} for {rest:?}");
            }
            runs.push(trail);
        }
        for run in &runs[1..] {
            for (a, b) in run.iter().zip(&runs[0]) {
                assert!((a.center() - b.center()).length() < 1e-4 && (a.size() - b.size()).length() < 1e-4);
            }
        }
    }
}
