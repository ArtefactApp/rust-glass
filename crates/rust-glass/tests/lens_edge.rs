//! Glass reads only the blur levels that were captured for it.

use rust_glass::headless::Headless;
use rust_glass::prelude::*;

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
