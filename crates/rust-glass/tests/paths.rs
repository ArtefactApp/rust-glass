//! Vector paths: what they cover on screen, that a scaling path comes to
//! rest sharp, and that the room they take in the glyph atlas stays bounded.

use rust_glass::headless::Headless;
use rust_glass::path::{FillRule, LineCap, Path, Stroke, Transform};
use rust_glass::prelude::*;

/// A red disc of radius 40 around (60, 60), a blue stroke from (130, 20)
/// to (130, 100) 6 points wide, an even-odd ring and a dashed line, on white.
struct Drawing {
    transform: Transform,
}

impl App for Drawing {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        let mut p = ctx.background();
        p.fill(screen, 0.0, Color::WHITE);
        let disc = Path::new().with_arc(vec2(60.0, 60.0), 40.0, 0.0, std::f32::consts::TAU).closed();
        p.fill_path_transformed(&disc, self.transform, FillRule::NonZero, Color::rgb(1.0, 0.0, 0.0));
        let line = Path::new().with_move_to(vec2(130.0, 20.0)).with_line_to(vec2(130.0, 100.0));
        p.stroke_path(&line, &Stroke::new(6.0).cap(LineCap::Butt), Color::rgb(0.0, 0.0, 1.0));
        // Two circles, one inside the other: even-odd leaves a ring.
        let mut ring = Path::new();
        ring.circle(vec2(60.0, 160.0), 30.0).circle(vec2(60.0, 160.0), 15.0);
        p.fill_path_transformed(&ring, Transform::IDENTITY, FillRule::EvenOdd, Color::BLACK);
        let dashed = Path::new().with_move_to(vec2(110.0, 160.0)).with_line_to(vec2(190.0, 160.0));
        p.stroke_path(&dashed, &Stroke::new(4.0).dash(&[10.0, 10.0], 0.0), Color::BLACK);
    }
}

fn px(pixels: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

#[test]
fn paths_cover_what_they_should_on_screen() {
    let Ok(mut host) = Headless::new(200, 200, 1.0) else { return };
    let mut app = Drawing { transform: Transform::IDENTITY };
    host.step(&mut app, 1.0 / 60.0, &[]);
    let pixels = host.pixels();
    let at = |x, y| px(&pixels, 200, x, y);
    let red = |c: [u8; 4]| c[0] > 240 && c[1] < 15 && c[2] < 15;
    let white = |c: [u8; 4]| c[0] > 240 && c[1] > 240 && c[2] > 240;
    assert!(red(at(60, 60)) && red(at(60, 25)) && red(at(95, 60)), "inside the disc");
    assert!(white(at(60, 15)) && white(at(105, 60)) && white(at(25, 25)), "outside it");
    // The edge is antialiased: a pixel the edge crosses is part covered.
    let partial = (80..96).filter(|&d| (30..225).contains(&at(d, d)[1])).count();
    assert!(partial >= 1, "no soft pixel on the diagonal edge");
    // The disc covers its area, give or take a pixel along the edge.
    let mut area = 0.0;
    for y in 0..120 {
        for x in 0..120 {
            area += 1.0 - at(x, y)[1] as f32 / 255.0;
        }
    }
    let want = std::f32::consts::PI * 40.0 * 40.0;
    assert!((area - want).abs() < 40.0, "area {area}, want {want}");
    // The stroke: 6 wide on whole pixels, crisp on both sides.
    let blue = |c: [u8; 4]| c[2] > 240 && c[0] < 15;
    assert!(
        (127..133).all(|x| blue(at(x, 60))),
        "inside the stroke: {:?}",
        (124..136).map(|x| at(x, 60)).collect::<Vec<_>>()
    );
    assert!(white(at(126, 60)) && white(at(133, 60)), "sharp at its sides");
    // The ring has a hole.
    assert!(at(60, 140)[0] < 15 && white(at(60, 160)), "ring and hole");
    // Dashes: on, off, on.
    assert!(at(115, 160)[0] < 15 && white(at(125, 160)) && at(135, 160)[0] < 15, "dashes");

    // Turned and scaled about the disc's center, the disc stays round there.
    app.transform =
        Transform::scale_about(vec2(60.0, 60.0), 0.5).then(Transform::rotate_about(vec2(60.0, 60.0), 0.6));
    host.step(&mut app, 1.0 / 60.0, &[]);
    let pixels = host.pixels();
    let at = |x, y| px(&pixels, 200, x, y);
    assert!(red(at(60, 60)) && red(at(60, 43)) && white(at(60, 37)) && white(at(83, 60)));
}

#[test]
fn a_scaling_path_asks_for_a_frame_to_come_to_rest_sharp() {
    let mut ctx = Context::new();
    let path = Path::new().with_arc(vec2(0.0, 0.0), 20.0, 0.0, std::f32::consts::TAU).closed();
    let mut t = 0.0;
    let mut frame = |ctx: &mut Context, scale: f32| {
        t += 1.0 / 60.0;
        ctx.begin_frame(vec2(400.0, 400.0), 2.0, t, &[]);
        let mut p = ctx.background();
        let tr = Transform::scale(scale).then_translate(vec2(200.0, 200.0));
        p.fill_path_transformed(&path, tr, FillRule::NonZero, Color::BLACK);
        ctx.end_frame();
        ctx.wants_repaint()
    };
    assert!(!frame(&mut ctx, 1.0), "a new path is drawn at rest");
    assert!(!frame(&mut ctx, 1.0));
    // A pinch: the scale changes every frame. Only every 3 percent or so is
    // rasterized again.
    let before = ctx.text.path_stats().0;
    for i in 1..=60 {
        assert!(frame(&mut ctx, 1.0 + i as f32 * 0.005), "scaling wants the next frame");
    }
    let tiles = ctx.text.path_stats().0 - before;
    assert!((5..=16).contains(&tiles), "{tiles} sizes rasterized for 60 frames");
    // It stops: the next frame draws it at rest and then nothing more.
    assert!(!frame(&mut ctx, 1.3));
    assert!(!frame(&mut ctx, 1.3));
}

#[test]
fn paths_never_crowd_out_the_glyphs() {
    let mut ctx = Context::new();
    let mut t = 0.0;
    let (_, _, glyph_resets) = ctx.text.atlas_stats();
    let mut most_rows = 0;
    let mut most_tiles = 0;
    // Hundreds of large shapes that never repeat, each a new raster: far
    // more than the atlas holds.
    for f in 0..200 {
        t += 1.0 / 60.0;
        ctx.begin_frame(vec2(1600.0, 1200.0), 1.0, t, &[]);
        region(&mut ctx, "page", rect(0.0, 0.0, 1600.0, 1200.0), |ui| {
            ui.label("Text drawn every frame keeps its glyphs");
        });
        let mut p = ctx.background();
        for i in 0..6 {
            let k = (f * 6 + i) as f32;
            let r = 150.0 + (k * 7.3) % 200.0;
            let c = vec2(200.0 + (k * 97.0) % 1200.0, 200.0 + (k * 53.0) % 800.0);
            let blob = Path::new().with_arc(c, r, k * 0.01, std::f32::consts::TAU).closed();
            p.stroke_path(&blob, &Stroke::new(3.0 + k * 0.001), Color::BLACK);
        }
        ctx.end_frame();
        let (tiles, rows, _) = ctx.text.path_stats();
        most_rows = most_rows.max(rows);
        most_tiles = most_tiles.max(tiles);
    }
    let (size, _, glyph_resets_after) = ctx.text.atlas_stats();
    let (_, _, path_resets) = ctx.text.path_stats();
    assert!(path_resets > 0, "the paths made room for themselves");
    assert!(most_rows <= size / 4, "paths took {most_rows} of {size} rows");
    assert!(most_tiles <= 1 << 15, "{most_tiles} tiles");
    assert_eq!(glyph_resets_after, glyph_resets, "the glyphs were never thrown out");
}

/// A large disc, drawn at `scale` about the middle of the window.
struct Big {
    scale: f32,
}

impl App for Big {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        let mut p = ctx.background();
        p.fill(screen, 0.0, Color::WHITE);
        let disc = Path::new().with_arc(vec2(0.0, 0.0), 280.0, 0.0, std::f32::consts::TAU).closed();
        let t = Transform::scale(self.scale).then_translate(vec2(300.0, 300.0));
        p.fill_path_transformed(&disc, t, FillRule::NonZero, Color::BLACK);
    }
}

#[test]
fn tiles_of_a_large_fill_meet_without_seams_at_rest_and_while_scaling() {
    let Ok(mut host) = Headless::new(600, 600, 1.0) else { return };
    let mut app = Big { scale: 1.0 };
    for scale in [1.0, 1.0, 1.013, 0.977, 0.951, 0.951] {
        app.scale = scale;
        host.step(&mut app, 1.0 / 60.0, &[]);
        let pixels = host.pixels();
        // Everything well inside the disc is fully covered, across the
        // edges of its tiles too.
        let r = 280.0 * scale - 3.0;
        for y in 0..600u32 {
            for x in 0..600u32 {
                let d = vec2(x as f32 + 0.5 - 300.0, y as f32 + 0.5 - 300.0).length();
                if d < r {
                    let c = px(&pixels, 600, x, y);
                    assert!(c[0] <= 2, "scale {scale}: ({x}, {y}) is {c:?}");
                }
            }
        }
    }
}
