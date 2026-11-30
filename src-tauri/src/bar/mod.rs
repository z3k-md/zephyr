//! The bar: the app's main window, summoned by a shortcut and hidden again on Esc or when it
//! loses focus.

use std::sync::atomic::{AtomicBool, Ordering};

static OPEN: AtomicBool = AtomicBool::new(false);

/// Whether the bar is open: summoned, and not hidden since. For work that only matters while
/// it is, and keys that go to the bar instead of an overlay.
pub fn is_open() -> bool {
    OPEN.load(Ordering::SeqCst)
}

/// Records the bar as open or hidden. Returns whether it was open before.
pub(crate) fn set_open(open: bool) -> bool {
    OPEN.swap(open, Ordering::SeqCst)
}
