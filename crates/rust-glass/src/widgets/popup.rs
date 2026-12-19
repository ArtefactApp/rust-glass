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
    /// Progress of the morph: 0 is the button, 1 the menu. One spring drives
    /// the whole drip, spread, pour and jelly.
    p: Spring,
    /// The progress has reached 1 while opening: from then the swing past
    /// it is jelly, not the path running back.
    reached: bool,
    /// The jelly: the swing of the menu once it has landed, around 0.
    jelly: Spring,
    /// How much of a solid button's tint the menu still has while opening.
    tint_fade: Spring,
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
    let drop_w = lerp(0.5 * w, 0.86 * w, drip);
    let near = lerp(c.y - dir * 0.25 * h, near_anchor, drip);
    let far = lerp(c.y + dir * 0.25 * h, far_anchor + dir * peek, drip);
    // Spread: out to the menu's width, its near edge to the menu's.
    let left = lerp(c.x - drop_w * 0.5, full.min.x, spread);
    let right = lerp(c.x + drop_w * 0.5, full.max.x, spread);
    let near = lerp(near, near_full, spread);
    // Pour: the far edge runs on to the menu's full height.
    let far = far + (far_full - far_anchor - dir * peek) * pour;
    let mut body = Rect { min: vec2(left, near.min(far)), max: vec2(right, near.max(far)) };

    // Jelly: the swing past rest is the settling. Taller and narrower, it
    // keeps its volume, pinned at the button's corner like gel hanging from
    // what it is stuck to.
    if reached {
        let jelly = jelly.clamp(-0.4, 0.4);
        let (bw, bh) = (body.width() * (1.0 - 0.10 * jelly), body.height() * (1.0 + 0.24 * jelly));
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
                jelly: Spring::new(0.0),
                tint_fade: Spring::new(1.0),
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
            s.tint_fade = Spring::new(1.0 - smoothstep(0.5, 1.0, pv));
        }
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

    let m = ctx.motion();
    let (target, tuning, rest) = match s.close {
        // Opening runs the path at the pace of the dismiss, unhurried; the
        // bounce of morph_open is the jelly once it lands.
        Close::No => (1.0, motion::glass::morph_unfold(&m), motion::glass::REST),
        Close::Dismissed => (0.0, motion::glass::morph_close(&m), motion::glass::MORPH_CLOSE_REST),
        Close::Chosen => (0.0, motion::glass::morph_chosen(&m), motion::glass::MORPH_CHOSEN_REST),
        Close::Gone => (s.p.value, motion::glass::morph_close(&m), 1.0),
    };
    let mut moving = s.close != Close::Gone && s.p.step_within(target, ctx.tuning(tuning), ctx.dt, rest);
    if s.close == Close::No && s.p.value >= 0.985 && !s.reached {
        // Landed: the menu swings past rest as much as morph_open overshoots
        // at this style, and settles on it.
        s.reached = true;
        let t = ctx.tuning(motion::glass::morph_open(&m));
        let z = t.damping.clamp(0.05, 0.999);
        let w = std::f32::consts::TAU / t.response.max(0.01);
        let root = (1.0 - z * z).sqrt();
        let overshoot = (-z * std::f32::consts::PI / root).exp().min(0.4);
        let peak_at = (root / z).atan() / (w * root);
        s.jelly = Spring::new(0.0);
        s.jelly.velocity = overshoot * w / (-z * w * peak_at).exp();
    }
    if s.close == Close::No && s.reached {
        moving |=
            s.jelly.step_within(0.0, ctx.tuning(motion::glass::morph_open(&m)), ctx.dt, motion::glass::REST);
    }
    if s.close != Close::No {
        // Closing runs the same path back: pour, spread, then drip.
        s.reached = false;
        s.jelly = Spring::new(0.0);
    }
    // A solid button's tint melts into the glass of the menu on a spring of
    // its own while opening, however quick the shape is.
    if s.close == Close::No {
        moving |= s.tint_fade.step_within(0.0, m.spring_fixed(1.0, 110.0), ctx.dt, 0.002);
    }
    // Melting away: a morph whose button is gone fades over 150 ms; one
    // without a button (a context menu) melts over the last 110 ms.
    let gone = if s.close == Close::Gone { 1.0 - ((now - s.gone_at) / 0.150) as f32 } else { 1.0 };
    let closed = (s.close == Close::Dismissed || s.close == Close::Chosen) && !moving;
    if closed || gone <= 0.0 {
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
    // Below the button if it fits, otherwise above, clear of system bars.
    let full = place(anchor, size, ctx.safe_area);
    let shape = morph(anchor, full, p, s.reached, s.size != Vec2::ZERO, s.jelly.value);
    let pv = if s.reached { 1.0 } else { p.clamp(0.0, 1.0) };
    let layer = ctx.layer(key, Order::Popup);
    ctx.interact(key.with("block"), shape.body.union(anchor), Rect::EVERYTHING, layer, Sense::Hover);

    // The glass is the button's at p = 0, and turns into the menu's: the
    // wash comes in after the liquid shape has.
    let wash = ((pv - 0.08) / 0.4).clamp(0.0, 1.0);
    let mut mat = ctx.theme.regular.lerp(&ctx.theme.thick, wash);
    // A solid tinted button stays solid at the button's end and holds its
    // tint through the last half of the fold.
    let tint: Option<Color> = ctx.get(id.with("tint"));
    if let Some(c) = tint {
        // Opening: the tint melts away on its own spring. Closing: it is
        // held through the last half of the fold.
        let solid = if s.close == Close::No { s.tint_fade.value } else { 1.0 - smoothstep(0.5, 1.0, pv) };
        mat = mat.lerp(&crate::widgets::button::tinted(mat, c), solid);
    }
    // A little livelier while it travels: tied to the path, never to the
    // jelly, or the page behind would flicker with every swing.
    let lively =
        (std::f32::consts::PI * ((shape.drip + shape.spread + shape.pour) / 3.0).clamp(0.0, 1.0)).sin();
    mat.refraction *= 1.0 + 0.17 * lively;
    mat.blur *= 1.0 + 0.12 * lively;
    let presence = popup_presence(p) * gone.clamp(0.0, 1.0);
    let mut shapes = vec![GlassShape::new(shape.body, Corner::Radius(shape.radius))];
    if let Some(b) = shape.button {
        shapes.insert(0, GlassShape::new(b, Corner::Capsule));
    }
    let mut g = Glass::group(shapes, mat).fuse(shape.fuse.max(0.001)).presence(presence);
    let a = ctx.prepare_glass(key, &mut g, false);
    ctx.painter(layer, Rect::EVERYTHING).glass(&g);

    // The rows are laid out once, at the menu's resting place, and revealed
    // through the glass's current shape.
    let show = smoothstep(0.55, 0.90, pv) * gone.clamp(0.0, 1.0);
    let mut used = size;
    if open || show > 0.01 {
        let mut ui =
            Ui::new(ctx, layer, key, Rect { min: full.min + vec2(8.0, 8.0), max: full.max - vec2(8.0, 8.0) });
        ui.max_rect.max.y = 1.0e5;
        ui.clip = shape.body.shrink(1.0);
        ui.mask = ui.painter().add_mask(shape.body.shrink(1.0), shape.radius, false, Default::default());
        ui.opacity = show;
        ui.surface = a.surface();
        ui.spacing = 2.0;
        ui.ctx.popup_stack.push(key);
        f(&mut ui);
        ui.ctx.popup_stack.pop();
        used = vec2(width, ui.used().height() + 16.0);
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
    let young = ctx.frame <= s.born + 1;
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
    let l = ctx.text.layout(text, &TextStyle::new(12.0).weight(Weight::Medium));
    let size = l.size + vec2(22.0, 13.0);
    let mut c = vec2(anchor.center().x, anchor.min.y - 8.0 - size.y * 0.5);
    if c.y - size.y * 0.5 < 6.0 {
        c.y = anchor.max.y + 8.0 + size.y * 0.5;
    }
    let r = Rect::from_center_size(c, size).clamp_inside(ctx.screen.shrink(6.0));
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
