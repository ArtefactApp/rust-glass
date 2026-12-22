//! The showcase as an Android app. The activity (`app/`) loads this library
//! and calls `android_main` on its own thread.

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: rust_glass::android_activity::AndroidApp) {
    // A frame trace for measuring, when the app's files hold `trace-on`
    // (put there with adb on a test device): every frame's times go to
    // `trace.txt` beside it.
    if let Some(dir) = app.internal_data_path()
        && dir.join("trace-on").exists()
    {
        // Safe: nothing else runs yet.
        unsafe { std::env::set_var("RUST_GLASS_TRACE", dir.join("trace.txt")) };
    }
    if let Err(e) = rust_glass::run(app, showcase::options(), showcase::Showcase::new()) {
        log::error!("{e}");
    }
}
