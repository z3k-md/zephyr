//! The dictation pill. It shows the transcript of a hold that types into whatever app
//! has focus, so it never takes that focus itself. Hidden until the first press.

use std::time::Duration;

use tauri::{AppHandle, Emitter};

use crate::overlay::{Overlay, Screen, Spot};
use crate::voice::Target;

const WIDTH: f64 = 560.0;
/// Room for the pill to grow upward with the words. The page is transparent above it,
/// and the window lets clicks through to whatever is underneath.
const HEIGHT: f64 = 180.0;
/// Gap between the pill and the bottom of the work area.
const BOTTOM_MARGIN: f64 = 24.0;
/// How long the outcome stays up before the pill hides.
const SHOWN_AFTER: Duration = Duration::from_millis(1200);

static PILL: Overlay = Overlay::new("dictate", "Zephyr dictation", WIDTH, HEIGHT)
    .click_through()
    .on_hide(clear_page);

/// Shows the pill at the bottom center of the monitor that holds `target`, without
/// activating it. The cursor's monitor, then the primary, stand in when that window can't
/// be placed.
pub fn show(app: &AppHandle, target: Target) {
    PILL.show(app, screen_of(target), Spot::Bottom(BOTTOM_MARGIN));
}

/// Hides the pill after the outcome has been up long enough to read.
pub fn hide_later(app: &AppHandle) {
    PILL.hide_after(app, SHOWN_AFTER);
}

/// Hides the pill immediately. An empty or cancelled hold has nothing to leave on screen.
pub fn hide_now(app: &AppHandle) {
    PILL.hide(app);
}

/// Builds the hidden pill while the shortcut is registered, so its page is listening before
/// the first press sends anything.
pub fn prepare(app: &AppHandle) {
    PILL.prepare(app);
}

/// The page clears itself while hidden, so the next show starts blank.
fn clear_page(app: &AppHandle) {
    let _ = app.emit_to("dictate", "dictate-hidden", ());
}

/// The screen the target app is on. Only Windows can tell from what a [`Target`] holds.
fn screen_of(target: Target) -> Screen {
    #[cfg(windows)]
    {
        Screen::Window(target.window())
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        Screen::Cursor
    }
}
