//! Menus, menu buttons, combo boxes and context menus.

use crate::accessibility::Role;
use crate::animation::Tuning;
use crate::color::Color;
use crate::context::{Context, Cursor, MIN_TOUCH_TARGET, Response, Sense};
use crate::geometry::{Rect, Vec2, vec2};
use crate::icon::Icon;
use crate::material::{Corner, Glass};
use crate::text::{TextStyle, Weight};
use crate::ui::{Ui, Widget};
use crate::widgets::popup::{hand_over, over_morph, popup, popup_progress, publish_look};
use crate::widgets::press::PressEffect;

/// Row inside a menu.
pub struct MenuItem<'a> {
    label: &'a str,
    icon: Option<Icon>,
    shortcut: &'a str,
    checked: bool,
    destructive: bool,
}

impl<'a> MenuItem<'a> {
    /// Creates a menu item.
    pub fn new(label: &'a str) -> Self {
        Self { label, icon: None, shortcut: "", checked: false, destructive: false }
    }
    /// Shows `icon` before the label.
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
    /// Shows the item in red, for actions that delete something.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
}

impl Widget for MenuItem<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let w = ui.available_width();
        // A finger needs a taller row than a pointer.
        let h = if ui.ctx.input.touch { MIN_TOUCH_TARGET } else { 36.0 };
        let mut r = ui.allocate_response(vec2(w, h), Sense::Click);
        ui.ctx.focusable(r.id);
        if let Some(n) = ui.access(r.id, Role::MenuItem, r.rect) {
            n.label(self.label);
            if self.checked {
                n.selected(true);
            }
        }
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
            ui.ctx.haptic(if self.destructive {
                crate::haptics::Feel::Reject
            } else {
                crate::haptics::Feel::Tap
            });
            // In a menu the action waits until the menu has folded back
            // into its button.
            if !ui.ctx.popup_stack.is_empty() {
                ui.ctx.chosen_row = Some(r.id);
                r.clicked = false;
            }
        }
        let h = ui.ctx.animate_bool(r.id, r.hovered, Tuning::SNAP);
        let st = TextStyle::new(ui.ctx.theme.body_size).weight(Weight::Medium);
        let full = ui.layout_text(self.label, &st);
        let s = ui.layout_text(self.shortcut, &TextStyle::new(ui.ctx.theme.caption_size));
        // What the row needs besides its label: room for the icon, the
        // shortcut and the check, with room between them.
        let chrome = 12.0
            + if self.icon.is_some() { 30.0 } else { 0.0 }
            + if s.size.x > 0.0 { 16.0 + s.size.x } else { 0.0 }
            + if self.checked { 16.0 + 24.0 } else { 0.0 }
            + 12.0;
        // The menu grows to the widest row, within the screen.
        ui.ctx.menu_fit = ui.ctx.menu_fit.max(chrome + full.size.x);
        // A label wider than the row is cut, not drawn over what follows.
        let room = w - chrome;
        let l = if full.size.x > room + 0.5 {
            ui.layout_text(self.label, &st.truncate(room.max(24.0)))
        } else {
            full
        };
        let c = if self.destructive { Color::RED } else { ui.surface.text_color() };
        let (fill, sec) = (ui.surface.fill_color(), ui.surface.secondary_color());
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let rtl = ui.ctx.theme.rtl;
        let mut p = ui.painter();
        p.fill(r.rect, 14.0, fill.fade(h));
        let cy = r.rect.center().y;
        if rtl {
            // Right to left: icon and label from the right, check and shortcut from the left.
            let mut x = r.rect.max.x - 12.0;
            if let Some(i) = self.icon {
                p.icon(vec2(x - 9.0, cy), 18.0, i, c);
                x -= 30.0;
            }
            p.text(vec2(x - l.size.x, cy - l.size.y * 0.5), &l, c);
            let mut lx = r.rect.min.x + 12.0;
            if self.checked {
                p.icon(vec2(lx + 8.0, cy), 16.0, Icon::Check, c);
                lx += 24.0;
            }
            p.text(vec2(lx, cy - s.size.y * 0.5), &s, sec);
        } else {
            let mut x = r.rect.min.x + 12.0;
            if let Some(i) = self.icon {
                p.icon(vec2(x + 9.0, cy), 18.0, i, c);
                x += 30.0;
            }
            p.text(vec2(x, cy - l.size.y * 0.5), &l, c);
            let mut rx = r.rect.max.x - 12.0;
            if self.checked {
                p.icon(vec2(rx - 8.0, cy), 16.0, Icon::Check, c);
                rx -= 24.0;
            }
            p.text(vec2(rx - s.size.x, cy - s.size.y * 0.5), &s, sec);
        }
        ui.focus_ring(r.id, r.rect, 14.0);
        r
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
        let gel = PressEffect::update(ui.ctx, &r, 1.0);
        // Its shape now, swollen by the press as it may be: the drop sets off
        // from it, so the swell flows into the morph instead of snapping back.
        ui.ctx.set(r.id.with("shape"), Some((ui.ctx.frame, gel.rect)));
        // While its menu is out the button is the morph: it draws no glass.
        let handed = hand_over(ui.ctx, r.id);
        let fade = if handed { 0.0 } else { 1.0 };
        let mut s = ui.surface;
        if ui.surface.is_glass() {
            let c = s.fill_color();
            ui.painter().fill(gel.rect, Corner::Capsule, c.fade(fade * (1.0 + 0.5 * gel.hover)));
        } else {
            let m = match self.tint {
                Some(c) => crate::widgets::button::tinted(ui.ctx.theme.regular, c),
                None => ui.ctx.theme.regular,
            };
            let mut g = Glass::new(gel.rect, Corner::Capsule, m);
            s = ui.ctx.prepare_glass(r.id, &mut g, true).surface();
            gel.apply(&mut g);
            if handed {
                publish_look(ui.ctx, r.id, m, &g);
            }
            g.presence = fade;
            ui.painter().glass(&g);
        }
        // The glyph is gone early in the morph, before the drop spreads; a
        // little later on solid glass.
        let gone = if self.tint.is_some() { 0.4 } else { 0.22 };
        let glyph = 1.0 - crate::geometry::smoothstep(0.0, gone, t);
        let ink = if self.tint.is_some() { Color::WHITE } else { s.text_color() };
        let c = ink.fade(glyph);
        let content = l.size.x + iw + gap + cw;
        let k = gel.scale;
        let mut x = if self.min_width > 0.0 && has_text {
            gel.rect.min.x + 15.0
        } else {
            gel.rect.center().x - content * k * 0.5
        };
        let cy = gel.rect.center().y;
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
            let cx = if rtl { gel.rect.min.x + 18.0 } else { gel.rect.max.x - 18.0 };
            p.icon(vec2(cx, cy), 15.0, Icon::ChevronsUpDown, sec);
        }
        ui.focus_ring(r.id, gel.rect, Corner::Capsule);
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
                    if ui.add(MenuItem::new(o).checked(i == now)).clicked {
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
