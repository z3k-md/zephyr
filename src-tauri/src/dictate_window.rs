//! The dictation pill. It shows the transcript of a hold that types into whatever app
//! has focus, so it never takes that focus itself. Hidden until the first press.

use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::timer::Debounce;

const WIDTH: f64 = 560.0;
/// Room for the pill to grow upward with the words. The page is transparent above it,
/// and the window lets clicks through to whatever is underneath.
const HEIGHT: f64 = 180.0;
/// Gap between the pill and the bottom of the work area.
const BOTTOM_MARGIN: f64 = 24.0;
/// How long the outcome stays up before the pill hides.
const SHOWN_AFTER: Duration = Duration::from_millis(1200);

static HIDE: Debounce = Debounce::new();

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

/// Shows the pill on the monitor that holds `anchor`, without activating it.
pub fn show(app: &AppHandle, anchor: Anchor) {
    HIDE.cancel();
    if let Err(err) = present(app, anchor) {
        log::error!("couldn't show dictation: {err}");
    }
}

/// Hides the pill after the outcome has been up long enough to read.
pub fn hide_later(app: &AppHandle) {
    let app = app.clone();
    HIDE.schedule(SHOWN_AFTER, move || {
        if let Some(overlay) = app.get_webview_window("dictate") {
            hide(&overlay);
        }
    });
}

/// Hides the pill immediately. An empty or cancelled hold has nothing to leave on screen.
pub fn hide_now(app: &AppHandle) {
    HIDE.cancel();
    if let Some(overlay) = app.get_webview_window("dictate") {
        hide(&overlay);
    }
}

/// Builds the hidden pill while the shortcut is registered, so its page is listening before
/// the first press sends anything. Deferred to the event loop: building a window inside a
/// synchronous command deadlocks on Windows.
pub fn prepare(app: &AppHandle) {
    if app.get_webview_window("dictate").is_some() {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(err) = ensure(&handle) {
            log::error!("couldn't prepare dictation: {err}");
        }
    });
}

fn present(app: &AppHandle, anchor: Anchor) -> Result<(), String> {
    let overlay = ensure(app)?;
    place(app, &overlay, anchor);
    #[cfg(target_os = "macos")]
    order_front(app, &overlay);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = overlay.show();
    }
    Ok(())
}

/// Tauri's show makes the window key, which activates Zephyr and takes the target app out
/// of front. Ordering it front regardless shows it and leaves the app in front alone.
#[cfg(target_os = "macos")]
fn order_front(app: &AppHandle, overlay: &tauri::WebviewWindow) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
    let Ok(pointer) = overlay.ns_window() else {
        return;
    };
    let pointer = pointer as usize;
    let _ = app.run_on_main_thread(move || {
        // SAFETY: the pill's live NSWindow, used on the main thread.
        let ns_window = unsafe { &*(pointer as *const NSWindow) };
        ns_window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        ns_window.setHidesOnDeactivate(false);
        ns_window.orderFrontRegardless();
    });
}

fn ensure(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    Ok(match app.get_webview_window("dictate") {
        Some(overlay) => overlay,
        None => {
            let overlay = WebviewWindowBuilder::new(
                app,
                "dictate",
                WebviewUrl::App("index.html?view=dictate".into()),
            )
            .title("Zephyr dictation")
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
            .inner_size(WIDTH, HEIGHT)
            .build()
            .map_err(|err| err.to_string())?;
            #[cfg(not(windows))]
            if let Err(err) = overlay.set_ignore_cursor_events(true) {
                log::error!("dictation pill would catch clicks: {err}");
            }
            #[cfg(windows)]
            if let Ok(hwnd) = overlay.hwnd() {
                crate::overlay::popup(windows::Win32::Foundation::HWND(hwnd.0));
                crate::overlay::click_through(windows::Win32::Foundation::HWND(hwnd.0));
                crate::overlay::stay_inactive(&overlay);
                // Dropping the frame grows the client area, but the page keeps the old size
                // until Tauri sees a resize; so resize through Tauri, there and back.
                let _ = overlay.set_size(tauri::LogicalSize::new(WIDTH, HEIGHT + 1.0));
                let _ = overlay.set_size(tauri::LogicalSize::new(WIDTH, HEIGHT));
            }
            overlay
        }
    })
}

fn hide(overlay: &tauri::WebviewWindow) {
    use tauri::Emitter;
    // The page clears itself while hidden, so the next show starts blank.
    let _ = overlay
        .app_handle()
        .emit_to("dictate", "dictate-hidden", ());
    #[cfg(windows)]
    if let Ok(hwnd) = overlay.hwnd() {
        use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
        // SAFETY: the pill's own window handle; a stale one only makes the call fail.
        // Shown through Windows, so Tauri still thinks it is hidden and its hide does nothing.
        unsafe {
            let _ = ShowWindow(windows::Win32::Foundation::HWND(hwnd.0), SW_HIDE);
        }
        return;
    }
    // Shown with `orderFrontRegardless`, so Tauri still thinks it is hidden here too.
    #[cfg(target_os = "macos")]
    if let Ok(pointer) = overlay.ns_window() {
        use objc2_app_kit::NSWindow;
        let pointer = pointer as usize;
        let _ = overlay.run_on_main_thread(move || {
            // SAFETY: the pill's live NSWindow, used on the main thread.
            let ns_window = unsafe { &*(pointer as *const NSWindow) };
            ns_window.orderOut(None);
        });
        return;
    }
    let _ = overlay.hide();
}

/// Bottom-center of the work area of the monitor containing the target, about 24 px up.
/// The cursor's monitor, then the primary, stand in when that window can't be placed.
fn place(app: &AppHandle, overlay: &tauri::WebviewWindow, anchor: Anchor) {
    #[cfg(windows)]
    {
        place_windows(app, overlay, anchor.hwnd);
    }
    #[cfg(not(windows))]
    {
        let _ = anchor;
        place_with_tauri(app, overlay);
    }
}

#[cfg(windows)]
fn place_windows(app: &AppHandle, overlay: &tauri::WebviewWindow, hwnd: isize) {
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        MONITOR_DEFAULTTONEAREST, MonitorFromPoint, MonitorFromWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetWindowPos,
    };

    let from_target = (hwnd != 0).then(|| {
        // SAFETY: `hwnd` was captured from the foreground window. A stale one makes the
        // monitor lookup fail, and the cursor's monitor is used instead.
        work_area(unsafe { MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST) })
    });
    let area = from_target
        .flatten()
        .or_else(|| {
            let mut point = POINT::default();
            // SAFETY: `point` is a POINT to fill.
            unsafe { GetCursorPos(&mut point) }.ok()?;
            // SAFETY: `point` was just filled in.
            work_area(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) })
        })
        .or_else(|| {
            let monitor = app.primary_monitor().ok().flatten()?;
            let area = monitor.work_area();
            Some((
                area.position.x,
                area.position.y,
                area.size.width as i32,
                area.size.height as i32,
            ))
        });
    let Some((left, top, across, down)) = area else {
        return;
    };
    let scale = scale_at(app, left, top, across, down);
    let (width, height) = ((WIDTH * scale) as i32, (HEIGHT * scale) as i32);
    let x = left + (across - width) / 2;
    let y = top + down - height - (BOTTOM_MARGIN * scale) as i32;
    let Ok(hwnd) = overlay.hwnd() else {
        return;
    };
    // SAFETY: the pill's own window handle. Moved and sized first, then shown, so a resize
    // never shows half drawn. NOACTIVATE leaves the target app in front.
    unsafe {
        let _ = SetWindowPos(
            HWND(hwnd.0),
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE,
        );
        let _ = SetWindowPos(
            HWND(hwnd.0),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

#[cfg(windows)]
fn work_area(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a MONITORINFO with cbSize set, as the call requires.
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then(|| {
            let work = info.rcWork;
            (
                work.left,
                work.top,
                work.right - work.left,
                work.bottom - work.top,
            )
        })
}

#[cfg(not(windows))]
fn place_with_tauri(app: &AppHandle, overlay: &tauri::WebviewWindow) {
    let cursor = app.cursor_position().ok();
    let monitor = cursor
        .and_then(|point| app.monitor_from_point(point.x, point.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let width = WIDTH * scale;
    let height = HEIGHT * scale;
    let x = area.position.x as f64 + (area.size.width as f64 - width) / 2.0;
    let y = area.position.y as f64 + area.size.height as f64 - height - BOTTOM_MARGIN * scale;
    let _ = overlay.set_position(tauri::PhysicalPosition::new(
        x.round() as i32,
        y.round() as i32,
    ));
}

#[cfg(windows)]
fn scale_at(app: &AppHandle, left: i32, top: i32, across: i32, down: i32) -> f64 {
    app.monitor_from_point(
        f64::from(left) + f64::from(across) / 2.0,
        f64::from(top) + f64::from(down) / 2.0,
    )
    .ok()
    .flatten()
    .or_else(|| app.primary_monitor().ok().flatten())
    .map(|monitor| monitor.scale_factor())
    .filter(|scale| scale.is_finite() && *scale > 0.0)
    .unwrap_or(1.0)
}
