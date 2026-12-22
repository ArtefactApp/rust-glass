//! A cached layer looks the same as the content drawn in place, and takes
//! input where it is shown.

use rust_glass::headless::Headless;
use rust_glass::input::Event;
use rust_glass::prelude::*;

const W: u32 = 240;
const H: u32 = 320;

/// A wallpaper, cards and text, drawn moved by `dx` either in place or
/// through a cached layer.
struct Scene {
    wallpaper: Option<ImageId>,
    cached: bool,
    dx: f32,
    opacity: f32,
    /// The color of the second card.
    shade: f32,
    clicks: u32,
}

impl Scene {
    fn new(cached: bool, dx: f32) -> Self {
        Self { wallpaper: None, cached, dx, opacity: 1.0, shade: 0.2, clicks: 0 }
    }

    fn content(&mut self, ctx: &mut Context, dx: f32, opacity: f32) {
        let layer = ctx.layer(Id::new("screen"), Order::Content);
        let clip = ctx.screen;
        let shade = self.shade;
        let card = |y: f32| Rect::from_min_size(vec2(20.0 + dx, y), vec2(150.0, 70.0));
        {
            let mut p = ctx.painter(layer, clip);
            p.opacity = opacity;
            p.fill(card(20.0), 18.0, Color::WHITE.alpha(0.86));
            p.fill(card(110.0), 18.0, Color::rgb(shade, 0.5, 0.9).alpha(0.7));
            p.shadow(card(200.0), 18.0, 6.0, Color::BLACK.alpha(0.3));
        }
        let r = ctx.interact(Id::new("button"), card(200.0), clip, layer, Sense::Click);
        if r.clicked {
            self.clicks += 1;
        }
    }
}

impl App for Scene {
    fn setup(&mut self, ctx: &mut Context) {
        // A wallpaper that changes across the screen.
        let mut px = Vec::with_capacity(64 * 64 * 4);
        for y in 0..64u32 {
            for x in 0..64u32 {
                px.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, 160, 255]);
            }
        }
        self.wallpaper = Some(ctx.add_image(64, 64, px));
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        if let Some(image) = self.wallpaper {
            ctx.background().image(screen, 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        }
        let (dx, opacity) = (self.dx, self.opacity);
        if self.cached {
            ctx.cached_layer("screen", vec2(dx, 0.0), opacity, |ctx| self.content(ctx, 0.0, 1.0));
        } else {
            self.content(ctx, dx, opacity);
        }
    }
}

fn host() -> Option<Headless> {
    // No GPU on this machine: nothing to compare.
    Headless::new(W, H, 1.0).ok()
}

/// The largest difference of any channel.
fn diff(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
}

fn render(scene: &mut Scene, frames: &[&dyn Fn(&mut Scene)]) -> Option<Vec<u8>> {
    let mut h = host()?;
    scene.setup(&mut h.ctx);
    for f in frames {
        f(scene);
        h.step(scene, 1.0 / 60.0, &[]);
    }
    Some(h.pixels())
}

#[test]
fn a_moved_cached_layer_looks_like_the_content_in_place() {
    for dx in [37.0, -23.0] {
        let Some(live) = render(&mut Scene::new(false, dx), &[&|_| {}]) else { return };
        let cached = render(&mut Scene::new(true, dx), &[&|_| {}]).unwrap();
        assert!(diff(&live, &cached) <= 2, "at {dx}: differs by {}", diff(&live, &cached));
        // Not because nothing moved.
        let still = render(&mut Scene::new(false, 0.0), &[&|_| {}]).unwrap();
        assert!(diff(&still, &cached) > 40);
    }
}

#[test]
fn a_faded_cached_layer_looks_like_the_content_faded() {
    // The cards do not overlap, so fading the whole equals fading each.
    let fade = |s: &mut Scene| s.opacity = 0.4;
    let Some(live) = render(&mut Scene::new(false, 12.0), &[&fade]) else { return };
    let cached = render(&mut Scene::new(true, 12.0), &[&fade]).unwrap();
    assert!(diff(&live, &cached) <= 2, "differs by {}", diff(&live, &cached));
}

#[test]
fn a_cached_layer_redraws_what_changed() {
    // The second card changes color while the layer moves: the texture is
    // drawn again where it changed, and the rest is kept.
    let first = |s: &mut Scene| s.dx = 10.0;
    let second = |s: &mut Scene| {
        s.dx = 30.0;
        s.shade = 0.9;
    };
    let Some(live) = render(&mut Scene::new(false, 0.0), &[&first, &second]) else { return };
    let cached = render(&mut Scene::new(true, 0.0), &[&first, &second]).unwrap();
    assert!(diff(&live, &cached) <= 2, "differs by {}", diff(&live, &cached));
}

#[test]
fn a_cached_layer_takes_input_where_it_is_shown() {
    let Some(mut h) = host() else { return };
    let mut scene = Scene::new(true, 50.0);
    scene.setup(&mut h.ctx);
    h.step(&mut scene, 1.0 / 60.0, &[]);
    // The third card is at x 20..170 at rest, and shown at 70..220. A press
    // at 200 lands on it only where it is shown.
    let at = vec2(200.0, 230.0);
    h.step(&mut scene, 1.0 / 60.0, &[Event::PointerMoved(at)]);
    h.step(&mut scene, 1.0 / 60.0, &[Event::PointerDown]);
    h.step(&mut scene, 1.0 / 60.0, &[Event::PointerUp]);
    h.step(&mut scene, 1.0 / 60.0, &[]);
    assert_eq!(scene.clicks, 1);
}

/// Glass on a plain backdrop, so it shows the same wherever it is: moved in a
/// cached layer it must look as it does drawn in place, lit and shaded alike.
struct GlassScene {
    cached: bool,
    dx: f32,
}

impl App for GlassScene {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        ctx.clear_color = Color::rgb(0.35, 0.55, 0.85);
        let draw = |ctx: &mut Context, dx: f32| {
            let layer = ctx.layer(Id::new("glass"), Order::Content);
            let r = Rect::from_min_size(vec2(40.0 + dx, 60.0), vec2(140.0, 52.0));
            let clip = ctx.screen;
            ctx.painter(layer, clip).glass(&Glass::new(r, Corner::Capsule, Material::REGULAR));
        };
        if self.cached {
            ctx.cached_layer("glass", vec2(self.dx, 0.0), 1.0, |ctx| draw(ctx, 0.0));
        } else {
            draw(ctx, self.dx);
        }
    }
}

#[test]
fn glass_in_a_moved_cached_layer_is_lit_as_in_place() {
    let render = |cached| -> Option<Vec<u8>> {
        let mut h = Headless::new(W, H, 3.0).ok()?;
        let mut scene = GlassScene { cached, dx: 20.0 };
        for _ in 0..4 {
            h.step(&mut scene, 1.0 / 60.0, &[]);
        }
        Some(h.pixels())
    };
    let Some(live) = render(false) else { return };
    let cached = render(true).unwrap();
    let d = diff(&live, &cached);
    assert!(d <= 6, "glass differs by {d}");
}
