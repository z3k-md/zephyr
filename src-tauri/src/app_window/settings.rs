//! The Settings and first-run setup windows.

use std::time::Duration;

use tauri::{AppHandle, Emitter};

use super::{AppWindow, Build};

/// Settings is built ahead of time and only ever hidden, so opening it is instant. While it
/// is open the app is in the Dock.
static SETTINGS: AppWindow = AppWindow::new("settings", "Zephyr Settings")
    .closing_hides()
    .in_the_dock()
    .on_the_current_space()
    .without_window_menu()
    .taking_volume_keys();

/// First-run setup: a small fixed window with a few quick steps. Closed with its close
/// button rather than finished, the Dock icon goes with it.
static SETUP: AppWindow = AppWindow::new("onboarding", "Welcome to Zephyr")
    .in_the_dock()
    .on_the_current_space()
    .without_window_menu();

/// What the Settings window is built from, on `section` when one is given.
fn settings_build(section: Option<&str>) -> Build {
    let page = match section {
        Some(section) => format!("index.html?view=settings&section={section}"),
        None => "index.html?view=settings".into(),
    };
    Build::new(page, |builder| {
        let builder = builder
            .inner_size(760.0, 720.0)
            .min_inner_size(560.0, 480.0)
            .center()
            .resizable(true);
        // The page draws its own title strip in the theme, with the sidebar running up to
        // the top: Windows drops the system's title bar (keeping the shadow and rounded
        // corners) and the page adds the window buttons; macOS keeps its traffic lights
        // over the page.
        #[cfg(windows)]
        let builder = builder.decorations(false).shadow(true);
        #[cfg(target_os = "macos")]
        let builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
        builder
    })
}

/// Opens or focuses the settings window, on `section` when one is given.
pub fn open_settings(app: &AppHandle, section: Option<&str>) -> Result<(), String> {
    // A page that is already there goes to the section, or back to the first one. A window
    // built now gets it in its address instead.
    let _ = app.emit("settings-shown", section.unwrap_or_default());
    SETTINGS.open(app, settings_build(section))
}

/// Esc in Settings, or its close button: hides it, ready to show again instantly.
pub fn hide_settings(app: &AppHandle) {
    SETTINGS.hide(app);
}

/// Builds Settings in the background a moment after startup, once the bar is ready, so
/// the gear never waits on a webview being made and its page loading.
pub fn prewarm_settings(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if let Err(err) = SETTINGS.prepare(&app, settings_build(None)) {
            log::error!("couldn't prepare Settings: {err}");
        }
    });
}

/// Opens first-run setup, or brings it forward.
pub fn open_onboarding(app: &AppHandle) -> Result<(), String> {
    SETUP.open(
        app,
        Build::new("index.html?view=onboarding", |builder| {
            builder
                .inner_size(560.0, 520.0)
                .resizable(false)
                .maximizable(false)
                .minimizable(false)
                .center()
        }),
    )
}

/// Setup was finished or skipped: its window closes for good.
pub fn close_onboarding(app: &AppHandle) {
    SETUP.close(app);
}
