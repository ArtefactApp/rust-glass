//! A payment screen with a distortion wave, after Libraries.dev's Send money
//! and USDC prototypes: Confirm sends a wave up the screen and the amount
//! turns into a receipt as the front passes it; or a green ring spreads out
//! of the avatar.

use rust_glass::prelude::*;
use rust_glass::wave::{DistortionWave, WaveStyle, WaveType};

use super::PHONE_MARGIN;

const PAGE: Color = Color::hex(0x0D0D0D);
const FAINT: Color = Color::hex(0x8F8F8F);
const SOFT: Color = Color::hex(0xD0D0D0);
const SUCCESS: Color = Color::hex(0x35BA00);
const AVATAR: Color = Color::hex(0xE07A5F);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Review,
    Sending,
    Sent,
    Returning,
}

pub struct State {
    wave: DistortionWave,
    /// 0 sends a wave up from Confirm, 1 a ring out of the avatar.
    mode: usize,
    phase: Phase,
    /// The receipt is showing.
    sent: bool,
    /// How far the amount has moved into the receipt, 0 to 1.
    amount: Spring,
    /// The check over the avatar.
    check: Spring,
    /// The button pulled in while the wave gathers.
    gulp: Spring,
    /// When the wave finished, to start over.
    landed_at: Option<f64>,
    press: Option<Vec2>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            wave: DistortionWave::new(WaveStyle::new(WaveType::Vertical)),
            mode: 0,
            phase: Phase::Review,
            sent: false,
            amount: Spring::new(0.0),
            check: Spring::new(0.0),
            gulp: Spring::new(1.0),
            landed_at: None,
            press: None,
        }
    }
}

impl State {
    fn reset(&mut self) {
        self.wave.reset();
        self.phase = Phase::Review;
        self.sent = false;
        self.landed_at = None;
    }
}

pub fn show(state: &mut State, ctx: &mut Context, area: Rect) {
    // The screen is dark behind everything, as the prototypes are.
    let backdrop = Rect { min: vec2(area.min.x, ctx.screen.min.y), max: vec2(area.max.x, ctx.screen.max.y) };
    let dt = ctx.dt;
    let now = ctx.time;
    let x = area.center().x;
    let top = area.min.y + 16.0;
    let avatar = Rect::from_center_size(vec2(x, top + 36.0), vec2(72.0, 72.0));
    let hero = vec2(x, top + 120.0);
    // The same margin as the other pages on a phone.
    let edge = if area.width() < 600.0 { PHONE_MARGIN } else { 20.0 };
    let button = Rect {
        min: vec2(area.min.x + edge, area.max.y - 88.0),
        max: vec2(area.max.x - edge, area.max.y - 30.0),
    };

    region(ctx, "waves page", area, |ui| {
        // Controls on it are drawn for a dark page.
        ui.surface = Surface::Content { dark: true };
        let mut p = ui.painter();
        p.fill(backdrop, 0.0, PAGE);
        // The avatar, turning into a green check once sent.
        let k = state.check.value.clamp(0.0, 1.2);
        p.fill(avatar, Corner::Capsule, AVATAR.lerp(SUCCESS, k.min(1.0)));
        p.stroke(avatar, Corner::Capsule, 1.0, Color::white(0.12));
        if k < 0.99 {
            let l = ui.ctx.text.layout("MC", &TextStyle::new(24.0).weight(Weight::Semibold));
            ui.painter().text_centered(avatar, &l, Color::WHITE.fade(1.0 - k.min(1.0)), 1.0);
        }
        if k > 0.01 {
            ui.painter().icon(avatar.center(), 34.0 * k, Icon::Check, Color::WHITE.fade(k.min(1.0)));
        }

        // The amount and the line under it, between the review and the receipt.
        let a = state.amount.value;
        let mix = |from: f32, to: f32| from + (to - from) * a;
        let big = ui.ctx.text.layout("$1,250.00", &TextStyle::new(53.0).weight(Weight::Medium));
        let scale = mix(1.0, 21.0 / 53.0);
        let at = Rect::from_center_size(vec2(x, top + mix(153.0, 104.0)), big.size);
        ui.painter().text_centered(at, &big, Color::WHITE, scale);
        let out = (a * 2.5).min(1.0);
        if out < 0.999 {
            let l = ui.ctx.text.layout("Sending to Maya Chen", &TextStyle::new(16.0).weight(Weight::Medium));
            let r = Rect::from_center_size(vec2(x, top + 103.5 - 10.0 * out), l.size);
            ui.painter().text_centered(r, &l, SOFT.fade(1.0 - out), 1.0);
        }
        let inn = ((a - 0.3) / 0.7).clamp(0.0, 1.0);
        if inn > 0.001 {
            let l = ui.ctx.text.layout("sent to Maya Chen", &TextStyle::new(21.0).weight(Weight::Medium));
            let r = Rect::from_center_size(vec2(x, top + 132.0 + 8.0 * (1.0 - inn)), l.size);
            ui.painter().text_centered(r, &l, FAINT.fade(inn), 1.0);
        }

        // The details.
        let rows = [("From", "Everyday •••• 4821"), ("Arrives", "In seconds"), ("Fee", "Free"), ("Note", "Studio rent")];
        let card = Rect::from_min_size(
            vec2(area.min.x + edge, top + 210.0),
            vec2(area.width() - 2.0 * edge, 52.0 * rows.len() as f32),
        );
        ui.painter().fill(card, 20.0, Color::hex(0x303030).alpha(0.5));
        for (i, (name, value)) in rows.iter().enumerate() {
            let y = card.min.y + 26.0 + 52.0 * i as f32;
            let n = ui.ctx.text.layout(name, &TextStyle::new(15.0));
            let v = ui.ctx.text.layout(value, &TextStyle::new(15.0).weight(Weight::Medium));
            let mut p = ui.painter();
            p.text(vec2(card.min.x + 18.0, y - n.size.y * 0.5), &n, FAINT);
            p.text(vec2(card.max.x - 18.0 - v.size.x, y - v.size.y * 0.5), &v, SOFT);
            if i > 0 {
                let line = Rect::from_min_size(vec2(card.min.x + 18.0, y - 26.0), vec2(card.width() - 36.0, 1.0));
                p.fill(line, 0.0, Color::hex(0xEBEBEB).alpha(0.1));
            }
        }

        // Up from the button, or a ring out of the avatar.
        let switch = Rect::from_center_size(vec2(x, card.max.y + 40.0), vec2(240.0, 32.0));
        ui.row_in_rect("mode", switch, |ui| {
            let before = state.mode;
            ui.add(Segmented::new(&mut state.mode, &["Send up", "Ring out"]).width(240.0));
            if state.mode != before {
                state.reset();
                let kind = if state.mode == 0 { WaveType::Vertical } else { WaveType::Center };
                state.wave.style = WaveStyle::new(kind);
            }
        });

        // Confirm, then Done.
        let br = button.scale_from_center(state.gulp.value, state.gulp.value);
        let r = ui.interact(ui.make_id("confirm"), button, Sense::Click);
        if r.pressed {
            state.press = r.pointer;
        }
        let label = if state.sent { "Done" } else { "Confirm" };
        let enabled = matches!(state.phase, Phase::Review | Phase::Sent);
        ui.painter().fill(br, Corner::Capsule, Color::hex(0xF8F8F8).fade(if enabled { 1.0 } else { 0.8 }));
        let l = ui.ctx.text.layout(label, &TextStyle::new(17.0).weight(Weight::Medium));
        ui.painter().text_centered(br, &l, PAGE, state.gulp.value);
        // The avatar sends the ring.
        let av = ui.interact(ui.make_id("avatar"), avatar, Sense::Click);

        let go = (r.clicked && state.mode == 0) || (av.clicked && state.mode == 1);
        if go && state.phase == Phase::Review {
            ui.ctx.haptic(Feel::Press);
            state.phase = Phase::Sending;
            let (from, focus) = if state.mode == 0 { (button, state.press) } else { (avatar, None) };
            state.wave.start(from, focus);
        } else if r.clicked && state.phase == Phase::Sent {
            ui.ctx.haptic(Feel::Tap);
            state.phase = Phase::Returning;
            state.sent = false;
            state.landed_at = None;
            state.wave.reverse();
        }
    });

    // The wave over everything.
    let ev = state.wave.show(ctx);
    if ev.launched {
        ctx.haptic(Feel::Rise);
    }
    if state.phase == Phase::Sending && !state.sent && state.wave.reached(hero) {
        state.sent = true;
        ctx.haptic(Feel::Confirm);
    }
    if state.phase == Phase::Sending && state.wave.flying() > state.wave.style.travel * 0.8 {
        state.phase = Phase::Sent;
    }
    match ev.finished {
        Some(true) => state.landed_at = Some(now),
        Some(false) => state.reset(),
        None => {}
    }
    // The receipt holds a moment, then it all starts over.
    if let Some(at) = state.landed_at
        && now - at > 2.0
        && state.phase == Phase::Sent
    {
        state.reset();
    }

    // Their motion: the button gathers with the wave and lets go with a
    // bounce; the receipt glides in on the wave's curve.
    let gathering = state.phase == Phase::Sending && state.wave.is_running() && state.wave.flying() <= 0.0;
    let gulp = if gathering { 0.93 } else { 1.0 };
    let mut moving = state.gulp.step(gulp, Tuning::new(0.32, if gathering { 1.0 } else { 0.45 }), dt);
    moving |= state.amount.step(state.sent as u32 as f32, Tuning::new(0.55, 1.0), dt);
    moving |= state.check.step(state.sent as u32 as f32, Tuning::new(0.42, 0.5), dt);
    if moving || state.phase != Phase::Review {
        ctx.request_repaint();
    }
}
