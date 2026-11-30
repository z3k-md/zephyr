//! Overlays: windows that show over the app in front without taking its focus, then go away
//! by themselves. The volume overlay, the clipboard cycler and the dictation pill are each
//! one.
//!
//! An overlay is a `static` [`Overlay`] that says what it is. Its window is built hidden,
//! ahead of the first show and never on the caller's thread. [`Overlay::show`] puts it on a
//! screen without activating it; [`Overlay::hide`] and [`Overlay::hide_after`] take it away.
//! Tauri's own show would activate the window, so it is shown behind Tauri's back, and has
//! to be hidden the same way: both go through here.
//!
//! An overlay draws its own look on a see-through window. [`is_overlay`] is how the glass
//! every other window is dressed in passes it by.

mod place;

#[cfg(not(windows))]
mod other;
#[cfg(windows)]
mod win32;

#[cfg(not(windows))]
use other as platform;
#[cfg(windows)]
use win32 as platform;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub use place::{Screen, Spot};

use crate::timer::Debounce;

/// The labels of the overlays built so far.
static BUILT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Whether the window with this label is an overlay.
pub fn is_overlay(label: &str) -> bool {
    BUILT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&label)
}

/// Counted as an overlay from before its window exists, so nothing finds the window first.
fn register(label: &'static str) {
    let mut built = BUILT.lock().unwrap_or_else(PoisonError::into_inner);
    if !built.contains(&label) {
        built.push(label);
    }
}

pub struct Overlay {
    label: &'static str,
    title: &'static str,
    /// In logical pixels.
    size: (f64, f64),
    click_through: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    refuses_clicks: bool,
    on_hide: Option<fn(&AppHandle)>,
    timer: Debounce,
    building: AtomicBool,
}

impl Overlay {
    /// An overlay whose window has this label and shows the page `index.html?view=<label>`,
    /// at this size in logical pixels. Its page takes clicks, and a click never activates it.
    pub const fn new(label: &'static str, title: &'static str, width: f64, height: f64) -> Self {
        Self {
            label,
            title,
            size: (width, height),
            click_through: false,
            refuses_clicks: true,
            on_hide: None,
            timer: Debounce::new(),
            building: AtomicBool::new(false),
        }
    }

    /// Clicks fall through to whatever is underneath.
    pub const fn click_through(mut self) -> Self {
        self.click_through = true;
        self
    }

    /// Leaves out the hook that turns a click's activation away, for an overlay nothing
    /// clicks. The window's own style still keeps a click from activating it.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub const fn without_click_hook(mut self) -> Self {
        self.refuses_clicks = false;
        self
    }

    /// Runs `hook` each time the overlay is hidden, just before it goes.
    pub const fn on_hide(mut self, hook: fn(&AppHandle)) -> Self {
        self.on_hide = Some(hook);
        self
    }

    /// Builds the window ahead of the first show, so its page is listening by then. The
    /// build runs on another thread: inside a synchronous command it deadlocks on Windows.
    pub fn prepare(&'static self, app: &AppHandle) {
        if app.get_webview_window(self.label).is_some()
            || self.building.swap(true, Ordering::SeqCst)
        {
            return;
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            // An earlier build may have finished between the caller's look and its claim.
            if app.get_webview_window(self.label).is_none()
                && let Err(err) = self.build(&app)
            {
                log::error!("couldn't make the {} overlay: {err}", self.label);
            }
            self.building.store(false, Ordering::SeqCst);
        });
    }

    /// Shows the overlay at `at` on the screen `on`, on top and without activating it, and
    /// drops any hide that was waiting. Returns whether it is showing: a window that isn't
    /// built yet is not shown, and is built for the next time.
    pub fn show(&'static self, app: &AppHandle, on: Screen, at: Spot) -> bool {
        self.timer.cancel();
        let Some(window) = app.get_webview_window(self.label) else {
            self.prepare(app);
            return false;
        };
        let Some(frame) = place::place(&platform::Desktop(app), on, self.size, at) else {
            return false;
        };
        platform::show(&window, frame)
    }

    /// Hides the overlay once `delay` has passed, unless it is shown, hidden or given
    /// another delay before then.
    pub fn hide_after(&'static self, app: &AppHandle, delay: Duration) {
        let app = app.clone();
        self.timer.schedule(delay, move || self.hide_window(&app));
    }

    /// Hides the overlay now.
    pub fn hide(&'static self, app: &AppHandle) {
        self.timer.cancel();
        self.hide_window(app);
    }

    fn hide_window(&self, app: &AppHandle) {
        let Some(window) = app.get_webview_window(self.label) else {
            return;
        };
        if let Some(hook) = self.on_hide {
            hook(app);
        }
        platform::hide(&window);
    }

    /// Hidden, transparent, on top, and never taking focus.
    fn build(&self, app: &AppHandle) -> Result<(), String> {
        register(self.label);
        let (width, height) = self.size;
        let page = format!("index.html?view={}", self.label);
        let window = WebviewWindowBuilder::new(app, self.label, WebviewUrl::App(page.into()))
            .title(self.title)
            .background_color(crate::window::WINDOW_BACKGROUND)
            .transparent(true)
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focusable(false)
            .focused(false)
            .visible(false)
            .inner_size(width, height)
            .build()
            .map_err(|err| err.to_string())?;
        platform::finish(&window, self);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_an_overlay_once_one_is_built_under_its_label() {
        assert!(!is_overlay("made-up"));
        register("made-up");
        register("made-up");
        assert!(is_overlay("made-up"));
        assert!(!is_overlay("main"));
    }
}
