//! Renders the fold of the showcase's wallpaper picker frame by frame, for
//! slow motion review.
//!
//! cargo run --release -p showcase --bin fold -- DIR [fps] [style]
//!
//! With `open` as the style it films the opening of the wallpaper picker
//! and the options menu instead.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).cloned().unwrap_or_else(|| "captures/fold".into());
    let fps: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(900.0);
    let style = args.get(3).cloned().unwrap_or_default();
    // `open` films the opening of the morph buttons instead.
    if style == "open" {
        if let Err(e) = showcase::open_capture(&dir) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = showcase::fold_capture(&dir, fps, &style) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
