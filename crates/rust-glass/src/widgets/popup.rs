//! Popups and tooltips. A popup grows out of the control that opened it.

use crate::animation::Spring;
use crate::color::Color;
use crate::context::{Context, Id, Order, Response, Sense};
use crate::geometry::{Rect, Vec2, lerp, smoothstep, vec2};
use crate::input::Key;
use crate::material::{Corner, Glass, GlassShape, Material};
use crate::motion;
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
    /// A press outside, Back or Escape: it flows back into its button,
    /// unhurried and without a bounce.
    Dismissed,
    /// A row was chosen: it folds back quicker, and the row's action runs
    /// once it has landed.
    Chosen,
    /// Its button moved away or changed size, or the window did: it fades
    /// out where it is.
    Gone,
}

#[derive(Clone, Copy, Default)]
struct PopupState {
    /// Progress of the morph: 0 is the button, 1 the menu. Opening, a timed
    /// curve drives the whole drip, spread and pour; closing, a spring.
    p: Spring,
    /// The opening has landed: the menu holds still.
    reached: bool,
    /// When the opening started, and from where.
    opened_at: f64,
    open_from: f32,
    /// The jelly of the landing: how much taller than at rest.
    jelly: f32,
    /// How much of a solid button's tint the menu still has while opening.
    tint_solid: f32,
    size: Vec2,
    live: bool,
    anchor: Rect,
    screen: Vec2,
    close: Close,
    /// The row chosen, delivered once the fold has landed.
    chosen: Option<Id>,
    deliver: Option<Id>,
    gone_at: f64,
    /// Frame in which it opened, so the opening click does not close it.
    born: u64,
}

/// How close to the menu the opening spring comes before it is let go.
const MORPH_REST: f32 = 0.002;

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
/// the button takes its glass back without a step in color or shade.
#[derive(Clone, Copy)]
struct Look {
    frame: u64,
    material: Material,
    darkness: f32,
    shadow_boost: f32,
}

/// Called by a button that has handed its glass over (see [`hand_over`]),
/// every frame, with the material and the prepared glass it would draw.
pub fn publish_look(ctx: &mut Context, id: Id, material: Material, glass: &Glass) {
    let look = Look { frame: ctx.frame, material, darkness: glass.darkness, shadow_boost: glass.shadow_boost };
    ctx.set(id.with("look"), Some(look));
}

/// How far a popup has formed, 0 to 1. The anchor fades out with it.
pub fn popup_progress(ctx: &mut Context, id: Id) -> f32 {
    let s: PopupState = ctx.get(id.with("popup"));
    if s.live { s.p.value.clamp(0.0, 1.0) } else { 0.0 }
}

/// How far a drop grows past its button before it spreads, in points: about
/// 1.8 cm on a phone.
const PEEK: f32 = 113.0;

/// The shape of the morph at a moment.
struct Morph {
    /// The drop or menu.
    body: Rect,
    radius: f32,
    /// The button's shape, melting into the body, if anything is left of it.
    button: Option<Rect>,
    /// How strongly the two fuse into one, in points.
    fuse: f32,
    /// Drip, spread and pour, each 0 to 1.
    drip: f32,
    spread: f32,
    pour: f32,
}

fn ease(x: f32) -> f32 {
    smoothstep(0.0, 1.0, x.clamp(0.0, 1.0))
}

/// The morph from `anchor` (the button) to `full` (the menu at rest) at
/// progress `p`. `reached` keeps the path at its end while it swings past;
/// `measured` is false until the menu's height is known, which holds the
/// pour back.
fn morph(anchor: Rect, full: Rect, p: f32, reached: bool, measured: bool, jelly: f32) -> Morph {
    let pv = if reached { 1.0 } else { p.clamp(0.0, 1.0) };
    // Three overlapping slices of one value, so the speed flows from one
    // movement into the next without a stop.
    let drip = ease(pv / 0.38);
    let spread = ease((pv - 0.16) / 0.46);
    let pour = if measured { ease((pv - 0.36) / 0.64) } else { 0.0 };

    let c = anchor.center();
    let (w, h) = (anchor.width(), anchor.height());
    let r0 = w.min(h) * 0.5;
    let down = full.center().y >= c.y;
    let dir = if down { 1.0 } else { -1.0 };
    let (near_anchor, far_anchor) =
        if down { (anchor.min.y, anchor.max.y) } else { (anchor.max.y, anchor.min.y) };
    let (near_full, far_full) = if down { (full.min.y, full.max.y) } else { (full.max.y, full.min.y) };
    let peek = PEEK.min((full.height() - h).max(0.0));

    // Drip: a drop born as a small core in the middle of the button, growing
    // towards the menu's side until it peeks out past the button.
    // As wide as a drop out of a button this tall, however wide the button:
    // out of a wide one (a combo box across the screen) a huge blob would
    // swell slowly where a small button shows a quick drop.
    let drop_w = lerp((0.5 * w).min(h), (0.86 * w).min(1.6 * h), drip);
    let near = lerp(c.y - dir * 0.25 * h, near_anchor, drip);
    let far = lerp(c.y + dir * 0.25 * h, far_anchor + dir * peek, drip);
    // Spread: out to the menu's width, its near edge to the menu's.
    let left = lerp(c.x - drop_w * 0.5, full.min.x, spread);
    let right = lerp(c.x + drop_w * 0.5, full.max.x, spread);
    let near = lerp(near, near_full, spread);
    // Pour: the far edge runs on to the menu's full height.
    let far = far + (far_full - far_anchor - dir * peek) * pour;
    let mut body = Rect { min: vec2(left, near.min(far)), max: vec2(right, near.max(far)) };
    // Jelly as it lands: taller and narrower and back, keeping its volume,
    // pinned at the button's corner like gel hanging from what it is stuck to.
    if jelly != 0.0 {
        let (bw, bh) = (body.width() * (1.0 - 0.4 * jelly), body.height() * (1.0 + jelly));
        let right_side = (full.max.x - anchor.max.x).abs() < (full.min.x - anchor.min.x).abs();
        let x0 = if right_side { body.max.x - bw } else { body.min.x };
        let y0 = if down { body.min.y } else { body.max.y - bh };
        body = Rect::from_min_size(vec2(x0, y0), vec2(bw, bh));
    }

    let radius = (body.width().min(body.height()) * 0.5).min(lerp(r0, 22.0, pour));
    // The button melts into the menu as it pours, joined by a neck of glass
    // while the drop is out.
    let left_of_button = 1.0 - pour;
    let button = (left_of_button > 0.002).then(|| Rect::from_center_size(c, anchor.size() * left_of_button));
    let fuse = 22.0 * ease(drip / 0.35) * left_of_button;
    Morph { body, radius, button, fuse, drip, spread, pour }
}

/// Glass that morphs out of `anchor`, its button, while
/// [`Context::popup_open`] is set for `id`: a drop drips out of the button,
/// spreads and pours into the menu, all on one spring, and swings like jelly
/// once there. Dismissed, it flows back into the button without a bounce; a
/// chosen [`MenuItem`](crate::widgets::menu::MenuItem) folds it back quicker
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
        return;
    }
    let now = ctx.time;
    if open && (!s.live || s.close != Close::No) {
        if !s.live {
            s = PopupState {
                p: Spring::new(0.0),
                tint_solid: 1.0,
                size: s.size,
                live: true,
                anchor,
                screen: ctx.screen.size(),
                born: ctx.frame,
                ..Default::default()
            };
        }
        if s.close != Close::No {
            // Opened again while folding: the tint goes on from where it is.
            let pv = if s.reached { 1.0 } else { s.p.value.clamp(0.0, 1.0) };
            s.tint_solid = 1.0 - smoothstep(0.5, 1.0, pv);
        }
        // The opening runs from wherever the morph is.
        s.opened_at = now;
        s.open_from = s.p.value.clamp(0.0, 1.0);
        s.reached = false;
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
    let anchor = if s.close == Close::Gone { s.anchor.translate(anchor.min - s.anchor.min) } else { anchor };
    s.anchor = anchor;
    if !open && s.close == Close::No {
        s.close = Close::Dismissed;
    }

    let moving = if s.close == Close::No {
        // Opening: one spring from wherever the morph is, the search bar's,
        // the same in every motion style. It sets off at once, so the
        // button's swell flows straight into the drop, and lands with a
        // little give that swings the menu's height, as jelly.
        let tuning = ctx.tuning(motion::glass::morph_open_fixed());
        let moving = s.p.step_within(1.0, tuning, ctx.dt, MORPH_REST);
        s.reached = s.p.value >= 1.0;
        // A solid button's tint holds while the drop sets off and melts into
        // the glass of the menu as it pours.
        s.tint_solid = s.tint_solid.min(1.0 - smoothstep(0.35, 1.0, s.p.value));
        // Past the menu the spring swings its height, as jelly does.
        s.jelly = 0.24 * (s.p.value - 1.0).clamp(-0.4, 0.4);
        moving
    } else {
        // Closing runs the same path back, pour, spread, then drip, on a
        // spring that never bounces: off at once, easing into the button.
        let (target, tuning, rest) = match s.close {
            Close::Dismissed => (0.0, motion::glass::morph_close_fixed(), motion::glass::MORPH_CLOSE_REST),
            Close::Chosen => (0.0, motion::glass::morph_chosen_fixed(), motion::glass::MORPH_CHOSEN_REST),
            _ => (s.p.value, motion::glass::morph_close_fixed(), 1.0),
        };
        s.reached = false;
        s.close != Close::Gone && s.p.step_within(target, ctx.tuning(tuning), ctx.dt, rest)
    };
    // Melting away: a morph whose button is gone fades over 150 ms; one
    // without a button (a context menu) melts over the last 110 ms.
    let gone = if s.close == Close::Gone { 1.0 - ((now - s.gone_at) / 0.150) as f32 } else { 1.0 };
    // Folded back: this frame still draws it, as the button, which takes its
    // glass back from the next frame on.
    let finished = (s.close == Close::Dismissed || s.close == Close::Chosen) && !moving;
    if gone <= 0.0 {
        s.live = false;
        if s.close == Close::Chosen {
            s.deliver = s.chosen.take();
        }
        ctx.set(key, s);
        ctx.request_repaint();
        return;
    }
    if moving || s.close == Close::Gone {
        ctx.request_repaint();
    }

    let p = s.p.value;
    let size = if s.size == Vec2::ZERO { vec2(width, 60.0) } else { s.size };
    // Below the button if it fits, otherwise above, clear of system bars and
    // of the keyboard. A menu taller than that shows as much as fits, and
    // its rows scroll.
    let area = ctx.usable_area();
    let most = (area.height() - 16.0).max(60.0);
    let scrolls = size.y > most;
    let full = place(anchor, vec2(size.x, size.y.min(most)), area);
    let young = ctx.frame <= s.born + 1;
    let jelly = if s.close == Close::No && !ctx.theme.reduce_motion { s.jelly } else { 0.0 };
    // The drop sets off from the button's shape now, swollen by a long press
    // as it may be, while the menu's place stays that of the button at rest,
    // so the menu does not slide as the swelling goes down.
    let current: Option<(u64, Rect)> = ctx.get(id.with("shape"));
    let button = current.filter(|c| c.0 == ctx.frame).map_or(anchor, |c| c.1);
    let shape = morph(button, full, p, s.reached, s.size != Vec2::ZERO, jelly);
    let pv = if s.reached { 1.0 } else { p.clamp(0.0, 1.0) };
    let layer = ctx.layer(key, Order::Popup);
    // A press outside an open menu only dismisses it, as on iOS: a catch
    // over the whole window takes the press, so what is under the menu does
    // not act on it, and the page behind does not scroll. It comes before the
    // menu's own areas, which win where they overlap it. The opening press is
    // over by the second frame.
    if open && !young && s.close == Close::No {
        ctx.interact(key.with("catch"), Rect::EVERYTHING, Rect::EVERYTHING, layer, Sense::Hover);
    }
    ctx.interact(key.with("block"), shape.body.union(anchor), Rect::EVERYTHING, layer, Sense::Hover);

    // The glass is the button's at p = 0, and turns into the menu's: the
    // wash comes in after the liquid shape has.
    let wash = ((pv - 0.08) / 0.4).clamp(0.0, 1.0);
    let mut mat = ctx.theme.regular.lerp(&ctx.theme.thick, wash);
    // It starts as the button, in the user's glass style, and becomes a menu
    // that reads in every style: a Lite or Crystal menu would not.
    mat.style_response = 1.0 - wash;
    // The morph casts no shadow and has no shade inside it: no drop shadow,
    // no inner shadow, no dark line inside its outline. Through the glass of
    // the forming menu they read as dark smudges. Out of a button it starts
    // as the button, with the button's, and sheds them as the drop sets off.
    let from_button = handed(ctx, id);
    let shade = if from_button { 1.0 - smoothstep(0.0, 0.2, pv) } else { 0.0 };
    mat.shadow *= shade;
    mat.inner_shadow *= shade;
    mat.dark_edge *= shade;
    mat.light_spill *= shade;
    // The menu's edge bends little: a strong lens there pulls the darker
    // things just outside it in, a band that reads as a shadow inside the
    // edge. The drop keeps its liquid bend while it forms.
    let formed = smoothstep(0.35, 0.9, pv);
    mat.refraction *= 1.0 - 0.75 * formed;
    mat.outer_refraction *= 1.0 - formed;
    // A solid tinted button stays solid at the button's end and holds its
    // tint through the last half of the fold.
    let tint: Option<Color> = ctx.get(id.with("tint"));
    if let Some(c) = tint {
        // Opening: the tint melts away on its own spring. Closing: it is
        // held through the last half of the fold.
        let solid = if s.close == Close::No { s.tint_solid } else { 1.0 - smoothstep(0.5, 1.0, pv) };
        mat = mat.lerp(&crate::widgets::button::tinted(mat, c), solid);
    }
    // A little livelier while it travels: tied to the path, never to the
    // jelly, or the page behind would flicker with every swing.
    let lively =
        (std::f32::consts::PI * ((shape.drip + shape.spread + shape.pour) / 3.0).clamp(0.0, 1.0)).sin();
    mat.refraction *= 1.0 + 0.17 * lively;
    mat.blur *= 1.0 + 0.12 * lively;
    // Out of a button the morph is the button from the start; out of nothing
    // (a context menu at the finger) it fades in as it grows.
    let presence = if from_button { 1.0 } else { popup_presence(p) } * gone.clamp(0.0, 1.0);
    let mut shapes = vec![GlassShape::new(shape.body, Corner::Radius(shape.radius))];
    // The lens is as deep as the smallest shape allows. The drop sets off
    // from inside the button, where it adds no edge: it limits the depth
    // only as far as it shows outside the button, so at the button's end
    // the morph is exactly as deep as the button, and the button hands its
    // glass over and takes it back without a step.
    let mut depth_half = None;
    if let Some(b) = shape.button {
        shapes.insert(0, GlassShape::new(b, Corner::Capsule));
        let half = |r: Rect| r.width().min(r.height()) * 0.5;
        let area = |r: Rect| r.width().max(0.0) * r.height().max(0.0);
        let inside = (area(b.intersect(shape.body)) / area(shape.body).max(1e-3)).clamp(0.0, 1.0);
        let drop = half(shape.body) + (half(b) - half(shape.body)).max(0.0) * inside;
        depth_half = Some(half(b).min(drop));
        // Wholly inside, the drop shows nothing: the glass is the button's.
        if inside >= 0.999 {
            shapes.truncate(1);
        }
    }
    let mut g = Glass::group(shapes, mat).fuse(shape.fuse.max(0.001)).presence(presence);
    g.depth_half = depth_half;
    let a = ctx.prepare_glass(key, &mut g, false);
    // At the button's end it is the button's glass exactly: its material,
    // tint and shade over what is behind it. Without it the button, taking
    // its glass back, changed color a moment after the fold landed (a color
    // swatch went dark, Crystal glass went to Default and back).
    if from_button
        && let Some(look) = ctx.get::<Option<Look>>(id.with("look"))
        && look.frame + 1 >= ctx.frame
    {
        let k = 1.0 - smoothstep(0.0, 0.3, pv);
        g.material = g.material.lerp(&look.material, k);
        g.darkness += (look.darkness - g.darkness) * k;
        g.shadow_boost += (look.shadow_boost - g.shadow_boost) * k;
    }
    ctx.painter(layer, Rect::EVERYTHING).glass(&g);

    // The rows are laid out once, at the menu's resting place, and revealed
    // through the glass's current shape.
    let show = smoothstep(0.55, 0.90, pv) * gone.clamp(0.0, 1.0);
    let mut used = size;
    if open || show > 0.01 {
        let mut ui =
            Ui::new(ctx, layer, key, Rect { min: full.min + vec2(8.0, 8.0), max: full.max - vec2(8.0, 8.0) });
        ui.max_rect.max.y = 1.0e5;
        // The jelly never clips the rows: they sit well inside its swing.
        let reveal = if jelly != 0.0 && p >= 0.97 { shape.body.union(full) } else { shape.body };
        ui.clip = reveal.shrink(1.0);
        ui.mask = ui.painter().add_mask(reveal.shrink(1.0), shape.radius, false, Default::default());
        ui.opacity = show;
        ui.surface = a.surface();
        ui.spacing = 2.0;
        ui.ctx.popup_stack.push(key);
        let outer_fit = std::mem::replace(&mut ui.ctx.menu_fit, 0.0);
        // The height the rows want, which a scroll area inside the menu
        // hides when the menu is capped.
        let mut rows = 0.0;
        if scrolls {
            ScrollArea::new().id("rows").height(full.height() - 16.0).fade(14.0, 14.0).show(&mut ui, |ui| {
                f(ui);
                rows = ui.used().height();
            });
        } else {
            f(&mut ui);
            rows = ui.used().height();
        }
        let fit = std::mem::replace(&mut ui.ctx.menu_fit, outer_fit);
        ui.ctx.popup_stack.pop();
        // As wide as asked, and never narrower than its rows need, within
        // the screen. It settles while the rows are still hidden.
        let widest = (ui.ctx.safe_area.width() - 16.0).max(width);
        used = vec2(width.max(fit + 16.0).min(widest), rows + 16.0);
    }
    // A row was chosen: fold back quicker, and report it once landed.
    if let Some(item) = ctx.chosen_row.take() {
        s.close = Close::Chosen;
        s.chosen = Some(item);
        if open {
            ctx.set_popup(id, false);
        }
        ctx.request_repaint();
    }
    // The content comes into focus as the menu opens. The blur fades with
    // the glass, so it never outlasts it.
    // It is gone before the button's glyph comes back at the end of a fold.
    let blur = BLUR_WHILE_FORMING * (1.0 - smoothstep(0.30, 0.95, pv));
    let inside = Corner::Radius((shape.radius - 1.0).max(0.0));
    let blur_presence = presence * smoothstep(0.18, 0.36, pv);
    forming_blur(
        &mut ctx.painter(layer, Rect::EVERYTHING),
        shape.body.shrink(1.0),
        inside,
        blur,
        blur_presence,
    );
    if (used - s.size).length() > 0.5 {
        s.size = used;
        ctx.request_repaint();
    }
    if finished {
        s.live = false;
        if s.close == Close::Chosen {
            s.deliver = s.chosen.take();
        }
        ctx.request_repaint();
    }
    ctx.set(key, s);
    if open && !young && s.close == Close::No {
        let outside = ctx.pressed_outside(shape.body.union(anchor));
        if outside || ctx.input.take_key(Key::Escape) {
            ctx.set_popup(id, false);
        }
    }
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
            Rig { ctx, t: 0.0, rows, menu: Rect::NOTHING, below: Rect::NOTHING, below_clicked: false, picked: false }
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
                .map(|g| Rect::from_center_size(vec2(g.center[0], g.center[1]), vec2(g.half[0], g.half[1]) * 2.0))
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
}
