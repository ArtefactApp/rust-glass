//! Renders the scenes of the Liquid Glass study (Apple's iOS 26 glass in the
//! simulator) in rust-glass, pixel for pixel in the same layout: an iPhone 17
//! Pro screen, 402 x 874 points at 3 pixels per point, the same synthetic
//! backgrounds and the same shapes, so the study's analysis scripts can
//! compare the two pictures.
//!
//! `liquid_ref OUT [--exp] [--mode light|dark] [--scene shapes|sizes]
//! [--variant regular|clear|tinted] [--bg white,black,grey,checker,...]`,
//! with `--tint T` the clear-to-tinted setting of experimental glass.
//!
//! Backgrounds: white, black, grey, checker, stripes, hstripes, split,
//! colorbars, gradient, `gNNN` (a uniform grey of level NNN) and `cRRGGBB` (a
//! uniform colour). Writes `OUT/MODE/SCENE-BG-VARIANT.png`.

use rust_glass::headless::Headless;
use rust_glass::prelude::*;

const W: u32 = 1206;
const H: u32 = 2622;
const S: u32 = 3;

/// The background `name`, as the study's `App/Backgrounds.swift` defines it.
fn background(name: &str) -> Option<Vec<u8>> {
    let bars: [[u8; 3]; 8] =
        [[255, 255, 255], [255, 255, 0], [0, 255, 255], [0, 255, 0], [255, 0, 255], [255, 0, 0], [0, 0, 255], [0, 0, 0]];
    let uniform = if let Some(l) = name.strip_prefix('g').and_then(|v| v.parse::<u8>().ok()) {
        Some([l, l, l])
    } else if let Some(hex) = name.strip_prefix('c').filter(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())) {
        let v = u32::from_str_radix(hex, 16).ok()?;
        Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
    } else {
        None
    };
    let mut px = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            let bw = |black: bool| if black { [0, 0, 0] } else { [255, 255, 255] };
            let c = if let Some(c) = uniform {
                c
            } else {
                match name {
                    "white" => [255, 255, 255],
                    "black" => [0, 0, 0],
                    "grey" => [128, 128, 128],
                    "checker" => bw(!(x / (8 * S) + y / (8 * S)).is_multiple_of(2)),
                    "stripes" => bw((x / S).is_multiple_of(2)),
                    "hstripes" => bw((y / S).is_multiple_of(2)),
                    "split" => bw(x < W / 2),
                    "colorbars" => bars[((x * 8 / W) as usize).min(7)],
                    // The position code: x and y as a 96 pt triangle wave in
                    // red and green, coarse x in blue.
                    "posenc" => {
                        let tri = |v: u32| {
                            let t = (v as f32 / S as f32 / 96.0).fract();
                            (255.0 * (1.0 - (2.0 * t - 1.0).abs())).round() as u8
                        };
                        [tri(x), tri(y), (255.0 * x as f32 / (W - 1) as f32).round() as u8]
                    }
                    "gradient" => {
                        let r = (255.0 * x as f32 / (W - 1) as f32).round() as u8;
                        let g = (255.0 * y as f32 / (H - 1) as f32).round() as u8;
                        [r, g, 255 - r]
                    }
                    _ => return None,
                }
            };
            px.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Some(px)
}

/// The shapes of a scene, in points: rectangle and corner.
fn shapes(scene: &str) -> Vec<(Rect, Corner)> {
    let r = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(vec2(x, y), vec2(w, h));
    let cap = Corner::Capsule;
    match scene {
        "sizes" => vec![
            (r(71.0, 526.0, 260.0, 28.0), cap),
            (r(71.0, 577.0, 260.0, 36.0), cap),
            (r(71.0, 632.0, 260.0, 46.0), cap),
            (r(71.0, 697.0, 260.0, 56.0), cap),
            (r(71.0, 774.0, 260.0, 72.0), cap),
            (r(215.0, 170.0, 120.0, 120.0), cap),
            (r(121.0, 320.0, 160.0, 160.0), cap),
            (r(33.0, 88.0, 24.0, 24.0), cap),
            (r(89.0, 84.0, 32.0, 32.0), cap),
            (r(153.0, 78.0, 44.0, 44.0), cap),
            (r(233.0, 68.0, 64.0, 64.0), cap),
            (r(56.0, 186.0, 88.0, 88.0), cap),
        ],
        _ => vec![
            (r(91.0, 352.0, 220.0, 46.0), cap),
            (r(141.0, 110.0, 120.0, 120.0), cap),
            (r(179.0, 268.0, 44.0, 44.0), cap),
            (r(131.0, 628.0, 140.0, 44.0), cap),
            (r(121.0, 722.0, 160.0, 46.0), cap),
            (r(51.0, 430.0, 300.0, 150.0), Corner::Radius(32.0)),
        ],
    }
}

struct Scene {
    pixels: Vec<u8>,
    image: Option<ImageId>,
    shapes: Vec<(Rect, Corner)>,
    variant: String,
}

impl App for Scene {
    fn setup(&mut self, ctx: &mut Context) {
        self.image = Some(ctx.add_image(W, H, std::mem::take(&mut self.pixels)));
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        let layer = ctx.layer(Id::new("liquid ref"), Order::Background);
        let screen = ctx.screen;
        if let Some(img) = self.image {
            let mut p = ctx.painter(layer, Rect::EVERYTHING);
            p.image(screen, 0.0, img, Rect::from_min_size(Vec2::ZERO, vec2(1.0, 1.0)), Color::WHITE);
        }
        let material = match self.variant.as_str() {
            "clear" => ctx.theme.clear,
            "thick" => ctx.theme.thick,
            "menu" => ctx.theme.menu,
            "lens" => ctx.theme.lens,
            "tinted" => rust_glass::widgets::button::tinted(ctx.theme.regular, ctx.theme.accent),
            _ => ctx.theme.regular,
        };
        for (i, (rect, corner)) in self.shapes.clone().into_iter().enumerate() {
            let mut g = Glass::new(rect, corner, material);
            ctx.prepare_glass(Id::new(("liquid ref shape", i)), &mut g, true);
            ctx.painter(layer, Rect::EVERYTHING).glass(&g);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().cloned().unwrap_or_else(|| "liquid-ref".into());
    let value = |flag: &str, default: &str| -> String {
        args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned()).unwrap_or_else(|| default.into())
    };
    let exp = args.iter().any(|a| a == "--exp");
    let tint: f32 = value("--tint", "0.5").parse().unwrap_or(0.5);
    let mode = value("--mode", "light");
    let scene = value("--scene", "shapes");
    let variants = value("--variant", "regular");
    let bgs = value("--bg", "white,black,grey,checker,stripes,split,colorbars,gradient");
    std::fs::create_dir_all(format!("{out}/{mode}")).expect("output folder");
    for variant in variants.split(',') {
        for bg in bgs.split(',') {
            let Some(pixels) = background(bg) else {
                eprintln!("unknown background {bg}");
                continue;
            };
            let mut host = Headless::new(W, H, S as f32).expect("gpu");
            host.ctx.theme.dark = mode == "dark";
            host.ctx.theme.experimental_glass = exp;
            host.ctx.theme.experimental_tint = tint;
            let mut app = Scene { pixels, image: None, shapes: shapes(&scene), variant: variant.into() };
            app.setup(&mut host.ctx);
            // Long enough for the glass to measure its backdrop and settle.
            for _ in 0..90 {
                host.step(&mut app, 1.0 / 60.0, &[]);
            }
            let path = format!("{out}/{mode}/{scene}-{bg}-{variant}.png");
            image::save_buffer(&path, &host.pixels(), W, H, image::ColorType::Rgba8).expect("write png");
            println!("{path}");
        }
    }
}
