//! A long session on a phone-sized screen (`--soak FILE`): round after
//! round, every page is opened, flung up and down with a finger, and closed
//! again. Each round's frame costs are written to FILE, so a cost that grows
//! with use shows as a rising column.

use rust_glass::input::Event;
use rust_glass::prelude::*;

use crate::capture::{DUNES, Rig};
use crate::pages::Page;

/// Frames of a phone at 120 Hz.
const DT: f64 = 1.0 / 120.0;

#[derive(Default)]
struct Round {
    frames: u64,
    ui: Vec<f32>,
    encode: Vec<f32>,
    gpu: Vec<f32>,
    allocs: u64,
    captured_kpx: u64,
    redrawn_kpx: u64,
    passes: u64,
    glasses: u64,
}

impl Round {
    fn step(&mut self, rig: &mut Rig, events: &[Event]) {
        let before = crate::allocations();
        rig.host.step(&mut rig.app, DT, events);
        self.allocs += crate::allocations() - before;
        let i = rig.host.info;
        self.frames += 1;
        self.ui.push(i.last.ui_ms);
        self.encode.push(i.last.encode_ms);
        if let Some(g) = i.last.gpu_ms {
            self.gpu.push(g);
        }
        self.captured_kpx += i.gpu.captured_px / 1000;
        self.redrawn_kpx += i.gpu.redrawn_px / 1000;
        self.passes += i.gpu.passes as u64;
        self.glasses += i.gpu.glasses as u64;
    }

    fn frames(&mut self, rig: &mut Rig, n: usize) {
        for _ in 0..n {
            self.step(rig, &[]);
        }
    }

    /// A finger taps, or holds for `hold` frames, at `at`, and whatever
    /// opened is closed again.
    fn touch(&mut self, rig: &mut Rig, at: Vec2, hold: usize) {
        self.step(rig, &[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown]);
        self.frames(rig, hold);
        self.step(rig, &[Event::PointerUp]);
        self.frames(rig, 60);
        self.step(rig, &[Event::Key(rust_glass::input::Key::Escape)]);
        self.frames(rig, 50);
    }

    /// A finger flicks the page: `dy` points per frame for six frames, then
    /// lets go while moving, and the page coasts.
    fn fling(&mut self, rig: &mut Rig, at: Vec2, dy: f32) {
        self.step(rig, &[Event::Touch(true), Event::PointerMoved(at), Event::PointerDown]);
        let mut p = at;
        for _ in 0..6 {
            p.y += dy;
            self.step(rig, &[Event::PointerMoved(p)]);
        }
        self.step(rig, &[Event::PointerUp]);
        self.frames(rig, 100);
    }
}

fn stats(v: &mut [f32]) -> (f32, f32, f32) {
    if v.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    v.sort_by(f32::total_cmp);
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    (mean, v[v.len() * 95 / 100], v[v.len() - 1])
}

/// Runs `rounds` rounds and writes one line per round to `path`.
pub fn run(path: &str, rounds: usize) -> Result<(), String> {
    let (w, h, ppp) = (1240, 2772, 3.5);
    let mut rig = Rig::new(w, h, ppp)?;
    rig.host.ctx.set_insets([0.0, 139.0 / ppp, 0.0, 56.0 / ppp, 0.0]);
    // One wallpaper all session, as on a phone: changing it is a render of
    // its own, not a cost of use.
    rig.app.wallpaper = DUNES;
    rig.step(&[Event::Touch(true), Event::PointerMoved(vec2(-50.0, -50.0))]);
    rig.settle(1.5);
    let screen = rig.host.ctx.screen;
    let middle = screen.center();
    if std::env::var("SOAK_IDLE").is_ok() {
        for page in Page::ALL {
            rig.app.nav.open = Some(page);
            rig.settle(3.0);
            let mut line = format!("{:<20} at rest:", page.title());
            for _ in 0..6 {
                rig.host.step(&mut rig.app, DT, &[]);
                let i = rig.host.info.gpu;
                line += &format!(
                    " [{} kpx, wants {} deadline {:?}]",
                    i.redrawn_px / 1000,
                    rig.host.ctx.wants_repaint(),
                    rig.host.ctx.repaint_deadline().map(|t| ((t - rig.host.ctx.time) * 1000.0) as i32)
                );
            }
            eprintln!("{line}");
        }
        rig.app.nav.open = None;
        rig.settle(3.0);
    }
    let mut out = String::from(
        "round\tframes\tui_mean\tui_p95\tui_max\tencode_mean\tencode_p95\tgpu_mean\tgpu_p95\tallocs_per_frame\tcaptured_kpx_per_frame\n",
    );
    for round in 0..rounds {
        let mut r = Round::default();
        for page in Page::ALL {
            let mark = (r.frames as usize, r.gpu.len(), r.captured_kpx, r.redrawn_kpx, r.passes, r.glasses);
            rig.app.nav.open = Some(page);
            r.frames(&mut rig, 70);
            // Down the page and back, quickly, as a thumb does.
            for _ in 0..3 {
                r.fling(&mut rig, middle + vec2(0.0, 200.0), -70.0);
            }
            for _ in 0..3 {
                r.fling(&mut rig, middle - vec2(0.0, 200.0), 70.0);
            }
            // Taps and holds on whatever is there: buttons swell, menus morph.
            let s = screen.shrink2(vec2(40.0, 120.0));
            for (k, hold) in [(0.1, 6), (0.3, 12), (0.5, 50), (0.7, 6), (0.9, 12)] {
                for x in [0.15, 0.5, 0.85] {
                    let at = vec2(s.min.x + s.width() * x, s.min.y + s.height() * k);
                    r.touch(&mut rig, at, hold);
                }
            }
            rig.app.nav.open = None;
            r.frames(&mut rig, 70);
            if round == 0 {
                let n = (r.frames as usize - mark.0).max(1) as f32;
                let mut g: Vec<f32> = r.gpu[mark.1..].to_vec();
                let (gm, gp, gx) = stats(&mut g);
                eprintln!(
                    "{:<20} gpu mean {gm:5.2} p95 {gp:5.2} max {gx:5.2} ms, captured {:5.0} kpx, redrawn {:5.0} kpx, {:4.1} passes, {:4.1} glass per frame",
                    page.title(),
                    (r.captured_kpx - mark.2) as f32 / n,
                    (r.redrawn_kpx - mark.3) as f32 / n,
                    (r.passes - mark.4) as f32 / n,
                    (r.glasses - mark.5) as f32 / n,
                );
            }
        }
        let n = r.frames.max(1);
        let (ui_mean, ui_p95, ui_max) = stats(&mut r.ui);
        let (enc_mean, enc_p95, _) = stats(&mut r.encode);
        let (gpu_mean, gpu_p95, _) = stats(&mut r.gpu);
        let (atlas, glyphs, resets) = rig.host.ctx.text.atlas_stats();
        eprintln!("round {round}: glyph atlas {atlas} px, {glyphs} glyphs, emptied {resets} times so far");
        let line = format!(
            "{round}\t{n}\t{ui_mean:.3}\t{ui_p95:.3}\t{ui_max:.2}\t{enc_mean:.3}\t{enc_p95:.3}\t{gpu_mean:.3}\t{gpu_p95:.3}\t{:.1}\t{}\n",
            r.allocs as f64 / n as f64,
            r.captured_kpx / n,
        );
        print!("{line}");
        out += &line;
    }
    std::fs::write(path, out).map_err(|e| e.to_string())
}
