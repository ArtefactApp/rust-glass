//! The showcase as an Android app. The activity (`app/`) loads this library
//! and calls `android_main` on its own thread.

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: rust_glass::android_activity::AndroidApp) {
    // A frame trace for measuring, when the app's files hold `trace-on`
    // (put there with adb on a test device): every frame's times go to
    // `trace.txt` beside it.
    // The app's own files, or its files on shared storage, which adb can
    // write to on a phone that is not rooted.
    let dirs = [app.internal_data_path(), app.external_data_path()];
    if let Some(dir) = dirs.into_iter().flatten().find(|d| d.join("trace-on").exists()) {
        // Safe: nothing else runs yet.
        unsafe { std::env::set_var("RUST_GLASS_TRACE", dir.join("trace.txt")) };
        // Words in the file switch measuring variants on: see the showcase's
        // `setup`.
        if let Ok(words) = std::fs::read_to_string(dir.join("trace-on")) {
            unsafe { std::env::set_var("SHOWCASE_MEASURE", words.trim()) };
        }
    }
    if let Err(e) = rust_glass::run(app, showcase::options(), showcase::Showcase::new()) {
        log::error!("{e}");
    }
}
