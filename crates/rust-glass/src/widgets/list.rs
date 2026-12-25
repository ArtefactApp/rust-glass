//! Lists: navigation list, settings rows, sections and tables.

use crate::accessibility::Role;
use crate::animation::{POINTS, Spring, Tuning};
use crate::color::Color;
use crate::context::{Cursor, Sense};
use crate::geometry::{Rect, Vec2, vec2};
use crate::icon::Icon;
use crate::material::Corner;
use crate::text::{TextStyle, Weight};
use crate::ui::Ui;

/// Vertical navigation list with a sliding highlight. Returns true on change.
///
/// A row is selected as soon as the button goes down, as in a sidebar on
/// macOS, and the frame runs again before it is shown, so content drawn
/// before the list already shows the new selection.
pub fn nav_list(ui: &mut Ui, selected: &mut usize, items: &[(Icon, &str)]) -> bool {
    let before = *selected;
    let w = ui.available_width();
    let h = 38.0;
    let id = ui.make_id("nav");
    let old = ui.spacing;
    ui.spacing = 2.0;
    let top = ui.next_pos().y;
    // In points, so the highlight stops where its motion no longer shows.
    let row = h + 2.0;
    let mut spring: Spring = ui.ctx.get(id);
    if spring.step_within(*selected as f32 * row, ui.ctx.tuning(Tuning::new(0.34, 0.78)), ui.ctx.dt, POINTS) {
        ui.ctx.request_repaint();
    }
    ui.ctx.set(id, spring);
    let (y, v) = (spring.value, spring.velocity / row);
    let accent = ui.ctx.theme.accent.lerp(Color::WHITE, 0.35 * ui.surface.darkness());
    // The highlight stretches along its way.
    let s = (v.abs() * 0.9).min(9.0);
    let hl = Rect::from_min_size(vec2(ui.cursor.x, top + y), vec2(w, h)).expand2(vec2(-s * 0.2, s * 0.35));
    let c = ui.surface.strong_fill_color();
    ui.painter().fill(hl, Corner::Capsule, c);
    for (i, (icon, label)) in items.iter().enumerate() {
        let r = ui.allocate_response(vec2(w, h), Sense::Press);
        ui.ctx.focusable(r.id);
        if r.clicked {
            *selected = i;
        }
        if let Some(n) = ui.access(r.id, crate::accessibility::Role::Tab, r.rect) {
            n.label(*label).selected(*selected == i);
        }
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let hov = ui.ctx.animate_bool(r.id.with("h"), r.hovered && i != *selected, Tuning::SNAP);
        let on = ui.ctx.animate_bool(r.id.with("on"), i == *selected, Tuning::SNAP);
        let weight = if i == *selected { Weight::Semibold } else { Weight::Medium };
        let st = TextStyle::new(ui.ctx.theme.body_size).weight(weight);
        let l = ui.layout_text(label, &st);
        let (f, t) = (ui.surface.fill_color(), ui.surface.text_color());
        let rtl = ui.ctx.theme.rtl;
        let mut p = ui.painter();
        p.fill(r.rect, Corner::Capsule, f.fade(hov * 0.7));
                let (ix, tx) = if rtl { (r.rect.max.x - 22.0, r.rect.max.x - 42.0 - l.size.x) } else { (r.rect.min.x + 22.0, r.rect.min.x + 42.0) };
        p.icon(vec2(ix, r.rect.center().y), 18.0, *icon, t.lerp(accent, on));
        p.text(vec2(tx, r.rect.center().y - l.size.y * 0.5), &l, t);
        ui.focus_ring(r.id, r.rect, Corner::Capsule);
    }
    ui.spacing = old;
    let changed = before != *selected;
    if changed {
        ui.ctx.request_relayout();
    }
    changed
}

/// Groups the widgets added in `f` on a card that starts with `title`.
///
/// The title is inside the card, so it stays readable over any wallpaper.
pub fn section(ui: &mut Ui, title: &str, f: impl FnOnce(&mut Ui)) {
    ui.card(|ui| {
        let style = TextStyle::new(ui.ctx.theme.body_size + 1.0).weight(Weight::Semibold);
        let color = ui.surface.text_color();
        ui.styled_text(title, style, color);
        f(ui);
    });
}

/// Space between the columns of a [`table`], in points.
const TABLE_GAP: f32 = 12.0;

/// A table with a header row. A column is as wide as its widest cell, and
/// the room left over is shared between the columns. Where they do not fit,
/// the widest give way and cut their text with an ellipsis. Columns of
/// numbers are right aligned, and the last row has no rule under it.
pub fn table(ui: &mut Ui, header: &[&str], rows: &[Vec<String>]) {
    let n = header.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
    let total = ui.available_width();
    let (tc, sc, sep) = (ui.surface.text_color(), ui.surface.secondary_color(), ui.surface.separator_color());
    let hs = TextStyle::new(12.0).weight(Weight::Semibold);
    let bs = TextStyle::new(ui.ctx.theme.body_size);
    // The widest cell of every column, kept on the stack for tables of up
    // to eight columns.
    let mut stack = [0.0f32; 8];
    let mut heap = Vec::new();
    let widths: &mut [f32] = if n <= 8 {
        &mut stack[..n]
    } else {
        heap.resize(n, 0.0);
        &mut heap[..]
    };
    let mut words = 0u64;
    let mut numbers = 0u64;
    for (k, h) in header.iter().enumerate() {
        widths[k] = ui.layout_text(h, &hs).size.x;
    }
    for row in rows {
        for (k, cell) in row.iter().enumerate() {
            widths[k] = widths[k].max(ui.layout_text(cell, &bs).size.x);
            if k < 64 && !cell.trim().is_empty() {
                if is_number(cell) {
                    numbers |= 1 << k;
                } else {
                    words |= 1 << k;
                }
            }
        }
    }
    fit_columns(widths, total, TABLE_GAP);
    // A column of numbers: at least one, and nothing else in it.
    let right = numbers & !words;
    let old = ui.spacing;
    ui.spacing = 0.0;
    let cols = Columns { widths, right };
    table_line(ui, &cols, header.iter().copied(), &hs, sc, 28.0, 0, Some(sep));
    for (i, r) in rows.iter().enumerate() {
        // No rule under the last row.
        let rule = (i + 1 < rows.len()).then_some(sep);
        table_line(ui, &cols, r.iter().map(String::as_str), &bs, tc, 34.0, i + 1, rule);
    }
    ui.spacing = old;
}

/// The widths of the columns of a table, and which of them are right aligned
/// (bit `k` for column `k`).
struct Columns<'a> {
    widths: &'a [f32],
    right: u64,
}

/// One row of a table: the cells, the hover fill under a body row, and the
/// rule below if there is one.
#[allow(clippy::too_many_arguments)]
fn table_line<'a>(
    ui: &mut Ui,
    cols: &Columns,
    cells: impl Iterator<Item = &'a str>,
    style: &TextStyle,
    color: Color,
    h: f32,
    i: usize,
    rule: Option<Color>,
) {
    let total = ui.available_width();
    let r = ui.allocate_response(vec2(total, h), Sense::Hover);
    let hov = ui.ctx.animate_bool(r.id, r.hovered && i > 0, Tuning::SNAP);
    let fill = ui.surface.fill_color();
    let mut p = ui.painter();
    p.fill(r.rect.expand2(vec2(8.0, 0.0)), 8.0, fill.fade(hov * 0.8));
    let mut x = r.rect.min.x;
    for (k, cell) in cells.enumerate().take(cols.widths.len()) {
        let w = cols.widths[k];
        let mut l = p.text.layout(cell, style);
        if l.size.x > w + 0.5 {
            l = p.text.layout(cell, &style.truncate(w));
        }
        let at = if k < 64 && cols.right & (1 << k) != 0 { x + w - l.size.x } else { x };
        p.text(vec2(at, r.rect.center().y - l.size.y * 0.5), &l, color);
        x += w + TABLE_GAP;
    }
    if let Some(c) = rule {
        p.fill(
            Rect { min: vec2(r.rect.min.x, r.rect.max.y - 0.5), max: vec2(r.rect.max.x, r.rect.max.y + 0.5) },
            0.0,
            c,
        );
    }
}

/// Column widths for a table `total` points wide with `gap` between the
/// columns. `widths` holds the width of the widest cell of every column and
/// is replaced by the widths to use: those widths with the spare room shared
/// in proportion, or, when they do not fit, the widest columns cut back
/// equally until they do, so narrow columns keep their size.
pub(crate) fn fit_columns(widths: &mut [f32], total: f32, gap: f32) {
    let n = widths.len();
    if n == 0 {
        return;
    }
    let room = (total - gap * (n as f32 - 1.0)).max(0.0);
    let sum: f32 = widths.iter().sum();
    if sum <= room {
        for w in widths.iter_mut() {
            *w = if sum > 0.0 { *w * room / sum } else { room / n as f32 };
        }
        return;
    }
    // The widest width a column may keep, found by halving: the columns
    // narrower than it keep theirs, the others share what is left.
    let (mut lo, mut hi) = (0.0f32, widths.iter().fold(0.0f32, |a, w| a.max(*w)));
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        let used: f32 = widths.iter().map(|w| w.min(mid)).sum();
        if used > room {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    for w in widths.iter_mut() {
        *w = w.min(lo);
    }
}

/// Whether a cell is a number, with a sign, a currency sign or a short unit
/// such as "%", "ms" or "to 16" about it.
fn is_number(cell: &str) -> bool {
    let t = cell.trim();
    let body = t.trim_start_matches(['+', '-', '\u{2212}', '~', '$', '\u{20ac}', '\u{a3}']);
    body.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars().filter(|c| c.is_alphabetic()).count() <= 5
}

/// A row of a settings list: an optional colored icon, a title, and controls
/// at the trailing end. Screen readers name the trailing controls after the
/// title.
pub struct SettingsRow<'a> {
    icon: Option<(Icon, Color)>,
    title: &'a str,
}

impl<'a> SettingsRow<'a> {
    /// Creates a row with a title.
    pub fn new(title: &'a str) -> Self {
        Self { icon: None, title }
    }
    /// Shows `icon` in white on a rounded square of `color` before the title.
    pub fn icon(mut self, icon: Icon, color: Color) -> Self {
        self.icon = Some((icon, color));
        self
    }

    /// Shows the row. `trailing` draws the controls at its end.
    pub fn show(self, ui: &mut Ui, trailing: impl FnOnce(&mut Ui)) {
        let w = ui.available_width();
        let id = ui.next_id();
        // Right aligned by remembering last frame's width.
        #[derive(Clone, Copy, Default)]
        struct W(f32);
        let prev: Option<W> = ui.ctx.try_get(id);
        if prev.is_none() {
            ui.ctx.request_relayout();
        }
        let tw = prev.map_or(0.0, |w| w.0);
        let lead = if self.icon.is_some() { 40.0 } else { 0.0 };
        // The controls keep to the trailing edge. Where they did not fit
        // beside the title, it wraps onto more lines, as on iOS, and the row
        // grows. Controls that fill the row, such as a slider, take the room
        // they are given and so always fit.
        let st = TextStyle::new(ui.ctx.theme.body_size);
        let mut l = ui.layout_text(self.title, &st);
        let beside = w - lead - l.size.x - 16.0;
        if tw > beside + 0.5 {
            let room = (w - lead - tw - 16.0).max(40.0);
            l = ui.layout_text(self.title, &st.wrap(room));
        }
        let r = ui.allocate(vec2(w, 40.0f32.max(l.size.y + 12.0)));
        let c = ui.surface.text_color();
        let mut x = r.min.x;
        let mut p = ui.painter();
        if let Some((i, bg)) = self.icon {
            let b = Rect::from_center_size(vec2(x + 14.0, r.center().y), Vec2::splat(28.0));
            p.gradient(b, 8.0, bg.lerp(Color::WHITE, 0.14), bg, vec2(0.0, 1.0));
            p.icon(b.center(), 17.0, i, Color::WHITE);
            x += lead;
        }
        p.text(vec2(x, r.center().y - l.size.y * 0.5), &l, c);
        let left = x + l.size.x + 16.0;
        if let Some(n) = ui.access(id.with("title"), Role::Label, r) {
            n.label(self.title);
        }
        let tr = Rect { min: vec2((r.max.x - tw).max(left), r.min.y), max: r.max };
        let from = ui.ctx.access_nodes().len();
        let (_, used) = ui.row_sized(id, tr, trailing);
        ui.ctx.access_label_since(from, self.title);
        ui.ctx.set(id, W(used.x));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_spare_room_in_proportion() {
        let mut w = [40.0, 80.0, 40.0];
        fit_columns(&mut w, 400.0, 10.0);
        // 380 to share out between columns of 1 : 2 : 1.
        for (got, want) in w.iter().zip([95.0, 190.0, 95.0]) {
            assert!((got - want).abs() < 0.01, "{w:?}");
        }
        let used: f32 = w.iter().sum::<f32>() + 20.0;
        assert!((used - 400.0).abs() < 0.01);
    }

    #[test]
    fn the_widest_columns_give_way_first() {
        // Needs 34 + 85 + 98 + 24 = 241 but has 200: the narrow column is
        // spared and the two wide ones are cut back equally.
        let mut w = [34.0, 85.0, 98.0];
        fit_columns(&mut w, 200.0, 12.0);
        assert_eq!(w[0], 34.0);
        assert!((w[1] - w[2]).abs() < 0.01, "{w:?}");
        let used: f32 = w.iter().sum::<f32>() + 24.0;
        assert!(used <= 200.001 && used > 199.9, "{used}");
        assert!(w[1] < 85.0 && w[2] < 98.0);
    }

    #[test]
    fn no_column_is_wider_than_the_room_and_none_is_negative() {
        let mut w = [300.0, 10.0];
        fit_columns(&mut w, 100.0, 12.0);
        assert!(w.iter().all(|w| *w >= 0.0));
        assert!(w.iter().sum::<f32>() + 12.0 <= 100.001, "{w:?}");
        assert_eq!(w[1], 10.0);
        let mut none: [f32; 0] = [];
        fit_columns(&mut none, 100.0, 12.0);
        let mut tiny = [50.0, 50.0];
        fit_columns(&mut tiny, 4.0, 12.0);
        assert!(tiny.iter().all(|w| *w == 0.0), "{tiny:?}");
    }

    #[test]
    fn numbers_are_found_by_their_first_digit() {
        for yes in ["8", "0", "62%", "1 to 16", "-3.5", "+12 ms", "$4.99", "\u{2212}7", ".5"] {
            assert!(is_number(yes), "{yes}");
        }
        for no in ["Lens", "Backdrop", "Mip chain", "2 Apple Street", "", "...", "v2"] {
            assert!(!is_number(no), "{no}");
        }
    }
}
