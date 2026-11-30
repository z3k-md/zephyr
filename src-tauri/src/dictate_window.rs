//! The dictation pill. It shows the transcript of a hold that types into whatever app
//! has focus, so it never takes that focus itself. Hidden until the first press.

use std::time::Duration;

use tauri::{AppHandle, Emitter};

use crate::overlay::{Overlay, Screen, Spot};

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

/// The app the dictation was aimed at. A missing id matches nothing, so the text is copied
/// instead of pasted into whatever happens to be in front.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    #[cfg(windows)]
    hwnd: isize,
    #[cfg(target_os = "macos")]
    pid: i32,
}

impl Anchor {
    pub fn none() -> Self {
        #[cfg(windows)]
        {
            Self { hwnd: 0 }
        }
        #[cfg(target_os = "macos")]
        {
            Self { pid: 0 }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Self
        }
    }

    pub fn current() -> Self {
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
            // SAFETY: a snapshot of the foreground window. An empty handle is "no target".
            let hwnd = unsafe { GetForegroundWindow() };
            Self {
                hwnd: if hwnd.0.is_null() { 0 } else { hwnd.0 as isize },
            }
        }
        #[cfg(target_os = "macos")]
        {
            Self {
                pid: crate::clipboard::frontmost_pid().unwrap_or(0),
            }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Self
        }
    }

    pub fn same_as(&self, other: &Self) -> bool {
        #[cfg(windows)]
        {
            self.hwnd != 0 && self.hwnd == other.hwnd
        }
        #[cfg(target_os = "macos")]
        {
            self.pid != 0 && self.pid == other.pid
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = other;
            false
        }
    }
}

/// Shows the pill at the bottom center of the monitor that holds `anchor`, without
/// activating it. The cursor's monitor, then the primary, stand in when that window can't
/// be placed.
pub fn show(app: &AppHandle, anchor: Anchor) {
    PILL.show(app, screen_of(anchor), Spot::Bottom(BOTTOM_MARGIN));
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

/// The screen the target app is on. Only Windows can tell from what an [`Anchor`] holds.
fn screen_of(anchor: Anchor) -> Screen {
    #[cfg(windows)]
    {
        Screen::Window(anchor.hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = anchor;
        Screen::Cursor
    }
}
