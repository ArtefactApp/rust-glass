//! Reference renders for ports of the glass to other toolkits
//! (`--glassref DIR`): a wallpaper alone, and the same wallpaper under a set
//! of glass shapes in every material, at a phone's size (1240 x 2772 pixels
//! at 3.5 pixels per point). A port draws `background.png` pixel for pixel
//! and the shapes listed in `scene.txt` over it, and compares its picture
//! with `glass.png`.

use rust_glass::headless::Headless;
use rust_glass::prelude::*;

use crate::art;

/// One glass shape of the scene: where, its corners, its material.
pub struct RefShape {
    pub name: &'static str,
    pub rect: Rect,
    pub corner: Corner,
    pub material: Material,
}

/// The shapes, in points, in drawing order.
pub fn scene() -> Vec<RefShape> {
    let r = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(vec2(x, y), vec2(w, h));
    vec![
        RefShape { name: "regular capsule", rect: r(24.0, 90.0, 132.0, 44.0), corner: Corner::Capsule, material: Material::REGULAR },
        RefShape { name: "regular circle", rect: r(190.0, 90.0, 44.0, 44.0), corner: Corner::Capsule, material: Material::REGULAR },
        RefShape { name: "large circle", rect: r(260.0, 84.0, 58.0, 58.0), corner: Corner::Capsule, material: Material::REGULAR },
        RefShape { name: "thick panel", rect: r(24.0, 180.0, 306.0, 190.0), corner: Corner::Radius(28.0), material: Material::THICK },
        RefShape { name: "clear capsule", rect: r(24.0, 410.0, 140.0, 44.0), corner: Corner::Capsule, material: Material::CLEAR },
        RefShape {
            name: "tinted capsule",
            rect: r(190.0, 410.0, 132.0, 44.0),
            corner: Corner::Capsule,
            material: rust_glass::widgets::button::tinted(Material::REGULAR, Color::BLUE),
        },
        RefShape { name: "lens", rect: r(24.0, 500.0, 70.0, 42.0), corner: Corner::Capsule, material: Material::LENS },
        RefShape { name: "blob", rect: r(120.0, 496.0, 90.0, 50.0), corner: Corner::Capsule, material: Material::BLOB },
        RefShape { name: "rounded card", rect: r(24.0, 590.0, 306.0, 120.0), corner: Corner::Radius(20.0), material: Material::REGULAR },
    ]
}

struct RefApp {
    wallpaper: Vec<u8>,
    image: Option<ImageId>,
    glass: bool,
}

impl App for RefApp {
    fn setup(&mut self, ctx: &mut Context) {
        self.image = Some(ctx.add_image(1240, 2772, std::mem::take(&mut self.wallpaper)));
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        let layer = ctx.layer(Id::new("ref"), Order::Background);
        let screen = ctx.screen;
        let mut p = ctx.painter(layer, Rect::EVERYTHING);
        if let Some(img) = self.image {
            p.image(screen, 0.0, img, Rect::from_min_size(Vec2::ZERO, vec2(1.0, 1.0)), Color::WHITE);
        }
        if self.glass {
            for s in scene() {
                // Light glass, as over the bright wallpaper; nothing adapts,
                // so a port needs no measuring to match.
                let g = Glass::new(s.rect, s.corner, s.material);
                p.glass(&g);
            }
        }
    }
}

/// Writes `background.png`, `glass.png` and `scene.txt` to `dir`.
pub fn run(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (w, h, ppp) = (1240u32, 2772u32, 3.5f32);
    for glass in [false, true] {
        let mut host = Headless::new(w, h, ppp)?;
        host.ctx.quality = Quality::Full;
        let mut app = RefApp { wallpaper: art::WALLPAPERS[1].render(w, h), image: None, glass };
        app.setup(&mut host.ctx);
        for _ in 0..3 {
            host.step(&mut app, 1.0 / 60.0, &[]);
        }
        let name = if glass { "glass.png" } else { "background.png" };
        image::save_buffer(format!("{dir}/{name}"), &host.pixels(), w, h, image::ColorType::Rgba8)
            .map_err(|e| e.to_string())?;
    }
    // The scene, and every material parameter, as a port reads them.
    let mut out = String::new();
    for s in scene() {
        let m = s.material;
        out += &format!("{} | {:?} | {:?}\n  {:?}\n", s.name, s.rect, s.corner, m);
    }
    std::fs::write(format!("{dir}/scene.txt"), out).map_err(|e| e.to_string())
}
