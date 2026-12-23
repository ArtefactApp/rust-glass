//! The backdrop of a pass changes size with what its glass reads and is
//! released when unused. The picture must not depend on what was there before.

use rust_glass::headless::Headless;
use rust_glass::prelude::*;

/// Stripes, a mark that moves so every frame draws, and glass over the stripes.
struct Scene {
    blur: Option<f32>,
    mark: f32,
}

impl App for Scene {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let mut p = ctx.background();
        for i in 0..20 {
            let c = if i % 2 == 0 { Color::rgb(0.9, 0.2, 0.1) } else { Color::rgb(0.1, 0.3, 0.9) };
            p.fill(Rect::from_min_size(vec2(i as f32 * 16.0, 0.0), vec2(16.0, 320.0)), 0.0, c);
        }
        p.fill(Rect::from_min_size(vec2(self.mark, 300.0), vec2(8.0, 8.0)), 0.0, Color::WHITE);
        if let Some(blur) = self.blur {
            p.blur(Rect::from_min_size(vec2(60.0, 60.0), vec2(200.0, 160.0)), 12.0, blur);
        }
    }
}

#[test]
fn glass_looks_the_same_whatever_was_drawn_before() {
    let Ok(mut host) = Headless::new(320, 320, 1.0) else { return };
    let mut app = Scene { blur: None, mark: 0.0 };
    // Sharp glass, blurred glass and none, each kept until what it does not
    // need is released.
    for blur in [Some(8.0), Some(1.0), Some(8.0), None, Some(8.0), None, Some(1.0)] {
        app.blur = blur;
        for frame in 0..130 {
            app.mark = (frame % 50) as f32 * 4.0;
            host.step(&mut app, 1.0 / 60.0, &[]);
            if [0, 1, 119, 120, 121, 129].contains(&frame) {
                let Ok(mut fresh) = Headless::new(320, 320, 1.0) else { return };
                fresh.step(&mut app, 1.0 / 60.0, &[]);
                let (a, b) = (host.pixels(), fresh.pixels());
                let most = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(most <= Some(1), "blur {blur:?}, frame {frame}: off by {most:?}");
            }
        }
    }
}

/// A clear lens on white.
struct Lens;

impl App for Lens {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        let mut p = ctx.background();
        p.fill(screen, 0.0, Color::WHITE);
        let lens = Material { shadow: 0.0, dark_edge: 0.0, inner_shadow: 0.0, ..Material::LENS };
        p.glass(&Glass::new(Rect::from_min_size(vec2(100.0, 120.0), vec2(120.0, 80.0)), 40.0, lens));
    }
}

#[test]
fn a_clear_lens_reads_only_what_was_captured() {
    let Ok(mut host) = Headless::new(320, 320, 1.0) else { return };
    host.ctx.quality = Quality::Low;
    host.step(&mut Lens, 1.0 / 60.0, &[]);
    // Blur levels that were not captured are black.
    let darkest = host.pixels().chunks(4).map(|c| c[0].min(c[1]).min(c[2])).min();
    assert!(darkest > Some(200), "{darkest:?}");
}
