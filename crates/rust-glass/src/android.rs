//! Android glue for the window host: safe areas from the activity, text from
//! the soft keyboard, the clipboard and links, and the system fonts.
//!
//! The activity must extend `dev.rustglass.GlassActivity` (in `android/` next
//! to this crate), which extends GameActivity. It reports the insets of the
//! system bars, the display cutout and the keyboard, and does the clipboard
//! and links for us.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use android_activity::AndroidApp;
use android_activity::input::{ImeOptions, InputType, TextInputAction, TextInputState, TextSpan};

use crate::context::Waker;
use crate::input::{Event, Key};

/// Left, top, right and bottom insets of the system bars and the cutout, then
/// the bottom inset of the keyboard, in pixels.
static INSETS: [AtomicI32; 5] = [const { AtomicI32::new(0) }; 5];
static INSETS_CHANGED: AtomicBool = AtomicBool::new(false);
static WAKER: Mutex<Option<Waker>> = Mutex::new(None);

pub(crate) fn set_waker(w: Waker) {
    *WAKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
}

/// Called by `GlassActivity` on its main thread whenever the insets change.
///
/// # Safety
///
/// Called by the Java VM only.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rustglass_GlassActivity_nativeInsets(
    _env: *mut c_void,
    _this: *mut c_void,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    keyboard: i32,
) {
    for (slot, v) in INSETS.iter().zip([left, top, right, bottom, keyboard]) {
        slot.store(v, Ordering::Relaxed);
    }
    INSETS_CHANGED.store(true, Ordering::Release);
    if let Some(w) = WAKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        w.wake();
    }
}

/// Presses of the action key of the soft keyboard (Done, Go, ...).
static ACTIONS: AtomicI32 = AtomicI32::new(0);

/// Called by `GlassActivity` when the action key of the keyboard is pressed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rustglass_GlassActivity_nativeEditorAction(
    _env: *mut c_void,
    _this: *mut c_void,
    _action: i32,
) {
    ACTIONS.fetch_add(1, Ordering::AcqRel);
    if let Some(w) = WAKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        w.wake();
    }
}

/// Insets in pixels, if they changed since the last call.
pub(crate) fn take_insets() -> Option<[f32; 5]> {
    INSETS_CHANGED
        .swap(false, Ordering::Acquire)
        .then(|| INSETS.each_ref().map(|v| v.load(Ordering::Relaxed) as f32))
}

/// Current insets in pixels.
pub(crate) fn insets() -> [f32; 5] {
    INSETS.each_ref().map(|v| v.load(Ordering::Relaxed) as f32)
}

/// Loads the fonts of the system, the vendor and the product partitions.
pub(crate) fn load_fonts(db: &mut cosmic_text::fontdb::Database) {
    for dir in ["/system/fonts", "/product/fonts", "/system_ext/fonts"] {
        db.load_fonts_dir(dir);
    }
}

/// Calls a method of the activity with a string argument and a string or no
/// result.
fn call_activity(app: &AndroidApp, name: &str, arg: Option<&str>) -> Option<String> {
    use jni::objects::{JObject, JString};
    use jni::strings::JNIString;
    use jni::{JValue, JavaVM};
    // SAFETY: android-activity keeps the VM and the activity alive while
    // the app runs.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let out: Result<Option<String>, jni::errors::Error> = vm.attach_current_thread(|env| {
        // SAFETY: a global reference held by android-activity.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let name = JNIString::from(name);
        let result = match arg {
            Some(a) => {
                let s = env.new_string(a)?;
                env.call_method(
                    &activity,
                    &name,
                    jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                    &[JValue::Object(&s)],
                )?
            }
            None => env.call_method(&activity, &name, jni::jni_sig!("()Ljava/lang/String;"), &[])?,
        };
        let obj = result.l()?;
        if obj.is_null() {
            return Ok(None);
        }
        let s = env.cast_local::<JString>(obj)?;
        Ok(Some(s.try_to_string(env)?))
    });
    out.unwrap_or_else(|e| {
        log::warn!("{name}: {e}");
        None
    })
}

pub(crate) fn copy(app: &AndroidApp, text: &str) {
    call_activity(app, "glassCopy", Some(text));
}

pub(crate) fn paste(app: &AndroidApp) -> Option<String> {
    call_activity(app, "glassPaste", None)
}

pub(crate) fn open_url(app: &AndroidApp, url: &str) {
    call_activity(app, "glassOpenUrl", Some(url));
}

/// Light status and navigation bar icons on a dark theme.
pub(crate) fn set_dark(app: &AndroidApp, dark: bool) {
    call_activity(app, "glassDarkTheme", Some(if dark { "1" } else { "0" }));
}

/// Asks the activity to report its insets again: they may have arrived
/// before the library was loaded.
pub(crate) fn request_insets(app: &AndroidApp) {
    call_activity(app, "glassRequestInsets", None);
}

/// Starts Android's performance hint session, if the OS supports it.
pub(crate) fn start_performance_hint(app: &AndroidApp) -> bool {
    call_activity(app, "glassStartPerformanceHint", None).as_deref() == Some("1")
}

/// Reports the CPU work used to draw a frame to the activity's hint session.
pub(crate) fn report_frame_work(app: &AndroidApp, duration_nanos: i64) {
    use jni::objects::JObject;
    use jni::strings::JNIString;
    use jni::{JValue, JavaVM};

    static LOGGED_ERROR: AtomicBool = AtomicBool::new(false);

    // SAFETY: android-activity keeps the VM and the activity alive while
    // the app runs.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let result: Result<(), jni::errors::Error> = vm.attach_current_thread(|env| {
        // SAFETY: a global reference held by android-activity.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let method = JNIString::from("glassReportFrameWork");
        env.call_method(&activity, &method, jni::jni_sig!("(J)V"), &[JValue::Long(duration_nanos)])?;
        Ok(())
    });
    if let Err(e) = result
        && !LOGGED_ERROR.swap(true, Ordering::Relaxed)
    {
        log::warn!("reporting frame work: {e}");
    }
}

/// Turns the text state of GameActivity's input connection into typed text,
/// deletions and the composition of the input method.
///
/// The connection holds the text typed since the field got focus. The part
/// outside the composing region is committed; when it changes, the
/// difference is sent as backspaces and text, as if typed at the caret.
#[derive(Default)]
pub(crate) struct Keyboard {
    shown: bool,
    committed: String,
    preedit: String,
}

fn empty_state() -> TextInputState {
    TextInputState { text: String::new(), selection: TextSpan { start: 0, end: 0 }, compose_region: None }
}

/// Byte range of `span` in `text`, snapped to character boundaries.
fn byte_range(text: &str, span: TextSpan) -> (usize, usize) {
    let snap = |mut i: usize| {
        i = i.min(text.len());
        while !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (a, b) = (snap(span.start.min(span.end)), snap(span.start.max(span.end)));
    (a, b)
}

impl Keyboard {
    /// Shows or hides the soft keyboard. A field that gets focus starts with
    /// an empty connection.
    pub(crate) fn show(&mut self, app: &AndroidApp, show: bool) {
        if show == self.shown {
            return;
        }
        self.shown = show;
        self.committed.clear();
        self.preedit.clear();
        if show {
            app.set_ime_editor_info(
                InputType::TYPE_CLASS_TEXT,
                TextInputAction::Done,
                ImeOptions::IME_FLAG_NO_FULLSCREEN | ImeOptions::IMG_FLAG_NO_EXTRACT_UI,
            );
            app.set_text_input_state(empty_state());
            app.show_soft_input(true);
        } else {
            app.hide_soft_input(true);
        }
    }

    /// Reads the connection and adds what changed to `events`.
    pub(crate) fn poll(&mut self, app: &AndroidApp, events: &mut Vec<Event>) -> bool {
        let actions = ACTIONS.swap(0, Ordering::AcqRel);
        if !self.shown {
            return false;
        }
        for _ in 0..actions {
            events.push(Event::Key(Key::Enter));
        }
        let state = app.text_input_state();
        let (committed, preedit, cursor) = match state.compose_region {
            Some(span) => {
                let (a, b) = byte_range(&state.text, span);
                let mut c = String::with_capacity(state.text.len());
                c.push_str(&state.text[..a]);
                c.push_str(&state.text[b..]);
                let (s, _) = byte_range(&state.text, state.selection);
                let caret = s.clamp(a, b) - a;
                (c, state.text[a..b].to_string(), Some((caret, caret)))
            }
            None => (state.text.clone(), String::new(), None),
        };
        let mut changed = false;
        if committed != self.committed {
            let common = self
                .committed
                .char_indices()
                .zip(committed.chars())
                .find(|((_, a), b)| a != b)
                .map_or(self.committed.len().min(committed.len()), |((i, _), _)| i);
            // `common` is a char boundary of both strings: they agree up to it.
            let removed = self.committed[common..].chars().count();
            for _ in 0..removed {
                events.push(Event::Key(Key::Backspace));
            }
            if !self.preedit.is_empty() {
                events.push(Event::Preedit(String::new(), None));
                self.preedit.clear();
            }
            if committed.len() > common {
                events.push(Event::Text(committed[common..].to_string()));
            }
            self.committed = committed;
            changed = true;
        }
        if preedit != self.preedit {
            events.push(Event::Preedit(preedit.clone(), cursor));
            self.preedit = preedit;
            changed = true;
        }
        changed |= actions > 0;
        // Keep the connection short, so it stays fast and a correction never
        // reaches far back. Only between words, with nothing composing.
        if state.compose_region.is_none() && self.committed.len() > 64 {
            app.set_text_input_state(empty_state());
            self.committed.clear();
        }
        changed
    }
}
