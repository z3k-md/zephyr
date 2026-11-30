//! What an app window's lifecycle does to the real windows: Tauri's, with Win32 and AppKit
//! where Tauri stops short.

use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use super::lifecycle::Desktop;
use super::{AppWindow, Build, WINDOWS};
use crate::timer;
use crate::window::{self, unseen};

/// How long a page has to say it has drawn before its window is shown anyway.
const PAINT_FALLBACK: Duration = Duration::from_millis(1500);

/// The app's windows, as Tauri has them.
pub struct Tauri<'a>(pub &'a AppHandle);

impl Tauri<'_> {
    fn window(&self, label: &str) -> Option<tauri::WebviewWindow> {
        self.0.get_webview_window(label)
    }
}

impl Desktop for Tauri<'_> {
    type Plan = Build;
    const DOCK: bool = cfg!(target_os = "macos");

    fn exists(&self, label: &str) -> bool {
        self.window(label).is_some()
    }

    /// See-through over the glass and hidden, then dressed in the saved appearance and
    /// given what its policy asks for.
    fn build(&self, window: &AppWindow, generation: u64, plan: Build) -> Result<(), String> {
        let app = self.0;
        let label = window.label.as_ref();
        let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(plan.page.into()))
            .title(window.title)
            .background_color(window::WINDOW_BACKGROUND)
            .transparent(true)
            .effects(window::glass())
            .visible(false)
            .focused(!window.policy.quiet);
        let built = (plan.shape)(builder)
            .build()
            .map_err(|err| err.to_string())?;
        window::dress(&built);
        if !window.policy.window_menu {
            no_window_menu(app, &built);
        }
        if window.policy.volume_keys {
            take_volume_keys(&built);
        }
        if window.policy.current_space {
            open_on_active_space(app, &built);
        }
        let (handle, label) = (app.clone(), label.to_string());
        built.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                if WINDOWS.close_requested(&Tauri(&handle), &label) {
                    api.prevent_close();
                }
            }
            WindowEvent::Destroyed => WINDOWS.gone(&label, generation),
            _ => {}
        });
        if let Some(then) = plan.then {
            then(&built);
        }
        Ok(())
    }

    fn await_paint(&self, label: &str, generation: u64) {
        let Some(window) = self.window(label) else {
            return;
        };
        unseen::draw(self.0, &window);
        let (app, label) = (self.0.clone(), label.to_string());
        timer::after(PAINT_FALLBACK, move || {
            WINDOWS.fallback(&Tauri(&app), &label, generation);
        });
    }

    fn finish_unseen(&self, label: &str) -> bool {
        self.window(label)
            .is_some_and(|window| unseen::finish(self.0, &window))
    }

    fn put_away(&self, label: &str) {
        if let Some(window) = self.window(label) {
            unseen::put_away(self.0, &window);
        }
    }

    fn visible(&self, label: &str) -> Option<bool> {
        self.window(label)?.is_visible().ok()
    }

    fn show(&self, label: &str) {
        if let Some(window) = self.window(label) {
            let _ = window.show();
        }
    }

    fn unminimize(&self, label: &str) {
        if let Some(window) = self.window(label) {
            let _ = window.unminimize();
        }
    }

    fn focus(&self, label: &str) {
        if let Some(window) = self.window(label) {
            window::focus_window(self.0, window);
        }
    }

    fn hide(&self, label: &str) {
        if let Some(window) = self.window(label) {
            let _ = window.hide();
        }
    }

    fn destroy(&self, label: &str) {
        if let Some(window) = self.window(label) {
            let _ = window.destroy();
        }
    }

    fn dock(&self, regular: bool) {
        #[cfg(target_os = "macos")]
        {
            let _ = self.0.set_activation_policy(if regular {
                tauri::ActivationPolicy::Regular
            } else {
                tauri::ActivationPolicy::Accessory
            });
        }
        #[cfg(not(target_os = "macos"))]
        let _ = regular;
    }
}

/// Whether a window can't be built from the calling thread. On Windows, building a webview
/// on the UI thread from inside one of WebView2's own callbacks (a synchronous command)
/// deadlocks: it needs the message loop that the callback is holding up. So nothing is
/// built on that thread.
#[cfg(windows)]
pub fn must_leave_this_thread(app: &AppHandle) -> bool {
    use std::sync::OnceLock;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    static UI_THREAD: OnceLock<u32> = OnceLock::new();
    let ui_thread = UI_THREAD.get().copied().or_else(|| {
        // Every window belongs to the UI thread, so any of them tells which it is.
        let hwnd = app
            .webview_windows()
            .into_values()
            .find_map(|window| window.hwnd().ok())?;
        // SAFETY: reads the thread of a window handle; a stale one gives 0.
        let thread = unsafe { GetWindowThreadProcessId(hwnd, None) };
        (thread != 0).then(|| *UI_THREAD.get_or_init(|| thread))
    });
    // SAFETY: reads the calling thread's id.
    let here = unsafe { GetCurrentThreadId() };
    // With no window to ask, building elsewhere is the safe guess.
    ui_thread.is_none_or(|ui_thread| ui_thread == here)
}

#[cfg(not(windows))]
pub fn must_leave_this_thread(_app: &AppHandle) -> bool {
    false
}

/// macOS: WebKit doesn't lay out or paint a page that has never been on screen, so the first
/// open of a window built ahead of time still paid for it. Once its page has loaded, the
/// window gets one invisible frame on screen.
pub fn paint_ahead(app: &AppHandle, label: &str) {
    #[cfg(target_os = "macos")]
    {
        let (app, label) = (app.clone(), label.to_string());
        timer::after(Duration::from_millis(1500), move || {
            paint_offscreen(&app, &label);
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, label);
}

/// Puts a hidden window on screen fully transparent, behind everything and without focus,
/// long enough for WebKit to paint it, then takes it off again. A window asked for by then
/// is left where it is.
#[cfg(target_os = "macos")]
fn paint_offscreen(app: &AppHandle, label: &str) {
    use objc2_app_kit::NSWindow;
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    if WINDOWS.wanted(label) {
        return;
    }
    let Ok(pointer) = window.ns_window() else {
        return;
    };
    let pointer = pointer as usize;
    let _ = app.run_on_main_thread(move || {
        // SAFETY: the window's NSWindow, alive while its WebviewWindow is, on the main thread.
        let ns_window = unsafe { &*(pointer as *const NSWindow) };
        ns_window.setAlphaValue(0.0);
        ns_window.orderBack(None);
    });
    let (app, label) = (app.clone(), label.to_string());
    timer::after(Duration::from_millis(400), move || {
        let _ = app.run_on_main_thread(move || {
            // SAFETY: as above.
            let ns_window = unsafe { &*(pointer as *const NSWindow) };
            if !WINDOWS.wanted(&label) {
                ns_window.orderOut(None);
            }
            ns_window.setAlphaValue(1.0);
        });
    });
}

/// macOS: the window opens on whichever Space is current, rather than pulling the user back
/// to the one it was built on, which is what happened when the app became active.
fn open_on_active_space(app: &AppHandle, window: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
        let Ok(pointer) = window.ns_window() else {
            return;
        };
        let pointer = pointer as usize;
        let _ = app.run_on_main_thread(move || {
            // SAFETY: the window's live NSWindow, used on the main thread.
            let ns_window = unsafe { &*(pointer as *const NSWindow) };
            ns_window.setCollectionBehavior(
                NSWindowCollectionBehavior::MoveToActiveSpace
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, window);
}

/// Windows: the window takes the volume keys' commands itself (see `volume_keys::guard`).
fn take_volume_keys(window: &tauri::WebviewWindow) {
    #[cfg(windows)]
    crate::volume_keys::guard(window);
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(windows)]
static MENU_APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

/// Windows: the window drops its window menu. Alt+Space opened it over a shortcut being
/// recorded, and Alt alone moved focus to it.
#[cfg(windows)]
fn no_window_menu(app: &AppHandle, window: &tauri::WebviewWindow) {
    use tauri::Emitter;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{SC_KEYMENU, WM_SYSCOMMAND};

    unsafe extern "system" fn proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if message == WM_SYSCOMMAND && (wparam.0 & 0xFFF0) as u32 == SC_KEYMENU {
            // The page never sees Alt+Space (the webview hands it to the window menu), so
            // while a shortcut is being recorded it's passed on to the page from here.
            if lparam.0 == 0x20
                && crate::shortcut::recording()
                && let Some(app) = MENU_APP.get()
            {
                use windows::Win32::UI::Input::KeyboardAndMouse::{
                    GetKeyState, VK_CONTROL, VK_LWIN, VK_RWIN, VK_SHIFT,
                };
                // SAFETY: plain key state reads.
                let down = |key: u16| unsafe { GetKeyState(i32::from(key)) } < 0;
                let _ = app.emit(
                    "alt-space",
                    serde_json::json!({
                        "ctrl": down(VK_CONTROL.0),
                        "shift": down(VK_SHIFT.0),
                        "meta": down(VK_LWIN.0) || down(VK_RWIN.0),
                    }),
                );
            }
            return LRESULT(0);
        }
        // SAFETY: the default handling for every other message.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    let _ = MENU_APP.set(app.clone());
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let hwnd = hwnd.0 as isize;
    // A window is subclassed on the thread that owns it.
    let _ = app.run_on_main_thread(move || {
        // SAFETY: a live window handle and a subclass procedure that lives as long as the app.
        unsafe {
            let _ = SetWindowSubclass(HWND(hwnd as *mut _), Some(proc), 1, 0);
        }
    });
}

#[cfg(not(windows))]
fn no_window_menu(_app: &AppHandle, _window: &tauri::WebviewWindow) {}
