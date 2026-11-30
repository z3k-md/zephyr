//! Windows overlays that must not take focus.
//!
//! A bare popup drops the frame Tauri still leaves after `decorations(false)`, and a
//! subclass refuses activation so a click does not pull the keyboard off the app in front.
//! The volume flyout and the dictation pill share both.

use tauri::Manager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_CAPTION, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

/// A bare popup: no title bar or frame, out of the taskbar and Alt+Tab, and never
/// activated by a click.
pub fn popup(hwnd: HWND) {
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
pub fn click_through(hwnd: HWND) {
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
pub fn stay_inactive(overlay: &tauri::WebviewWindow) {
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
