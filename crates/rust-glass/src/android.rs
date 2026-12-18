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
use crate::input::{Event, ImeField, ImeState, Key};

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

/// Choices made in the system's text toolbar, oldest first: 1 cut, 2 copy,
/// 3 paste, 4 select all, 9 the toolbar was dismissed by the system.
static TEXT_COMMANDS: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// Called by `GlassActivity` when an item of the text toolbar is chosen.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rustglass_GlassActivity_nativeTextCommand(
    _env: *mut c_void,
    _this: *mut c_void,
    command: i32,
) {
    TEXT_COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).push(command);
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

/// Plays the haptic feel with code `feel` (see `haptics::Feel`).
pub(crate) fn haptic(app: &AndroidApp, feel: i32) {
    call_activity_ints(app, "glassFeel", &[feel]);
}

/// Plays `count` rising ticks `gap` milliseconds apart.
pub(crate) fn haptic_cascade(app: &AndroidApp, count: i32, gap: i32) {
    call_activity_ints(app, "glassCascade", &[count, gap]);
}

/// The system's "remove animations" setting is on.
pub(crate) fn animations_off(app: &AndroidApp) -> bool {
    call_activity(app, "glassAnimationsOff", None).as_deref() == Some("1")
}

/// Moves the app to the background, as Back does on an app's first screen.
pub(crate) fn move_to_back(app: &AndroidApp) {
    call_activity(app, "glassMoveToBack", None);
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

/// Reports the CPU and GPU work of a frame to the activity's hint session.
/// The GPU's is 0 when it is not measured.
pub(crate) fn report_frame_work(app: &AndroidApp, cpu_nanos: i64, gpu_nanos: i64) {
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
        env.call_method(
            &activity,
            &method,
            jni::jni_sig!("(JJ)V"),
            &[JValue::Long(cpu_nanos), JValue::Long(gpu_nanos)],
        )?;
        Ok(())
    });
    if let Err(e) = result
        && !LOGGED_ERROR.swap(true, Ordering::Relaxed)
    {
        log::warn!("reporting frame work: {e}");
    }
}

/// Calls a method of the activity that takes ints and returns nothing.
fn call_activity_ints(app: &AndroidApp, name: &str, args: &[i32]) {
    use jni::objects::JObject;
    use jni::strings::JNIString;
    use jni::{JValue, JavaVM};
    // SAFETY: android-activity keeps the VM and the activity alive while
    // the app runs.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let sig = format!("({})V", "I".repeat(args.len()));
    let result: Result<(), jni::errors::Error> = vm.attach_current_thread(|env| {
        // SAFETY: a global reference held by android-activity.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let values: Vec<JValue> = args.iter().map(|v| JValue::Int(*v)).collect();
        let sig = jni::signature::RuntimeMethodSignature::from_str(&sig)?;
        env.call_method(&activity, JNIString::from(name), sig.method_signature(), &values)?;
        Ok(())
    });
    if let Err(e) = result {
        log::warn!("{name}: {e}");
    }
}

/// Byte offset in `s` of the UTF-16 offset `u`.
fn byte_at(s: &str, u: usize) -> usize {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        if units >= u {
            return i;
        }
        units += c.len_utf16();
    }
    s.len()
}

/// UTF-16 offset of the byte offset `b` in `s`.
fn utf16_at(s: &str, b: usize) -> usize {
    let mut b = b.min(s.len());
    while !s.is_char_boundary(b) {
        b -= 1;
    }
    s[..b].encode_utf16().count()
}

fn from_android(s: &TextInputState) -> ImeState {
    let t = &s.text;
    ImeState {
        text: t.clone(),
        selection: (byte_at(t, s.selection.start), byte_at(t, s.selection.end)),
        composing: s
            .compose_region
            .map(|c| (byte_at(t, c.start.min(c.end)), byte_at(t, c.start.max(c.end))))
            .filter(|(a, b)| a < b),
    }
}

fn to_android(s: &ImeState) -> TextInputState {
    let t = &s.text;
    TextInputState {
        text: t.clone(),
        selection: TextSpan { start: utf16_at(t, s.selection.0), end: utf16_at(t, s.selection.1) },
        compose_region: s.composing.map(|(a, b)| TextSpan { start: utf16_at(t, a), end: utf16_at(t, b) }),
    }
}

/// Keeps GameActivity's input connection and the focused field in step, as
/// a native text field does: the keyboard holds the field's whole text,
/// selection and composing word, so all its features (swipe to delete,
/// corrections, moving the caret with the space bar, glide typing) work
/// on the real text. Its edits come back as [`Event::ImeEdit`].
#[derive(Default)]
pub(crate) struct Keyboard {
    shown: bool,
    /// Multi line and password, of the field the keyboard was set up for.
    kind: (bool, bool),
    /// The state the keyboard and the field agree on.
    known: Option<ImeState>,
}

impl Keyboard {
    /// The keyboard was asked to show for a focused field.
    pub(crate) fn is_shown(&self) -> bool {
        self.shown
    }

    /// Hides the keyboard.
    pub(crate) fn hide(&mut self, app: &AndroidApp) {
        if self.shown {
            app.hide_soft_input(false);
            self.shown = false;
            self.known = None;
        }
    }

    /// Brings the keyboard in step with the focused field after a frame:
    /// shows it for a field, hides it without one, and passes on changes the
    /// field made itself (a tap that moved the caret, a paste, an undo).
    pub(crate) fn sync(&mut self, app: &AndroidApp, field: Option<&ImeField>) {
        let Some(f) = field else {
            self.hide(app);
            return;
        };
        let kind = (f.multiline, f.password);
        let fresh = !self.shown || kind != self.kind;
        if fresh {
            let mut input = InputType::TYPE_CLASS_TEXT;
            let mut options = ImeOptions::IME_FLAG_NO_FULLSCREEN | ImeOptions::IMG_FLAG_NO_EXTRACT_UI;
            if f.password {
                input |= InputType::TYPE_TEXT_VARIATION_PASSWORD;
                options |= ImeOptions::IME_FLAG_NO_PERSONALIZED_LEARNING;
            } else if f.multiline {
                input |= InputType::TYPE_TEXT_FLAG_MULTI_LINE | InputType::TYPE_TEXT_FLAG_CAP_SENTENCES;
                options |= ImeOptions::IME_FLAG_NO_ENTER_ACTION;
            }
            app.set_ime_editor_info(input, TextInputAction::Done, options);
            self.kind = kind;
        }
        let known = self.known.as_ref();
        if fresh || known != Some(&f.state) {
            match known {
                // Only the selection moved: tell the keyboard without
                // restarting it, as a native field does.
                Some(k) if !fresh && k.text == f.state.text => {
                    let a = to_android(&f.state);
                    let c = a.compose_region.map_or((-1, -1), |c| (c.start as i32, c.end as i32));
                    call_activity_ints(
                        app,
                        "glassSetSelection",
                        &[a.selection.start as i32, a.selection.end as i32, c.0, c.1],
                    );
                }
                // New text (focus, paste, undo): the keyboard starts over.
                _ => app.set_text_input_state(to_android(&f.state)),
            }
            self.known = Some(f.state.clone());
        }
        if !self.shown {
            // Explicit, so it shows again after the user closed it.
            app.show_soft_input(false);
            self.shown = true;
        }
    }

    /// Reads what the keyboard did and adds it to `events`.
    pub(crate) fn poll(&mut self, app: &AndroidApp, events: &mut Vec<Event>) -> bool {
        let actions = ACTIONS.swap(0, Ordering::AcqRel);
        if !self.shown {
            return false;
        }
        for _ in 0..actions {
            events.push(Event::Key(Key::Enter));
        }
        let state = from_android(&app.text_input_state());
        if self.known.as_ref() == Some(&state) {
            return actions > 0;
        }
        self.known = Some(state.clone());
        events.push(Event::ImeEdit(state));
        true
    }
}

/// Shows Android's own floating text toolbar for a selection made with a
/// finger, and turns its choices into edits of the focused field.
#[derive(Default)]
pub(crate) struct TextToolbarHost {
    /// What the toolbar shows now: the request passed to the activity.
    shown: Option<String>,
    /// A request the system dismissed (a tap elsewhere, Back, a copy). It
    /// stays hidden until the selection changes.
    dismissed: Option<String>,
}

impl TextToolbarHost {
    /// Shows, moves or hides the toolbar after a frame. `ppp` converts the
    /// selection to pixels.
    pub(crate) fn sync(&mut self, app: &AndroidApp, wanted: Option<&crate::input::TextToolbar>, ppp: f32) {
        let Some(t) = wanted else {
            self.dismissed = None;
            if self.shown.take().is_some() {
                call_activity(app, "glassHideTextToolbar", None);
            }
            return;
        };
        let flags = t.cut as i32
            | (t.copy as i32) << 1
            | (t.paste as i32) << 2
            | (t.select_all as i32) << 3
            | ((!t.selected.is_empty()) as i32) << 4;
        let r = t.rect;
        let request = format!(
            "{},{},{},{},{flags}
{}",
            (r.min.x * ppp).round() as i32,
            (r.min.y * ppp).round() as i32,
            (r.max.x * ppp).round() as i32,
            (r.max.y * ppp).round() as i32,
            t.selected
        );
        if self.dismissed.as_ref() == Some(&request) || self.shown.as_ref() == Some(&request) {
            return;
        }
        self.dismissed = None;
        call_activity(app, "glassShowTextToolbar", Some(&request));
        self.shown = Some(request);
    }

    /// Adds the toolbar's choices to `events`: cut, copy and select all as
    /// their shortcuts, paste as the clipboard's text.
    pub(crate) fn poll(&mut self, app: &AndroidApp, events: &mut Vec<Event>) -> bool {
        let commands = std::mem::take(&mut *TEXT_COMMANDS.lock().unwrap_or_else(|e| e.into_inner()));
        let command = crate::input::Modifiers { ctrl: true, command: true, ..Default::default() };
        let mut any = false;
        for c in commands {
            let shortcut = match c {
                1 => Some('x'),
                2 => Some('c'),
                4 => Some('a'),
                _ => None,
            };
            if let Some(k) = shortcut {
                events.extend([
                    Event::Modifiers(command),
                    Event::Key(Key::Char(k)),
                    Event::Modifiers(Default::default()),
                ]);
            } else if c == 3 {
                if let Some(t) = paste(app) {
                    events.push(Event::Paste(t));
                }
            } else if c == 9 {
                self.dismissed = self.shown.take();
            }
            any = true;
        }
        any
    }
}
