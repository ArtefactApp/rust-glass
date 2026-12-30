//! A round glass search button that morphs into a search bar.

use crate::animation::{Spring, Tuning};
use crate::context::{Id, Response, Sense};
use crate::geometry::{Rect, Vec2, lerp, smoothstep, vec2};
use crate::haptics::Feel;
use crate::icon::Icon;
use crate::input::Key;
use crate::material::{Corner, Glass, GlassShape};
use crate::motion;
use crate::ui::Ui;
use crate::widgets::press::PressEffect;
use crate::widgets::text_edit::TextEdit;

/// A round glass button with a magnifier that, tapped, stretches into a
/// search bar: the glass swells sideways on a spring, the magnifier slides
/// to the start, the field takes the keyboard, and a round close button
/// drips off its end. Closing pours it all back into the button and clears
/// the query.
///
/// It grows towards the end of the row it is in, by default to the room
/// left there (at most 420 points), pushing what follows it along.
///
/// ```
/// # use rust_glass::prelude::*;
/// # fn f(ui: &mut Ui, query: &mut String) {
/// let r = SearchButton::new(query).hint("Search files").show(ui);
/// if r.open && r.changed {
///     // Filter with `query`.
/// }
/// # }
/// ```
pub struct SearchButton<'a> {
    text: &'a mut String,
    hint: &'a str,
    width: Option<f32>,
    open: Option<&'a mut bool>,
}

/// What a [`SearchButton`] did this frame.
#[derive(Clone, Copy, Debug)]
pub struct SearchResponse {
    /// The button and bar.
    pub response: Response,
    /// The bar is out, or on its way out.
    pub open: bool,
    /// The query changed.
    pub changed: bool,
    /// Enter was pressed in the field.
    pub submitted: bool,
}

#[derive(Clone, Copy, Default)]
struct State {
    open: bool,
    /// 0 is the button, 1 the bar. Swings past 1 at a bouncy style.
    p: Spring,
    /// The field takes the keyboard on the next frame.
    focus: bool,
    /// The close button: 0 inside the bar's end, 1 parted from it. It
    /// leaves and comes back on a spring of its own, as a split button's
    /// drops do.
    drop: Spring,
    /// The field's id, once it has been shown.
    field: Option<Id>,
    /// The field had the keyboard last frame.
    had_focus: bool,
}

impl<'a> SearchButton<'a> {
    /// A search button for `text`, the query.
    pub fn new(text: &'a mut String) -> Self {
        Self { text, hint: "Search", width: None, open: None }
    }
    /// Shows `hint` while the field is empty.
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }
    /// The width of the open bar, close button included.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// Keeps the open state in `open`, so the app can open or close it.
    pub fn open(mut self, open: &'a mut bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Shows the button, or the bar it has become.
    pub fn show(self, ui: &mut Ui) -> SearchResponse {
        let h = ui.ctx.theme.control_height;
        let gap = 8.0;
        let id = ui.next_id();
        let key = id.with("search");
        let mut s: State = ui.ctx.get(key);
        if let Some(o) = &self.open
            && **o != s.open
        {
            s.open = **o;
            s.focus = s.open;
        }

        // The room the bar may take: the rest of the row it is in, within
        // what is visible. In a row that scrolls sideways the clip also
        // covers the room around the area, which is faded: the bar stops
        // short of the edge of the area itself.
        let start = ui.next_pos();
        let mut end = ui.max_rect.max.x.min(ui.clip.max.x).min(ui.ctx.screen.max.x);
        if let Some(view) = ui.ctx.scroll_view_x(ui.layer, start.y + h * 0.5) {
            end = end.min(view.max.x - 8.0);
        }
        let close_w = h;
        // The least a bar can be: the button and the close button beside it.
        let least = h + gap + close_w;
        let room = (end - start.x).max(least);
        let full = self.width.unwrap_or(room.min(420.0)).max(least);

        let m = ui.ctx.motion();
        // The bar unfolds on the split button's spring (a period of 0.40 s)
        // with the style's give. It folds exactly as the split button's
        // drops fold: at once, on their spring, together with the close
        // button, so the fold is one motion with no pause in it. It cannot
        // fold past the button, so it lands without a bounce.
        let pace = (std::f32::consts::TAU / 0.40).powi(2);
        let tuning = if s.open { m.spring(0.72, pace) } else { Tuning::new(0.34, 1.0) };
        let tuning = ui.ctx.tuning(tuning);
        let target = s.open as u32 as f32;
        if s.p.step_within(target, tuning, ui.ctx.dt, motion::glass::REST) {
            ui.ctx.request_repaint();
        }
        // The close button sets off the moment the bar is fully out, on the
        // split button's spring, and folds back with the bar. Once it has set
        // off it keeps going, though the bar's swing dips under full again.
        let drop_target = (s.open && (s.p.value >= 0.99 || s.drop.value > 0.0)) as u32 as f32;
        let drop_tuning = ui.ctx.tuning(if s.open { Tuning::new(0.40, 0.72) } else { Tuning::new(0.26, 1.0) });
        if s.drop.step_within(drop_target, drop_tuning, ui.ctx.dt, 0.002) {
            ui.ctx.request_repaint();
        }
        // Past the bar's width the swing is a third as large: a bar is wide,
        // and a quarter of it is a jump, where a little give reads as liquid.
        let p = if s.p.value > 1.0 { 1.0 + (s.p.value - 1.0) * 0.3 } else { s.p.value };
        let pc = p.clamp(0.0, 1.0);
        // The bar swings past its width with the style, never below the button.
        let bar_w = (h + (full - close_w - gap - h) * p).max(h);
        let t = s.drop.value;
        let drip = t.clamp(0.0, 1.0);
        let width = bar_w + (close_w + gap) * drip;
        let r = ui.allocate_response(vec2(width, h), Sense::Click);
        let rest = Rect::from_min_size(r.rect.min, vec2(h, h));

        // The button: a press that swells it, then it opens.
        let press_r = Response { rect: rest, ..r };
        let gel = PressEffect::update(ui.ctx, &press_r, if s.open { 0.0 } else { 1.0 });
        if r.clicked && !s.open {
            s.open = true;
            s.focus = true;
            ui.ctx.haptic(Feel::Rise);
            PressEffect::settle(ui.ctx, r.id);
        }

        // A gentle squash while it stretches: taller as it slows, flatter as
        // it races, never enough to read as anything but liquid.
        let speed = s.p.velocity.abs().min(6.0) / 6.0;
        // It fades out as the bar reaches the button, so the bar becomes the
        // button without a step.
        let squash = if ui.ctx.theme.reduce_motion { 0.0 } else { 0.06 * speed * m.stretch() }
            * smoothstep(0.0, 0.15, pc);
        // Opening, the button's swell flows into the bar from the start;
        // folding, the bar is the button only once it is all the way in.
        let as_button = if s.open { p < 0.02 } else { p <= 0.0 };
        let bar_h = h * (1.0 - squash);
        let closed = 1.0 - smoothstep(0.0, 0.25, pc);
        let bar = if as_button {
            gel.rect
        } else {
            Rect::from_min_size(vec2(r.rect.min.x, r.rect.center().y - bar_h * 0.5), vec2(bar_w, bar_h))
        };

        // The close button, as a split button's drop: it sets off inside the
        // bar's end, small, grows as it pulls away, swings a little past its
        // place, and is joined to the bar by a neck of glass only while it is
        // on its way.
        let close_c = vec2(bar.max.x - h * 0.5 + (gap + close_w) * t, r.rect.center().y);
        let close_rest = Rect::from_center_size(close_c, Vec2::splat(close_w * (0.45 + 0.55 * drip)));
        let x = ui.interact(
            id.with("close"),
            if s.open && drip > 0.5 { close_rest } else { Rect::NOTHING },
            if s.open { Sense::Click } else { Sense::Hover },
        );
        let close_gel =
            PressEffect::update(ui.ctx, &Response { rect: close_rest, ..x }, if s.open { 1.0 } else { 0.0 });
        let close = close_gel.rect;
        let mut shapes = vec![GlassShape::new(bar, Corner::Capsule)];
        if drip > 0.001 {
            shapes.push(GlassShape::new(close, Corner::Capsule));
        }
        let fuse = 22.0 * smoothstep(0.0, 0.25, drip) * (1.0 - smoothstep(0.55, 0.96, drip));
        let mut g = Glass::group(shapes, ui.ctx.theme.regular).fuse(fuse.max(0.001));
        g.glow = close_gel.glow;
        let a = ui.ctx.prepare_glass(id, &mut g, true);
        if as_button {
            gel.apply(&mut g);
        }
        ui.painter().glass(&g);
        let surface = a.surface();

        // The magnifier slides from the middle of the button to the start of
        // the bar.
        let icon_at = vec2(lerp(rest.center().x, bar.min.x + 22.0, smoothstep(0.0, 0.6, pc)), bar.center().y);
        let icon_c = surface.text_color().lerp(surface.secondary_color(), pc);
        ui.painter().icon(icon_at, 17.0 * lerp(gel.scale, 0.94, pc), Icon::Search, icon_c);

        // The field, once there is room for it.
        let mut changed = false;
        let mut submitted = false;
        let show_field = s.open || p > 0.3;
        if show_field {
            let fade = smoothstep(0.45, 0.9, pc);
            let field_rect = Rect { min: bar.min, max: vec2(bar.max.x, bar.min.y + h) };
            let before = self.text.clone();
            // The field lets go of the keyboard on Enter and Escape as it
            // reads them, so ask whether it had it before.
            let was_focused = s.field.is_some() && ui.ctx.focus == s.field;
            let hint = self.hint;
            let text = &mut *self.text;
            let fr = ui.row_in_rect("field", field_rect, |ui| {
                ui.opacity *= fade;
                ui.surface = surface;
                ui.add(
                    TextEdit::new(text).hint(hint).icon(Icon::Search).frameless().width(field_rect.width()),
                )
            });
            s.field = Some(fr.id);
            if s.focus {
                ui.ctx.set_focus(Some(fr.id));
                s.focus = false;
            }
            changed = before != *self.text;
            let focused = ui.ctx.focus == Some(fr.id);
            if was_focused && ui.ctx.input.take_key(Key::Enter) {
                submitted = true;
            }
            // Back or Escape, or the keyboard closed on an empty query, puts
            // it back, before Back reaches the screen behind.
            let escaped = was_focused && ui.ctx.input.take_key(Key::Escape);
            let let_go = s.had_focus && !focused && self.text.is_empty() && s.open;
            if escaped || let_go {
                close_search(ui, &mut s, self.text, &mut changed);
            }
            s.had_focus = focused;
        }

        // The close button.
        if drip > 0.05 {
            if let Some(n) = ui.access(x.id, crate::accessibility::Role::Button, close) {
                n.label("Close search");
            }
            if x.clicked && s.open {
                close_search(ui, &mut s, self.text, &mut changed);
            }
            let k = close_gel.scale * (0.45 + 0.55 * drip);
            ui.painter().icon(close.center(), 15.0 * k, Icon::Close, surface.text_color().fade(drip));
        }

        if let Some(n) = ui.access(r.id, crate::accessibility::Role::Button, rest)
            && !s.open
        {
            n.label("Search");
        }
        if closed > 0.0 {
            ui.focus_ring(r.id, rest, Corner::Capsule);
        }
        if let Some(o) = self.open {
            *o = s.open;
        }
        let open = s.open || p > 0.01 || drip > 0.01;
        ui.ctx.set(key, s);
        SearchResponse { response: r, open, changed, submitted }
    }
}

/// Folds the bar back into its button and clears the query.
fn close_search(ui: &mut Ui, s: &mut State, text: &mut String, changed: &mut bool) {
    s.open = false;
    s.focus = false;
    if s.field.is_some() && ui.ctx.focus == s.field {
        ui.ctx.set_focus(None);
    }
    if !text.is_empty() {
        text.clear();
        *changed = true;
    }
    ui.ctx.haptic(Feel::Fall);
}

impl crate::ui::Widget for SearchButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui).response
    }
}
