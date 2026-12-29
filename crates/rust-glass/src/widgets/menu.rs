//! Menus, menu buttons, combo boxes and context menus.
//!
//! Rows follow the layout of iOS 26 menus: a leading icon in a column of its
//! own, labels lined up after it, an optional chevron or check at the end,
//! thin dividers between groups and an optional row of quick actions on top.

use crate::accessibility::Role;
use crate::animation::Tuning;
use crate::color::Color;
use crate::context::{Context, Cursor, Response, Sense};
use crate::geometry::{Rect, Vec2, vec2};
use crate::icon::Icon;
use crate::material::{Corner, Glass};
use crate::motion::MotionStyle;
use crate::text::{TextStyle, Weight};
use crate::ui::{Ui, Widget};
use crate::widgets::popup::{
    MENU_INSET, hand_over, morph_button, over_morph, popup, popup_progress, publish_fill, publish_look,
};
use crate::widgets::press::PressEffect;

/// Height of a row at the iOS body size, in points (iOS 26 on an iPhone,
/// measured: 40 between rows).
const ROW_HEIGHT: f32 = 40.0;
/// Middle of the leading icon, from the menu's edge, in points.
const ICON_X: f32 = 39.3;
/// Size of a row's icon, in points.
const ICON_SIZE: f32 = 20.0;
/// Where labels start after an icon, and without one, from the menu's edge.
const LABEL_X: f32 = 64.2;
const LABEL_X_PLAIN: f32 = 20.0;
/// Middle of a trailing chevron or check, from the menu's far edge.
const TRAIL_X: f32 = 27.0;
/// Room kept at the far edge, from the menu's edge, in points.
const END_PAD: f32 = 20.0;
/// A divider: room above and below its line, and how far the line stays
/// from the menu's edges, in points.
const DIVIDER_GAP: f32 = 10.7;
const DIVIDER_INSET: f32 = 24.3;
/// Quick actions: the height of a cell, the room at the menu's edges, and
/// where the icon and the label sit from the top of the cell, in points.
const ACTION_HEIGHT: f32 = 49.0;
const ACTION_PAD: f32 = 6.5;
const ACTION_ICON_Y: f32 = 15.7;
const ACTION_LABEL_Y: f32 = 36.3;
const ACTION_ICON_SIZE: f32 = 22.0;

/// How much larger than iOS's 17 point body text the theme's is, never
/// below 1: rows grow with large text and keep their size with small.
fn text_scale(ui: &Ui) -> f32 {
    (ui.ctx.theme.body_size / 17.0).max(1.0)
}

/// The full width of the menu around a row laid out inside it: rows draw
/// and take presses edge to edge.
fn full_row(r: Rect) -> Rect {
    r.expand2(vec2(MENU_INSET, 0.0))
}

/// Whether the row `r` was picked: a click, or a press that started on the
/// menu button, slid here and was released. In a menu the click waits until
/// the menu has folded back into its button, and is reported then.
fn menu_click(ui: &mut Ui, r: &mut Response, destructive: bool) {
    // Press on the menu button, slide, release on an item. A finger that
    // scrolled the rows of a long menu picks none.
    if r.rect.contains(ui.ctx.pointer_or(vec2(-1.0, -1.0)))
        && ui.ctx.input.released
        && ui.ctx.input.press_origin != ui.ctx.pointer_or(Vec2::ZERO)
        && ui.opacity > 0.6
        && (ui.ctx.input.press_origin - ui.ctx.pointer_or(Vec2::ZERO)).length() > 12.0
        && !ui.ctx.finger_scrolling()
    {
        r.clicked = true;
    }
    if ui.ctx.delivering == Some(r.id) {
        // The menu has folded back: now the click counts.
        r.clicked = true;
    } else if r.clicked {
        ui.ctx.haptic(if destructive { crate::haptics::Feel::Reject } else { crate::haptics::Feel::Tap });
        // In a menu the action waits until the menu has folded back into its
        // button.
        if !ui.ctx.popup_stack.is_empty() {
            ui.ctx.chosen_row = Some(r.id);
            r.clicked = false;
        }
    }
}

/// Row inside a menu.
pub struct MenuItem<'a> {
    label: &'a str,
    icon: Option<Icon>,
    shortcut: &'a str,
    checked: bool,
    destructive: bool,
    chevron: bool,
    disabled: bool,
    expands: Option<bool>,
}

impl<'a> MenuItem<'a> {
    /// Creates a menu item.
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            icon: None,
            shortcut: "",
            checked: false,
            destructive: false,
            chevron: false,
            disabled: false,
            expands: None,
        }
    }
    /// A row that opens its group of rows in place, as iOS's submenus do:
    /// its chevron turns down while `open`, and a tap on it reports at once
    /// and keeps the menu out.
    pub fn expands(mut self, open: bool) -> Self {
        self.expands = Some(open);
        self
    }
    /// Shows `icon` before the label, in a column of its own.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Shows a keyboard shortcut at the end, such as `Ctrl N`. It is only a label.
    pub fn shortcut(mut self, shortcut: &'a str) -> Self {
        self.shortcut = shortcut;
        self
    }
    /// Shows a check mark when `checked`.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    /// Shows the item in red, its icon too, for actions that delete
    /// something.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    /// Shows a chevron at the end, for a row that leads to more choices.
    pub fn chevron(mut self) -> Self {
        self.chevron = true;
        self
    }
    /// Dims the row when `disabled`: it shows, but cannot be picked.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Widget for MenuItem<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let w = ui.available_width();
        let k = text_scale(ui);
        let h = ROW_HEIGHT * k;
        let sense = if self.disabled { Sense::Hover } else { Sense::Click };
        let slot = ui.allocate(vec2(w, h));
        let row = full_row(slot);
        let id = ui.next_id();
        let mut r = ui.interact(id, row, sense);
        if !self.disabled {
            ui.ctx.focusable(r.id);
        }
        if let Some(n) = ui.access(r.id, Role::MenuItem, r.rect) {
            n.label(self.label);
            if self.checked {
                n.selected(true);
            }
            if let Some(open) = self.expands {
                n.expanded(open);
            }
        }
        if self.disabled {
            r.clicked = false;
        } else if self.expands.is_some() {
            if r.clicked {
                ui.ctx.haptic(crate::haptics::Feel::Tap);
            }
        } else {
            menu_click(ui, &mut r, self.destructive);
        }
        let hover = ui.ctx.animate_bool(r.id, r.hovered && !self.disabled, Tuning::SNAP);
        let st = TextStyle::new(ui.ctx.theme.body_size);
        let full = ui.layout_text(self.label, &st);
        let s = ui.layout_text(self.shortcut, &TextStyle::new(ui.ctx.theme.caption_size));
        let start = if self.icon.is_some() { LABEL_X } else { LABEL_X_PLAIN } * k;
        let trail = self.chevron || self.checked || self.expands.is_some();
        // What the row needs besides its label: the icon column, the
        // shortcut, the chevron or check, and the room at the far edge.
        let end = if trail { TRAIL_X * k + 10.0 } else { END_PAD * k }
            + if s.size.x > 0.0 { 16.0 + s.size.x } else { 0.0 };
        // The menu grows to the widest row, within the screen.
        ui.ctx.menu_fit = ui.ctx.menu_fit.max(start + full.size.x + end);
        // A label wider than the row is cut, not drawn over what follows.
        let room = row.width() - start - end;
        let l = if full.size.x > room + 0.5 {
            ui.layout_text(self.label, &st.truncate(room.max(24.0)))
        } else {
            full
        };
        let c = if self.disabled {
            ui.surface.tertiary_color()
        } else if self.destructive {
            Color::RED
        } else {
            ui.surface.text_color()
        };
        let (fill, sec) = (ui.surface.fill_color(), ui.surface.secondary_color());
        if r.hovered && !self.disabled {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let rtl = ui.ctx.theme.rtl;
        // Positions from the menu's edges, mirrored right to left.
        let from_start = |x: f32| if rtl { row.max.x - x } else { row.min.x + x };
        let from_end = |x: f32| if rtl { row.min.x + x } else { row.max.x - x };
        let mut p = ui.painter();
        p.fill(row.shrink2(vec2(MENU_INSET, 1.0)), 12.0, fill.fade(hover));
        let cy = row.center().y;
        if let Some(i) = self.icon {
            p.icon(vec2(from_start(ICON_X * k), cy), ICON_SIZE * k, i, c);
        }
        let lx = if rtl { from_start(start) - l.size.x } else { from_start(start) };
        p.text(vec2(lx, cy - l.size.y * 0.5), &l, c);
        let mut end_x = END_PAD * k;
        if trail {
            let icon = if self.checked {
                Icon::Check
            } else if self.expands == Some(true) {
                Icon::ChevronDown
            } else if rtl {
                Icon::ChevronLeft
            } else {
                Icon::ChevronRight
            };
            let tc = if self.checked { c } else { sec };
            p.icon(vec2(from_end(TRAIL_X * k), cy), if self.checked { 17.0 } else { 15.0 } * k, icon, tc);
            end_x = TRAIL_X * k + 10.0;
        }
        if s.size.x > 0.0 {
            let sx = if rtl { from_end(end_x) } else { from_end(end_x) - s.size.x };
            p.text(vec2(sx, cy - s.size.y * 0.5), &s, sec);
        }
        ui.focus_ring(r.id, row.shrink2(vec2(MENU_INSET, 1.0)), 12.0);
        r
    }
}

/// A thin line between groups of rows in a menu, inset from the menu's
/// edges, with room above and below it as on iOS. [`Ui::separator`] draws
/// the same inside a menu.
pub fn menu_divider(ui: &mut Ui) {
    let w = ui.available_width();
    let k = text_scale(ui);
    let slot = ui.allocate(vec2(w, DIVIDER_GAP * 2.0 * k));
    let row = full_row(slot);
    let ppp = ui.ctx.pixels_per_point.max(1.0);
    // A hairline: one pixel.
    let line = 1.0 / ppp;
    let y = (slot.center().y * ppp).round() / ppp;
    let r = Rect {
        min: vec2(row.min.x + DIVIDER_INSET, y - line * 0.5),
        max: vec2(row.max.x - DIVIDER_INSET, y + line * 0.5),
    };
    let c = Color::black(0.26).lerp(Color::white(0.24), ui.surface.darkness());
    ui.painter().fill(r, 0.0, c);
}

/// A row of two to four quick actions at the top of a menu, each an icon
/// above a small label, as at the top of iOS context menus. Follow it with
/// [`menu_divider`].
///
/// ```
/// # use rust_glass::prelude::*;
/// # use rust_glass::widgets::menu::{MenuActions, menu_divider};
/// # fn f(ui: &mut Ui) {
/// let actions = [(Icon::Copy, "Copy"), (Icon::Layers, "Duplicate"), (Icon::Eye, "Hide")];
/// if let Some(i) = MenuActions::new(&actions).show(ui) {
///     println!("{} picked", actions[i].1);
/// }
/// menu_divider(ui);
/// # }
/// ```
pub struct MenuActions<'a> {
    items: &'a [(Icon, &'a str)],
    destructive: Option<usize>,
    disabled: &'a [usize],
}

impl<'a> MenuActions<'a> {
    /// Creates the row. Up to four actions show; more are left out.
    pub fn new(items: &'a [(Icon, &'a str)]) -> Self {
        Self { items, destructive: None, disabled: &[] }
    }
    /// Shows the action at `index` in red, for one that deletes something.
    pub fn destructive(mut self, index: usize) -> Self {
        self.destructive = Some(index);
        self
    }
    /// Dims the actions at these indices: they show, but cannot be picked.
    pub fn disabled(mut self, indices: &'a [usize]) -> Self {
        self.disabled = indices;
        self
    }

    /// Shows the row. Returns the index of the action picked, once the menu
    /// has folded back into its button.
    pub fn show(self, ui: &mut Ui) -> Option<usize> {
        let n = self.items.len().min(4);
        if n == 0 {
            return None;
        }
        let k = text_scale(ui);
        let w = ui.available_width();
        let slot = ui.allocate(vec2(w, ACTION_HEIGHT * k));
        let row = full_row(slot).shrink2(vec2(ACTION_PAD, 0.0));
        let cell_w = row.width() / n as f32;
        let label_style = TextStyle::new(ui.ctx.theme.caption_size).weight(Weight::Medium);
        let rtl = ui.ctx.theme.rtl;
        let mut picked = None;
        let mut fit = 0.0f32;
        for (i, (icon, label)) in self.items.iter().take(n).enumerate() {
            let col = if rtl { n - 1 - i } else { i };
            let cell = Rect::from_min_size(
                vec2(row.min.x + cell_w * col as f32, row.min.y),
                vec2(cell_w, row.height()),
            );
            let disabled = self.disabled.contains(&i);
            let destructive = self.destructive == Some(i);
            let id = ui.make_id(("menu action", i, *label));
            let mut r = ui.interact(id, cell, if disabled { Sense::Hover } else { Sense::Click });
            if let Some(a) = ui.access(r.id, Role::MenuItem, cell) {
                a.label(*label);
            }
            if disabled {
                r.clicked = false;
            } else {
                ui.ctx.focusable(r.id);
                menu_click(ui, &mut r, destructive);
            }
            if r.clicked {
                picked = Some(i);
            }
            let hover = ui.ctx.animate_bool(r.id, r.hovered && !disabled, Tuning::SNAP);
            if r.hovered && !disabled {
                ui.ctx.cursor = Cursor::Pointer;
            }
            let c = if disabled {
                ui.surface.tertiary_color()
            } else if destructive {
                Color::RED
            } else {
                ui.surface.text_color()
            };
            let l = ui.layout_text(label, &label_style.truncate((cell_w - 6.0).max(20.0)));
            fit = fit.max(ui.layout_text(label, &label_style).size.x + 16.0);
            let fill = ui.surface.fill_color();
            let mut p = ui.painter();
            p.fill(cell.shrink2(vec2(2.0, 3.0)), 14.0, fill.fade(hover));
            p.icon(vec2(cell.center().x, cell.min.y + ACTION_ICON_Y * k), ACTION_ICON_SIZE * k, *icon, c);
            let ly = cell.min.y + ACTION_LABEL_Y * k - l.size.y * 0.5;
            p.text(vec2(cell.center().x - l.size.x * 0.5, ly), &l, c);
            ui.focus_ring(r.id, cell.shrink2(vec2(2.0, 3.0)), 14.0);
        }
        // The menu grows so every label fits its cell.
        ui.ctx.menu_fit = ui.ctx.menu_fit.max(fit * n as f32 + 2.0 * ACTION_PAD);
        picked
    }
}

/// A button that opens a menu. Its glass grows into the menu, and the menu
/// flows back into the button when it closes.
pub struct MenuButton<'a> {
    label: &'a str,
    icon: Option<Icon>,
    chevron: bool,
    width: f32,
    min_width: f32,
    max_label: Option<f32>,
    tint: Option<Color>,
}

/// How much a menu button swells under the finger, as a share of its height:
/// iOS's grows from 41 to about 51 points before the menu drips out of it.
const SWELL: f32 = 0.245;

impl<'a> MenuButton<'a> {
    /// Creates a menu button. Leave `label` empty for an icon only button.
    pub fn new(label: &'a str) -> Self {
        Self { label, icon: None, chevron: false, width: 230.0, min_width: 0.0, max_label: None, tint: None }
    }
    /// Shows `icon` before the label.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Makes the button solid glass of `color`, as a main action. Its menu
    /// keeps the color through the last half of folding back.
    pub fn tinted(mut self, color: Color) -> Self {
        self.tint = Some(color);
        self
    }
    /// Shows an up and down chevron at the end, as on a combo box.
    pub fn chevron(mut self) -> Self {
        self.chevron = true;
        self
    }
    /// Sets the width of the menu. The default is 230.
    pub fn menu_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// Makes the button at least `width` points wide. Its label then starts
    /// at the left.
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }
    /// Cuts a label wider than `width` points with an ellipsis, so a long
    /// label does not stretch the button.
    pub fn max_label_width(mut self, width: f32) -> Self {
        self.max_label = Some(width);
        self
    }

    /// Shows the button, and the menu items drawn by `f` while it is open.
    /// Close the menu with [`Context::set_popup`](crate::Context::set_popup)
    /// on the returned id when an item is clicked.
    pub fn show(self, ui: &mut Ui, f: impl FnOnce(&mut Ui)) -> Response {
        let mut st = TextStyle::new(ui.ctx.theme.body_size).weight(Weight::Semibold);
        if let Some(m) = self.max_label {
            st = st.truncate(m);
        }
        let l = ui.layout_text(self.label, &st);
        let h = ui.ctx.theme.control_height;
        let has_text = !self.label.is_empty();
        let iw = if self.icon.is_some() { 17.0 } else { 0.0 };
        let gap = if has_text && self.icon.is_some() { 7.0 } else { 0.0 };
        let cw = if self.chevron { 18.0 } else { 0.0 };
        let w = if has_text { (l.size.x + iw + gap + cw + 30.0).max(self.min_width) } else { h };
        let r = ui.allocate_response(vec2(w, h), Sense::Click);
        ui.ctx.focusable(r.id);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if r.clicked && !ui.ctx.popup_open(r.id) {
            ui.ctx.set_popup(r.id, true);
            // The menu covers it: no ringing under it. The swell eases back
            // as the drop leaves, from the shape handed to the morph below.
            PressEffect::settle(ui.ctx, r.id);
        }
        let open = ui.ctx.popup_open(r.id);
        let role = if self.chevron { Role::ComboBox } else { Role::Button };
        if let Some(n) = ui.access(r.id, role, r.rect) {
            n.label(if has_text { self.label } else { self.icon.map_or("Menu", Icon::name) }).expanded(open);
        }
        let t = popup_progress(ui.ctx, r.id);
        // A button whose menu morphs out of it plays one motion whatever the
        // motion style: the morph is measured from iOS and has no styles, and
        // its press is the default style's, which the morph was tuned with.
        let gel = PressEffect::update_in(ui.ctx, &r, 1.0, MotionStyle::BOUNCY);
        let morph = morph_button(ui.ctx, r.id);
        // The swell of iOS's menu buttons: larger than other glass, without
        // a swing, while the finger is down.
        let reduce = ui.ctx.theme.reduce_motion;
        let swell =
            ui.ctx.animate(r.id.with("swell"), (r.held && !reduce) as u32 as f32, Tuning::new(0.16, 0.86));
        let grow = SWELL * r.rect.height() * swell;
        // After a fold it settles back once from where the fold pushed it.
        let size = r.rect.size() + Vec2::splat(grow);
        let shape = Rect::from_center_size(gel.rect.center() + morph.offset, size);
        // Its label and chevron follow by whole pixels only, towards their
        // place: text sits on whole pixels, so a fraction of a pixel would
        // make it hop to and fro as the button comes to rest.
        let ppp = ui.ctx.pixels_per_point;
        let step = vec2((morph.offset.x * ppp).trunc(), (morph.offset.y * ppp).trunc()) / ppp;
        // Opening, the label rides on the morph as it fades.
        let face = Rect::from_center_size(gel.rect.center() + step + morph.travel, size);
        // Its shape now, swollen by the press as it may be: the drop sets off
        // from it, so the swell flows into the morph instead of snapping back.
        ui.ctx.set(r.id.with("shape"), Some((ui.ctx.frame, shape)));
        // While its menu is out the button is the morph: it draws no glass.
        // A fill comes back under the morph as the morph folds and clears;
        // glass is the morph's until it has landed, which ends in its look.
        let handed = hand_over(ui.ctx, r.id);
        let fade = if handed { 0.0 } else { 1.0 };
        let mut s = ui.surface;
        if ui.surface.is_glass() {
            let c = s.fill_color().fade(1.0 + 0.5 * gel.hover);
            if handed {
                publish_fill(ui.ctx, r.id, c);
            }
            let fill = if handed { morph.base } else { 1.0 };
            ui.painter().fill(shape, Corner::Capsule, c.fade(fill));
        } else {
            let m = match self.tint {
                Some(c) => crate::widgets::button::tinted(ui.ctx.theme.regular, c),
                None => ui.ctx.theme.regular,
            };
            let mut g = Glass::new(shape, Corner::Capsule, m);
            s = ui.ctx.prepare_glass(r.id, &mut g, true).surface();
            gel.apply(&mut g);
            if handed {
                publish_look(ui.ctx, r.id, m, &g);
            }
            g.presence = fade;
            ui.painter().glass(&g);
        }
        // An icon only button lets go of its glyph as soon as it is pressed,
        // as iOS's does: the menu will take its place. A label is gone early
        // in the morph, a little later on solid glass. Both come back as the
        // fold joins the button.
        let glyph = if morph.folding {
            // Folding back, the label or glyph waits until the fold has
            // joined the button, then fades in as it comes into focus.
            morph.glyph
        } else if has_text {
            let gone = if self.tint.is_some() { 0.4 } else { 0.22 };
            1.0 - crate::geometry::smoothstep(0.0, gone, t)
        } else {
            let press =
                ui.ctx.animate(r.id.with("glyph"), (!r.held || reduce) as u32 as f32, Tuning::new(0.05, 1.0));
            press.min(morph.glyph)
        };
        let ink = if self.tint.is_some() { Color::WHITE } else { s.text_color() };
        let c = ink.fade(glyph);
        let content = l.size.x + iw + gap + cw;
        let k = 1.0 + 0.6 * grow / r.rect.height().max(1.0);
        let mut x = if self.min_width > 0.0 && has_text {
            face.min.x + 15.0
        } else {
            face.center().x - content * k * 0.5
        };
        let cy = face.center().y;
        let sec = s.secondary_color().fade(glyph);
        // Handed over, the label is drawn over the morph, which is the button.
        let rtl = ui.ctx.theme.rtl;
        let mut p = if handed { over_morph(ui, r.id) } else { ui.painter() };
        if rtl {
            // Right to left: the label first (leftmost), the icon after it.
            if has_text {
                p.text_centered(Rect::from_center_size(vec2(x + l.size.x * k * 0.5, cy), l.size), &l, c, k);
                x += (l.size.x + gap) * k;
            }
            if let Some(i) = self.icon {
                p.icon(vec2(x + iw * k * 0.5, cy), 17.0 * k, i, c);
            }
        } else {
            if let Some(i) = self.icon {
                p.icon(vec2(x + iw * k * 0.5, cy), 17.0 * k, i, c);
                x += (iw + gap) * k;
            }
            if has_text {
                p.text_centered(Rect::from_center_size(vec2(x + l.size.x * k * 0.5, cy), l.size), &l, c, k);
            }
        }
        if self.chevron {
            let cx = if rtl { face.min.x + 18.0 } else { face.max.x - 18.0 };
            p.icon(vec2(cx, cy), 15.0, Icon::ChevronsUpDown, sec);
        }
        // Coming back into focus after a fold.
        if morph.blur > 0.3 && glyph > 0.001 {
            let w = if has_text { (content * k).min(shape.width() - 8.0) } else { 17.0 * k };
            let br = Rect::from_center_size(vec2(face.center().x, cy), vec2(w + 10.0, 26.0 * k));
            p.blur(br, 8.0, morph.blur);
        }
        ui.focus_ring(r.id, shape, Corner::Capsule);
        // The menu grows out of the button at rest, not out of its press.
        let anchor = r.rect;
        ui.ctx.set(r.id.with("tint"), self.tint);
        let width = self.width.max(anchor.width());
        popup(ui.ctx, r.id, anchor, width, f);
        r
    }
}

/// A button that shows the selected option and opens a menu of all options.
pub struct ComboBox<'a> {
    selected: &'a mut usize,
    options: &'a [&'a str],
    width: f32,
}

impl<'a> ComboBox<'a> {
    /// Creates a combo box that sets `selected` to the index of the chosen
    /// option.
    pub fn new(selected: &'a mut usize, options: &'a [&'a str]) -> Self {
        Self { selected, options, width: 180.0 }
    }
    /// Sets the width of the button and its menu. The default is 180.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Shows the combo box. Returns `true` when the selection changed.
    pub fn show(self, ui: &mut Ui) -> bool {
        let now = (*self.selected).min(self.options.len().saturating_sub(1));
        let label = self.options.get(now).copied().unwrap_or("");
        let mut pick = None;
        // The label keeps clear of the chevron: the button stays as wide as
        // asked, whatever the option.
        let r = MenuButton::new(label)
            .chevron()
            .min_width(self.width)
            .menu_width(self.width)
            .max_label_width(self.width - 48.0)
            .show(ui, |ui| {
                for (i, o) in self.options.iter().enumerate() {
                    if ui.add(MenuItem::new(o).checked(i == now)).clicked() {
                        pick = Some(i);
                    }
                }
            });
        if let Some(i) = pick {
            ui.ctx.set_popup(r.id, false);
            *self.selected = i;
            return i != now;
        }
        false
    }
}

/// Whether a context menu morphs out of a target of this size, rather than
/// out of a drop at the finger.
pub(crate) fn morphs_from(rect: Rect) -> bool {
    rect.height() <= 64.0 && rect.width() <= 360.0
}

/// Menu on a secondary click or a long press. Out of a button-sized target
/// it morphs out of the target; out of a bigger one, out of a drop at the
/// pointer.
pub fn context_menu(ctx: &mut Context, target: &Response, width: f32, f: impl FnOnce(&mut Ui)) {
    let id = target.id.with("ctx");
    // A long press of anything, not just a button that reports one: held
    // still for as long as a button's long press, it opens under the finger.
    #[derive(Clone, Copy, Default)]
    struct Hold {
        since: f64,
        fired: bool,
    }
    let mut hold: Hold = ctx.get(id.with("hold"));
    if target.pressed {
        hold = Hold { since: ctx.time, fired: false };
    }
    let still = ctx.input.pointer.is_some_and(|p| (p - ctx.input.press_origin).length() <= 8.0);
    let mut held_long = false;
    if target.held && !hold.fired && still {
        if ctx.time - hold.since >= crate::widgets::press::LONG_PRESS {
            hold.fired = true;
            held_long = !target.long_pressed;
            ctx.haptic(crate::haptics::Feel::Bloom);
        } else {
            ctx.request_repaint();
        }
    }
    let already = hold.fired && target.long_pressed;
    ctx.set(id.with("hold"), hold);
    // A secondary click, or a long press on a touch screen.
    if target.secondary_clicked || held_long || (target.long_pressed && !already) {
        let p = ctx.pointer_or(target.rect.center());
        ctx.set(id, p);
        ctx.set_popup(id, true);
    }
    // Out of a button-sized target the menu morphs out of the target itself,
    // like a menu button's; out of a bigger one, out of a drop at the finger.
    let (anchor, width) = if morphs_from(target.rect) {
        (target.rect, width.max(target.rect.width()))
    } else {
        let at: Vec2 = ctx.get(id);
        (Rect::from_center_size(at, Vec2::splat(18.0)), width)
    };
    popup(ctx, id, anchor, width, f);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::rect;
    use crate::input::Event;
    use crate::widgets::panel::region;

    /// Lays a menu out once and returns where its rows went.
    #[test]
    fn rows_follow_the_ios_layout() {
        let mut ctx = Context::new();
        ctx.theme.body_size = 17.0;
        let mut rects = Vec::new();
        let mut open = false;
        for frame in 0..40 {
            let events = match frame {
                2 => vec![Event::PointerMoved(vec2(30.0, 30.0))],
                3 => vec![Event::PointerDown],
                4 => vec![Event::PointerUp],
                _ => vec![],
            };
            ctx.begin_frame(vec2(400.0, 700.0), 1.0, frame as f64 / 60.0, &events);
            rects.clear();
            region(&mut ctx, "page", rect(10.0, 10.0, 380.0, 680.0), |ui| {
                let m = MenuButton::new("").icon(Icon::Ellipsis).menu_width(232.0).show(ui, |ui| {
                    let acts = [(Icon::Copy, "Copy"), (Icon::Layers, "Duplicate"), (Icon::Eye, "Hide")];
                    MenuActions::new(&acts).show(ui);
                    rects.push(ui.used());
                    menu_divider(ui);
                    rects.push(ui.add(MenuItem::new("Share").icon(Icon::Share)).rect);
                    rects.push(ui.add(MenuItem::new("Add To").icon(Icon::Photo).chevron()).rect);
                    rects.push(ui.add(MenuItem::new("Delete").icon(Icon::Trash).destructive()).rect);
                    rects.push(ui.add(MenuItem::new("Undo").disabled(true)).rect);
                });
                open = ui.ctx.popup_open(m.id);
            });
            ctx.end_frame();
        }
        assert!(open, "the menu opened");
        // Rows span the menu edge to edge, at iOS's height.
        let share = rects[1];
        assert!((share.height() - ROW_HEIGHT).abs() < 0.6, "{share:?}");
        assert!((share.width() - 232.0).abs() < 0.5, "{share:?}");
        // The divider sits between the actions and the first row.
        let gap = share.min.y - (rects[0].max.y);
        assert!((gap - 2.0 * DIVIDER_GAP).abs() < 0.5, "gap {gap}");
    }
}
