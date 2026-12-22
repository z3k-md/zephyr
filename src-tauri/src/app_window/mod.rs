//! App windows: the windows a person works in. Settings, first-run setup and each open note
//! are one.
//!
//! An app window is an [`AppWindow`] that says what it is: its label, and how it behaves
//! (what its close button does, whether it comes up quietly, whether it puts the app in the
//! Dock). [`AppWindow::open`] does the rest. The window is built hidden, from whichever
//! thread asks, in the saved appearance. It shows once its page says it has drawn, or after
//! a moment if it never does, so it never appears blank. Opened again, it comes forward.
//! After every show and hide, the macOS Dock icon follows what is open.
//!
//! A page reports its first paint through [`page_ready`].
//!
//! What happens when is decided in `lifecycle`, which its tests run against a made-up
//! desktop. What that does to the real windows is in `native`.

mod lifecycle;
mod native;
mod settings;

use std::borrow::Cow;

use tauri::{AppHandle, WebviewWindowBuilder};

use lifecycle::{Desktop, Lifecycle};
use native::Tauri;
pub use settings::{
    close_onboarding, hide_settings, open_onboarding, open_settings, prewarm_settings,
};

static WINDOWS: Lifecycle = Lifecycle::new();

/// What the close button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closing {
    Destroys,
    Hides,
    Asks,
}

#[derive(Debug, Clone, Copy)]
struct Policy {
    closing: Closing,
    quiet: bool,
    dock: bool,
    current_space: bool,
    window_menu: bool,
    volume_keys: bool,
}

/// One of the app's windows: its label, and how it behaves. Its close button closes it for
/// good unless it says otherwise, and it takes the keyboard when it comes up.
#[derive(Debug, Clone)]
pub struct AppWindow {
    label: Cow<'static, str>,
    title: &'static str,
    policy: Policy,
}

impl AppWindow {
    pub const fn new(label: &'static str, title: &'static str) -> Self {
        Self {
            label: Cow::Borrowed(label),
            title,
            policy: Policy {
                closing: Closing::Destroys,
                quiet: false,
                dock: false,
                current_space: false,
                window_menu: true,
                volume_keys: false,
            },
        }
    }

    /// The same kind of window under another label, for a kind there are many of.
    pub fn labelled(&self, label: impl Into<String>) -> Self {
        Self {
            label: Cow::Owned(label.into()),
            ..self.clone()
        }
    }

    /// Comes up without taking the keyboard from what the person is doing.
    pub const fn quietly(mut self) -> Self {
        self.policy.quiet = true;
        self
    }

    /// The close button hides the window, so the next open is instant.
    pub const fn closing_hides(mut self) -> Self {
        self.policy.closing = Closing::Hides;
        self
    }

    /// The close button closes nothing: the window stays until [`AppWindow::close`]. For a
    /// window whose page has something to save first; its owner listens for the request.
    pub const fn closing_asks(mut self) -> Self {
        self.policy.closing = Closing::Asks;
        self
    }

    /// macOS: while the window is open the app acts like a regular one, with a Dock icon and
    /// a place in ⌘Tab, so other windows can come in front and switching back is easy. With
    /// none open it goes back to living in the menu bar.
    pub const fn in_the_dock(mut self) -> Self {
        self.policy.dock = true;
        self
    }

    /// macOS: opens on whichever Space is current (a second desktop, a full-screen app's
    /// Space) rather than pulling the user back to the one it was built on.
    pub const fn on_the_current_space(mut self) -> Self {
        self.policy.current_space = true;
        self
    }

    /// Windows: drops the window menu, which Alt+Space opened over a shortcut being
    /// recorded (and Alt alone moved focus to it).
    pub const fn without_window_menu(mut self) -> Self {
        self.policy.window_menu = false;
        self
    }

    /// Windows: with this window in front, the volume keys go to Zephyr's volume overlay
    /// rather than the system's flyout.
    pub const fn taking_volume_keys(mut self) -> Self {
        self.policy.volume_keys = true;
        self
    }

    /// Opens the window: brings it forward when it is there, and otherwise builds it from
    /// `build` and shows it once its page has drawn. Safe from any thread. From one that
    /// can't build a window the build goes on without the caller, and its failure is logged
    /// rather than returned.
    pub fn open(&self, app: &AppHandle, build: Build) -> Result<(), String> {
        start(app, self, true, build)
    }

    /// Builds the window ahead of time and leaves it hidden, so the first open is instant.
    pub fn prepare(&self, app: &AppHandle, build: Build) -> Result<(), String> {
        start(app, self, false, build)
    }

    /// Brings the window forward if it is open. False when it isn't.
    pub fn show(&self, app: &AppHandle) -> bool {
        WINDOWS.show(&Tauri(app), self)
    }

    /// Hides the window, keeping it built.
    pub fn hide(&self, app: &AppHandle) {
        WINDOWS.hide(&Tauri(app), &self.label);
    }

    /// Closes the window for good.
    pub fn close(&self, app: &AppHandle) {
        WINDOWS.close(&Tauri(app), &self.label);
    }
}

/// Tauri's builder for a window of this app.
pub type Builder<'a> = WebviewWindowBuilder<'a, tauri::Wry, AppHandle>;

/// What runs on a window that was just built.
type Then = Box<dyn FnOnce(&tauri::WebviewWindow) + Send>;

/// What a window is built from, the first time it opens.
pub struct Build {
    page: String,
    shape: Box<dyn for<'a> FnOnce(Builder<'a>) -> Builder<'a> + Send>,
    then: Option<Then>,
}

impl Build {
    /// A window on `page`. `shape` gives it its size and whatever else is its own; its
    /// title, the glass, and staying hidden until its page has drawn are already seen to.
    pub fn new(
        page: impl Into<String>,
        shape: impl for<'a> FnOnce(Builder<'a>) -> Builder<'a> + Send + 'static,
    ) -> Self {
        Self {
            page: page.into(),
            shape: Box::new(shape),
            then: None,
        }
    }

    /// Runs `then` on the new window while it is still hidden: the time to put it
    /// somewhere, or to start listening to it.
    pub fn then(mut self, then: impl FnOnce(&tauri::WebviewWindow) + Send + 'static) -> Self {
        self.then = Some(Box::new(then));
        self
    }
}

/// A page has drawn its first frame and its window can be shown.
pub fn page_ready(app: &AppHandle, label: &str) {
    WINDOWS.page_ready(&Tauri(app), label);
}

fn start(app: &AppHandle, window: &AppWindow, wanted: bool, build: Build) -> Result<(), String> {
    let desk = Tauri(app);
    if desk.exists(&window.label) || !native::must_leave_this_thread(app) {
        return open_here(app, window, wanted, build);
    }
    let (app, window) = (app.clone(), window.clone());
    tauri::async_runtime::spawn(async move {
        if let Err(err) = open_here(&app, &window, wanted, build) {
            log::error!("couldn't open {}: {err}", window.label);
        }
    });
    Ok(())
}

fn open_here(
    app: &AppHandle,
    window: &AppWindow,
    wanted: bool,
    build: Build,
) -> Result<(), String> {
    WINDOWS.open(&Tauri(app), window, wanted, build)?;
    if !wanted {
        native::paint_ahead(app, &window.label);
    }
    Ok(())
}
