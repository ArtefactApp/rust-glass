//! Sections and counters in the system trace (Perfetto, systrace) on Android,
//! for reading a frame's timing next to the display's. Each call costs one
//! check while no trace is recorded. Elsewhere they do nothing.

use std::ffi::CStr;

#[cfg(target_os = "android")]
mod sys {
    use std::ffi::c_char;
    #[link(name = "android")]
    unsafe extern "C" {
        pub fn ATrace_isEnabled() -> bool;
        pub fn ATrace_beginSection(name: *const c_char);
        pub fn ATrace_endSection();
        pub fn ATrace_setCounter(name: *const c_char, value: i64);
    }
}

/// A trace is being recorded.
#[inline]
pub(crate) fn enabled() -> bool {
    #[cfg(target_os = "android")]
    // SAFETY: no arguments; available from API 23.
    return unsafe { sys::ATrace_isEnabled() };
    #[cfg(not(target_os = "android"))]
    false
}

/// Starts a section on the calling thread; [`end`] closes it.
#[inline]
pub(crate) fn begin(name: &CStr) {
    #[cfg(target_os = "android")]
    if enabled() {
        // SAFETY: a NUL-terminated string.
        unsafe { sys::ATrace_beginSection(name.as_ptr()) };
    }
    #[cfg(not(target_os = "android"))]
    let _ = name;
}

/// Ends the section begun last on the calling thread.
#[inline]
pub(crate) fn end() {
    #[cfg(target_os = "android")]
    if enabled() {
        // SAFETY: closes the section begun by `begin`.
        unsafe { sys::ATrace_endSection() };
    }
}

/// Sets a counter track to `value`. API 29.
#[inline]
pub(crate) fn counter(name: &CStr, value: i64) {
    #[cfg(target_os = "android")]
    if enabled() {
        // SAFETY: a NUL-terminated string.
        unsafe { sys::ATrace_setCounter(name.as_ptr(), value) };
    }
    #[cfg(not(target_os = "android"))]
    let _ = (name, value);
}
