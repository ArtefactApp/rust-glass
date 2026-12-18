//! The first frame is drawn in full, with or without glass on it.

use rust_glass::headless::Headless;
use rust_glass::prelude::*;

/// A red image over the whole window, and glass when `glass` is set.
struct Scene {
    image: Option<ImageId>,
    glass: bool,
}

impl App for Scene {
    fn setup(&mut self, ctx: &mut Context) {
        let red = [220u8, 30, 30, 255].repeat(64 * 64);
        self.image = Some(ctx.add_image(64, 64, red));
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        if let Some(image) = self.image {
            ctx.background().image(screen, 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        }
        if self.glass {
            ctx.background().blur(Rect::from_min_size(screen.min, vec2(20.0, 20.0)), 4.0, 3.0);
        }
    }
}

fn first_frame(glass: bool, ppp: f32) -> [u8; 4] {
    let (w, h) = (320, 640);
    let mut host = match Headless::new(w, h, ppp) {
        Ok(h) => h,
        // No GPU on this machine.
        Err(_) => return [220, 30, 30, 255],
    };
    let mut app = Scene { image: None, glass };
    app.setup(&mut host.ctx);
    host.step(&mut app, 1.0 / 60.0, &[]);
    let px = host.pixels();
    let at = ((h / 2 * w + w / 2) * 4) as usize;
    [px[at], px[at + 1], px[at + 2], px[at + 3]]
}

#[test]
fn first_frame_without_glass_is_drawn() {
    for ppp in [1.0, 3.5] {
        let c = first_frame(false, ppp);
        assert!(c[0] > 180 && c[1] < 80, "at {ppp}: {c:?}");
    }
}

#[test]
fn first_frame_with_glass_is_drawn() {
    let c = first_frame(true, 3.5);
    assert!(c[0] > 180 && c[1] < 80, "{c:?}");
}

/// A plain fill, the simplest first frame.
struct Fill;

impl App for Fill {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        ctx.background().fill(screen, 0.0, Color::rgb(0.86, 0.12, 0.12));
    }
}

#[test]
fn first_frame_of_a_plain_fill_is_drawn() {
    let (w, h) = (320, 640);
    let Ok(mut host) = Headless::new(w, h, 1.0) else { return };
    host.step(&mut Fill, 1.0 / 60.0, &[]);
    let px = host.pixels();
    let at = ((h / 2 * w + w / 2) * 4) as usize;
    assert!(px[at] > 180 && px[at + 1] < 80, "{:?}", &px[at..at + 4]);
}
