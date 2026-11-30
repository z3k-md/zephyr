use std::time::Duration;

use crate::app_window::{AppWindow, Build};

use tauri::{AppHandle, Emitter, Manager};

/// The bar's own, for the callers that reach it as one of the app's windows.
pub use crate::bar::{
    begin_drag_out, dismiss as dismiss_bar, end_drag_out, hide as hide_bar, summon as show_bar,
};

/// Settings and notes are see-through over a blurred, darkened copy of what is behind them;
/// the page adds the purple tint. Until the page paints the window stays hidden.
pub(crate) const WINDOW_BACKGROUND: tauri::window::Color = tauri::window::Color(0, 0, 0, 0);

pub(crate) fn glass() -> tauri::utils::config::WindowEffectsConfig {
    glass_for(None, false)
}

/// The glass for a frameless window with rounded corners (the update card; Windows gives
/// it Acrylic through `make_bar_glass`).
#[cfg(target_os = "macos")]
pub(crate) fn rounded_glass(radius: f64) -> tauri::utils::config::WindowEffectsConfig {
    glass_for(Some(radius), false)
}

/// The native glass under a window, the same for every theme: macOS's sidebar material (the
/// System Settings sidebar, which follows the window's appearance) and Acrylic on Windows,
/// graphite-tinted, or pale in light mode. Themes only tint it in the page.
fn glass_for(radius: Option<f64>, light: bool) -> tauri::utils::config::WindowEffectsConfig {
    use tauri::window::{Color, Effect, EffectState, EffectsBuilder};
    let mut effects = EffectsBuilder::new()
        .effect(Effect::Sidebar)
        .effect(Effect::Acrylic)
        .state(EffectState::Active)
        .color(if light {
            Color(243, 243, 243, 150)
        } else {
            Color(43, 43, 48, 150)
        });
    if let Some(radius) = radius {
        effects = effects.radius(radius);
    }
    effects.build()
}

/// Windows with no glass to dress, besides the overlays: the snap grid and the color picker.
const PLAIN_WINDOWS: &[&str] = &["grid", "picker"];

/// The saved style and mode; the defaults until the state is loaded.
fn appearance(app: &AppHandle) -> (String, String) {
    app.try_state::<crate::state::AppState>()
        .and_then(|state| state.snapshot().ok())
        .map(|snapshot| (snapshot.style.clone(), snapshot.mode.clone()))
        .unwrap_or_else(|| {
            (
                crate::state::STYLES[0].into(),
                crate::state::MODES[0].into(),
            )
        })
}

/// The bar's vibrancy corner, matching the page's for each style.
#[cfg(target_os = "macos")]
fn bar_radius(style: &str) -> f64 {
    match style {
        "windows" => 8.0,
        "mac" => 22.0,
        _ => 16.0,
    }
}

/// Puts every window in the saved mode (dark, light or the system's), and the bar's glass in
/// the saved style.
pub fn apply_appearance(app: &AppHandle) {
    let (style, mode) = appearance(app);
    for (label, window) in app.webview_windows() {
        if !PLAIN_WINDOWS.contains(&label.as_str()) && !crate::overlay::is_overlay(&label) {
            dress_as(&window, &style, &mode);
        }
    }
}

/// Puts a window that was just built in the saved mode. On Windows it also keeps the Acrylic
/// tinted like the system while the mode follows it.
pub(crate) fn dress(window: &tauri::WebviewWindow) {
    let (style, mode) = appearance(window.app_handle());
    dress_as(window, &style, &mode);
    #[cfg(windows)]
    {
        let watched = window.clone();
        window.on_window_event(move |event| {
            if let tauri::WindowEvent::ThemeChanged(theme) = event
                && appearance(watched.app_handle()).1 == "system"
            {
                let light = *theme == tauri::Theme::Light;
                let _ = watched.set_effects(glass_for(None, light));
            }
        });
    }
}

fn dress_as(window: &tauri::WebviewWindow, style: &str, mode: &str) {
    let theme = match mode {
        "light" => Some(tauri::Theme::Light),
        "system" => None,
        _ => Some(tauri::Theme::Dark),
    };
    #[cfg(target_os = "macos")]
    let radius = (window.label() == "main").then(|| bar_radius(style));
    #[cfg(not(target_os = "macos"))]
    let _ = style;
    let target = window.clone();
    // On the main thread `set_theme` takes effect at once, so `theme()` then reads the system's.
    let result = window.run_on_main_thread(move || {
        if let Err(err) = target.set_theme(theme) {
            log::debug!("couldn't set {}'s appearance: {err}", target.label());
        }
        #[cfg(windows)]
        {
            let light = theme.or_else(|| target.theme().ok()) == Some(tauri::Theme::Light);
            let _ = target.set_effects(glass_for(None, light));
        }
        #[cfg(target_os = "macos")]
        if let Some(radius) = radius {
            let _ = target.set_effects(glass_for(Some(radius), false));
        }
    });
    if let Err(err) = result {
        log::debug!("couldn't set a window's appearance: {err}");
    }
}

/// The bar's effect in tauri.conf.json is macOS's sidebar material, which Windows ignores,
/// leaving the tint over the bare desktop. Windows gets Acrylic instead, tinted for the mode,
/// with the system's rounded corners clipping it (Windows rounds at 8px, so the page
/// matches that radius there).
#[cfg(windows)]
pub fn make_bar_glass(window: &tauri::WebviewWindow) -> Result<(), String> {
    use windows::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };

    dress(window);
    let hwnd = window.hwnd().map_err(|err| err.to_string())?;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &DWMWCP_ROUND as *const _ as *const _,
            std::mem::size_of_val(&DWMWCP_ROUND) as u32,
        )
        .map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// Called by a page after its first paint.
pub fn page_ready(app: &AppHandle, label: &str) {
    if label == crate::bar::LABEL {
        crate::bar::page_painted(app);
    } else {
        crate::app_window::page_ready(app, label);
    }
}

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

/// Brings one of the app's windows to the front and gives it the keyboard. Callers may be on
/// an async command's worker thread; the Win32 foreground dance attaches the calling thread's
/// input queue, so it runs on the UI thread.
pub(crate) fn focus_window(app: &AppHandle, window: tauri::WebviewWindow) {
    let result = app.run_on_main_thread(move || {
        force_foreground(&window);
        let _ = window.set_focus();
    });
    if let Err(err) = result {
        log::error!("couldn't focus settings: {err}");
    }
}

/// Brings a window to the front on Windows, where the system otherwise refuses to hand the
/// foreground to an app that isn't in it. Nothing more is needed elsewhere.
pub(crate) fn force_foreground(window: &tauri::WebviewWindow) {
    #[cfg(windows)]
    {
        if let Err(err) = focus_windows(window) {
            log::debug!("foreground focus fell back to tauri: {err}");
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
    }
}

#[cfg(windows)]
fn focus_windows(window: &tauri::WebviewWindow) -> Result<(), String> {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, keybd_event};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    let hwnd = window.hwnd().map_err(|err| err.to_string())?;
    unsafe {
        // Windows ignores SetForegroundWindow unless this thread is attached to the
        // current foreground thread. The empty key event is the documented fallback
        // when the OS still refuses the focus change.
        keybd_event(0, 0, KEYEVENTF_KEYUP, 0);
        let foreground = GetForegroundWindow();
        let foreground_thread = GetWindowThreadProcessId(foreground, None);
        let current_thread = GetCurrentThreadId();
        let attached = foreground_thread != 0
            && foreground_thread != current_thread
            && AttachThreadInput(current_thread, foreground_thread, true).as_bool();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(current_thread, foreground_thread, false);
        }
    }
    Ok(())
}

/// macOS: WebKit neither paints a page nor runs its animation frames while the window has
/// never been on screen, so a window built hidden showed up blank and then flickered as it
/// drew, and its page couldn't report that it had drawn. Until it has, the window sits on
/// screen fully transparent, behind everything, letting clicks through.
///
/// Windows: a WebView2 window's first show put up a stale frame and faded in from it, so
/// there the window is shown cloaked (DWM composes it but never puts it on screen) and
/// without focus until its page has drawn.
pub(crate) mod unseen {
    use std::collections::HashSet;
    use std::sync::Mutex;

    use tauri::AppHandle;

    static DRAWING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

    /// Puts `window` on screen, unseen, so its page draws.
    pub fn draw(app: &AppHandle, window: &tauri::WebviewWindow) {
        if !cfg!(any(target_os = "macos", windows)) {
            return;
        }
        if let Ok(mut set) = DRAWING.lock() {
            set.get_or_insert_with(HashSet::new)
                .insert(window.label().to_string());
        }
        set_unseen(app, window, true);
    }

    /// Makes the window seeable again (still where it is); true if it was being drawn unseen.
    pub fn finish(app: &AppHandle, window: &tauri::WebviewWindow) -> bool {
        let was = stop(window);
        if was {
            set_unseen(app, window, false);
        }
        was
    }

    /// Takes a window drawn unseen back off screen, then makes it seeable for next time; true
    /// if it was being drawn unseen.
    pub fn put_away(app: &AppHandle, window: &tauri::WebviewWindow) -> bool {
        let was = stop(window);
        #[cfg(target_os = "macos")]
        if was {
            use objc2_app_kit::NSWindow;
            let Ok(pointer) = window.ns_window() else {
                return was;
            };
            let pointer = pointer as usize;
            let _ = app.run_on_main_thread(move || {
                // SAFETY: the window's live NSWindow, used on the main thread. Off screen
                // first, so it never shows for a frame on the way.
                let ns_window = unsafe { &*(pointer as *const NSWindow) };
                ns_window.orderOut(None);
                ns_window.setAlphaValue(1.0);
                ns_window.setIgnoresMouseEvents(false);
            });
        }
        #[cfg(windows)]
        if was {
            use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
            let Ok(hwnd) = window.hwnd() else {
                return was;
            };
            let hwnd = hwnd.0 as isize;
            let _ = app.run_on_main_thread(move || {
                let hwnd = windows::Win32::Foundation::HWND(hwnd as *mut _);
                // SAFETY: the window's live handle, on the thread that owns it. Hidden
                // first, so it never shows for a frame on the way.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                cloak(hwnd, false);
            });
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = app;
        was
    }

    fn stop(window: &tauri::WebviewWindow) -> bool {
        DRAWING
            .lock()
            .is_ok_and(|mut set| set.as_mut().is_some_and(|set| set.remove(window.label())))
    }

    fn set_unseen(app: &AppHandle, window: &tauri::WebviewWindow, unseen: bool) {
        #[cfg(target_os = "macos")]
        {
            use objc2_app_kit::NSWindow;
            let Ok(pointer) = window.ns_window() else {
                return;
            };
            let pointer = pointer as usize;
            let _ = app.run_on_main_thread(move || {
                // SAFETY: the window's live NSWindow, used on the main thread.
                let ns_window = unsafe { &*(pointer as *const NSWindow) };
                ns_window.setIgnoresMouseEvents(unseen);
                ns_window.setAlphaValue(if unseen { 0.0 } else { 1.0 });
                if unseen {
                    ns_window.orderBack(None);
                }
            });
        }
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindow};
            let Ok(hwnd) = window.hwnd() else {
                return;
            };
            let hwnd = hwnd.0 as isize;
            let _ = app.run_on_main_thread(move || {
                let hwnd = windows::Win32::Foundation::HWND(hwnd as *mut _);
                cloak(hwnd, unseen);
                if unseen {
                    // Shown behind Tauri's back, so it still counts the window hidden and its
                    // own show later goes through. SAFETY: live handle, owning thread.
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    }
                }
            });
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = (app, window, unseen);
    }

    #[cfg(windows)]
    fn cloak(hwnd: windows::Win32::Foundation::HWND, on: bool) {
        use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
        use windows::core::BOOL;
        let value = BOOL::from(on);
        // SAFETY: a live window handle and a BOOL-sized attribute.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CLOAK,
                &value as *const _ as *const _,
                std::mem::size_of::<BOOL>() as u32,
            );
        }
    }
}
