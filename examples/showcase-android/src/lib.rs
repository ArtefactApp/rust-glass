//! The showcase as an Android app. The activity (`app/`) loads this library
//! and calls `android_main` on its own thread.

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: rust_glass::android_activity::AndroidApp) {
    if let Err(e) = rust_glass::run(app, showcase::options(), showcase::Showcase::new()) {
        log::error!("{e}");
    }
}
