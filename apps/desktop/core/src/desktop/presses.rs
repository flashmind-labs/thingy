//! Thingy's own keys and clicks: the system counts each as a press, but
//! they are not the user's. The Mac's hands note each one they post, and
//! the Option hotkey and the takeover watch leave them out.

use std::{
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// When Thingy last posted a key or click of its own, using the Mac for the
/// assistant, in nanoseconds since `own_press_base`; zero for never.
static OWN_PRESS: AtomicU64 = AtomicU64::new(0);

fn own_press_base() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now)
}

/// Thingy is about to post a key or click: the system counts it as a press,
/// but it is not the user's, so it must not cancel a hold of Option.
pub fn posting_press() {
    let nanos = own_press_base().elapsed().as_nanos();
    OWN_PRESS.store(
        u64::try_from(nanos).unwrap_or(u64::MAX).max(1),
        Ordering::Relaxed,
    );
}

/// How soon after one of Thingy's own keys a key in its windows is taken
/// for that key.
const OWN_KEY_ECHO: Duration = Duration::from_millis(300);

/// Whether Thingy posted a key or click just now, so a key its own window
/// sees may be that one, typed into the focused bar.
pub fn posted_just_now() -> bool {
    since_own_press().is_some_and(|since| since < OWN_KEY_ECHO)
}

/// How soon after one of Thingy's own keys a change of Option is taken
/// for that key. Modifier changes come later than keys, so it is longer.
const OWN_MODIFIER_ECHO: Duration = Duration::from_secs(1);

/// Whether a change of Option now is most likely Thingy's own, from a key
/// it posted.
pub fn own_modifier() -> bool {
    since_own_press().is_some_and(|since| since < OWN_MODIFIER_ECHO)
}

/// How long ago Thingy last posted a key or click, if it did.
pub fn since_own_press() -> Option<Duration> {
    match OWN_PRESS.load(Ordering::Relaxed) {
        0 => None,
        nanos => Some(
            own_press_base()
                .elapsed()
                .saturating_sub(Duration::from_nanos(nanos)),
        ),
    }
}
