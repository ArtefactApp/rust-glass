//! The legacy glass buttons over the demo wallpaper, at the size of a phone
//! screenshot: `cargo run --example legacy_buttons -- wall.rgba out.raw 0.0 0.3`.

use rust_glass::headless::Headless;
use rust_glass::prelude::*;

const SIZE: (u32, u32) = (1080, 2400);
const PPP: f32 = 2.625;

struct Demo {
    wall: Option<ImageId>,
    pixels: Vec<u8>,
    surface: f32,
    top: f32,
    width: f32,
    label: &'static str,
}

impl App for Demo {
    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        ctx.theme.legacy_glass = true;
        ctx.theme.legacy_surface = self.surface;
        let screen = ctx.screen;
        let layer = ctx.layer(Id::new("demo"), Order::Content);
        let mut ui = Ui::new(ctx, layer, Id::new("demo"), screen);
        let wall = match self.wall {
            Some(wall) => wall,
            None => *self.wall.insert(ui.ctx.add_image(SIZE.0, SIZE.1, self.pixels.clone())),
        };
        ui.painter().image(screen, 0.0, wall, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        let at = Rect::from_min_size(
            vec2((SIZE.0 as f32 - self.width) * 0.5 / PPP, self.top / PPP),
            vec2(self.width / PPP, 48.0),
        );
        let layer = ui.ctx.layer(Id::new("button"), Order::Bar);
        let mut ui = Ui::new(ui.ctx, layer, Id::new("button"), screen);
        let glass = Glass::new(at, Corner::Capsule, ui.ctx.theme.regular);
        ui.painter().glass(&glass);
        let l = ui.layout_text(self.label, &TextStyle::new(15.0));
        ui.painter().text(at.center() - l.size * 0.5, &l, Color::BLACK);
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let pixels = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
    let buttons = [
        (0.0, 885.0, 534.0, "Transparent Liquid Button", &args[2]),
        (0.3, 1053.0, 459.0, "Surface Liquid Button", &args[3]),
    ];
    for (surface, top, width, label, out) in buttons {
        let mut head = Headless::new(SIZE.0, SIZE.1, PPP)?;
        let mut demo = Demo { wall: None, pixels: pixels.clone(), surface, top, width, label };
        for _ in 0..30 {
            head.step(&mut demo, 1.0 / 60.0, &[]);
        }
        std::fs::write(out, head.pixels()).map_err(|e| e.to_string())?;
    }
    Ok(())
}
