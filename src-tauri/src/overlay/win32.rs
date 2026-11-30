//! The Windows half of an overlay.
//!
//! A bare popup drops the frame Tauri still leaves after `decorations(false)`, and a
//! subclass refuses activation so a click does not pull the keyboard off the app in front.
//! Showing goes through `SetWindowPos`, which can leave the window inactive where Tauri's
//! own show cannot.

use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, HWND_TOPMOST,
    SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_CAPTION, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use super::Overlay;
use super::place::{Display, Rect, Screens};

/// Turns the window Tauri built into the overlay: frameless, then whatever it asked for.
pub fn finish(window: &tauri::WebviewWindow, overlay: &Overlay) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    popup(HWND(hwnd.0));
    if overlay.click_through {
        click_through(HWND(hwnd.0));
    }
    if overlay.refuses_clicks {
        stay_inactive(window);
    }
    // Dropping the frame grows the client area, but the page keeps the old size (a title
    // bar short) until Tauri sees a resize; so resize through Tauri, there and back.
    let (width, height) = overlay.size;
    let _ = window.set_size(tauri::LogicalSize::new(width, height + 1.0));
    let _ = window.set_size(tauri::LogicalSize::new(width, height));
}

/// Moves and sizes the overlay, then shows it on top without activating it.
pub fn show(window: &tauri::WebviewWindow, frame: Rect) -> bool {
    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    // SAFETY: the overlay's own window handle; a stale one only makes the calls fail.
    // Moved and sized first, then shown, so a resize never shows half drawn. NOACTIVATE
    // leaves the app in front where it is.
    unsafe {
        let _ = SetWindowPos(
            HWND(hwnd.0),
            Some(HWND_TOPMOST),
            frame.x,
            frame.y,
            frame.width,
            frame.height,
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
    true
}

/// Hides it straight through Windows. It was shown that way, so Tauri still thinks it is
/// hidden and its own hide does nothing.
pub fn hide(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        // SAFETY: the overlay's own window handle; a stale one only makes the call fail.
        unsafe {
            let _ = ShowWindow(HWND(hwnd.0), SW_HIDE);
        }
    }
}

/// The screens as Windows reports them.
pub struct Desktop<'a>(pub &'a AppHandle);

impl Desktop<'_> {
    fn display(&self, monitor: HMONITOR) -> Option<Display> {
        if monitor.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` is a MONITORINFO with cbSize set, as the call requires.
        if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return None;
        }
        let work = info.rcWork;
        Some(self.scaled(Rect {
            x: work.left,
            y: work.top,
            width: work.right - work.left,
            height: work.bottom - work.top,
        }))
    }

    /// The work area with the scale of the screen it is on.
    fn scaled(&self, area: Rect) -> Display {
        let scale = self
            .0
            .monitor_from_point(
                f64::from(area.x) + f64::from(area.width) / 2.0,
                f64::from(area.y) + f64::from(area.height) / 2.0,
            )
            .ok()
            .flatten()
            .or_else(|| self.0.primary_monitor().ok().flatten())
            .map(|monitor| monitor.scale_factor())
            .unwrap_or(1.0);
        Display { area, scale }
    }
}

impl Screens for Desktop<'_> {
    fn of_window(&self, window: isize) -> Option<Display> {
        // SAFETY: a handle captured from another app's window. A stale one makes the
        // lookup fail.
        self.display(unsafe { MonitorFromWindow(HWND(window as *mut _), MONITOR_DEFAULTTONEAREST) })
    }

    fn of_foreground(&self) -> Option<Display> {
        // SAFETY: a snapshot of the foreground window. An empty handle is "none in front".
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_invalid() {
            return None;
        }
        // SAFETY: `hwnd` was just returned; a stale one makes MonitorFromWindow fail.
        self.display(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
    }

    fn at_cursor(&self) -> Option<Display> {
        let mut point = POINT::default();
        // SAFETY: `point` is a POINT to fill.
        unsafe { GetCursorPos(&mut point) }.ok()?;
        // SAFETY: `point` was just filled in.
        self.display(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) })
    }

    fn primary(&self) -> Option<Display> {
        let monitor = self.0.primary_monitor().ok().flatten()?;
        let area = monitor.work_area();
        Some(self.scaled(Rect {
            x: area.position.x,
            y: area.position.y,
            width: area.size.width as i32,
            height: area.size.height as i32,
        }))
    }
}

/// A bare popup: no title bar or frame, out of the taskbar and Alt+Tab, and never
/// activated by a click.
fn popup(hwnd: HWND) {
    let frame = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
    // SAFETY: the overlay's own window handle, its styles read and written back.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_STYLE, ((style & !frame) | WS_POPUP.0) as isize);
        let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let extended = extended | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, extended as isize);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Clicks fall through to whatever is underneath. Set here rather than through Tauri, which
/// rewrites the styles [`popup`] set when it applies its own.
fn click_through(hwnd: HWND) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        LWA_ALPHA, SetLayeredWindowAttributes, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };
    // SAFETY: the overlay's own window handle, its extended style read and written back.
    unsafe {
        let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let extended = extended | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, extended as isize);
        // A layered window draws nothing until it is given an opacity.
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
    }
}

/// A click neither activates the overlay nor repaints the frame [`popup`] hid.
fn stay_inactive(overlay: &tauri::WebviewWindow) {
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_MOUSEACTIVATE, WM_NCACTIVATE};

    unsafe extern "system" fn proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        match message {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCACTIVATE => LRESULT(1),
            // SAFETY: the default handling for every other message.
            _ => unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
        }
    }

    let Ok(hwnd) = overlay.hwnd() else {
        return;
    };
    let hwnd = hwnd.0 as isize;
    // A window is subclassed on the thread that owns it.
    let _ = overlay.app_handle().run_on_main_thread(move || {
        // SAFETY: a live window handle and a subclass procedure that lives as long as the app.
        unsafe {
            let _ = SetWindowSubclass(HWND(hwnd as *mut _), Some(proc), 0x6f7364, 0);
        }
    });
}
