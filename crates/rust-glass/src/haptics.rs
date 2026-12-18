//! Haptic feedback. Every moment in the interface plays one named [`Feel`],
//! the vocabulary of Material 3 Expressive. Play one with
//! [`Context::haptic`](crate::Context::haptic).
//!
//! On Android the window host plays rich compositions of vibration
//! primitives where the device supports them, and the view's haptic
//! constants elsewhere, as touch feedback, so the phone's own strength
//! setting applies. A feel within 35 ms of the last is dropped, except
//! [`Feel::Confirm`] and [`Feel::Reject`]. On desktop, haptics do nothing.
//! [`Theme::haptics`](crate::Theme::haptics) turns them off.

/// A named moment of haptic feedback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feel {
    /// A glass button's click.
    Tap,
    /// Starting to drag something.
    Press,
    /// A selection changing, a threshold crossed, a snap.
    Tick,
    /// A switch or check turned on.
    ToggleOn,
    /// A switch or check turned off.
    ToggleOff,
    /// A commit, such as a drop accepted.
    Confirm,
    /// A destructive action, or something refused.
    Reject,
    /// A menu or fan opening.
    Rise,
    /// A menu or fan closing.
    Fall,
    /// Something turning, such as a photo rotated.
    Spin,
    /// A heavy landing.
    Thud,
    /// A glass button's long press blooming.
    Bloom,
}

impl Feel {
    /// Every feel, in the order of their codes.
    pub const ALL: [Feel; 12] = [
        Feel::Tap,
        Feel::Press,
        Feel::Tick,
        Feel::ToggleOn,
        Feel::ToggleOff,
        Feel::Confirm,
        Feel::Reject,
        Feel::Rise,
        Feel::Fall,
        Feel::Spin,
        Feel::Thud,
        Feel::Bloom,
    ];

    /// The feel's name.
    pub fn name(self) -> &'static str {
        match self {
            Feel::Tap => "Tap",
            Feel::Press => "Press",
            Feel::Tick => "Tick",
            Feel::ToggleOn => "Toggle on",
            Feel::ToggleOff => "Toggle off",
            Feel::Confirm => "Confirm",
            Feel::Reject => "Reject",
            Feel::Rise => "Rise",
            Feel::Fall => "Fall",
            Feel::Spin => "Spin",
            Feel::Thud => "Thud",
            Feel::Bloom => "Bloom",
        }
    }

    /// Its code for the platform side, 0 to 11.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn code(self) -> i32 {
        Feel::ALL.iter().position(|f| *f == self).unwrap_or(0) as i32
    }

    /// Not dropped by the throttle.
    pub(crate) fn always(self) -> bool {
        matches!(self, Feel::Confirm | Feel::Reject)
    }
}

/// Drops a feel within this many seconds of the last one played.
pub(crate) const THROTTLE: f64 = 0.035;
