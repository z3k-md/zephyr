//! An overlay off Windows: placed through Tauri, and on macOS shown and hidden through
//! AppKit, which can leave the app in front where it is.

use tauri::AppHandle;

use super::Overlay;
use super::place::{Display, Rect, Screens};

pub fn finish(window: &tauri::WebviewWindow, overlay: &Overlay) {
    if overlay.click_through
        && let Err(err) = window.set_ignore_cursor_events(true)
    {
        log::error!("the {} overlay would catch clicks: {err}", overlay.label);
    }
}

/// Moves the overlay, then shows it without making it the key window. Its size is the one
/// it was built with, which the system scales for each screen.
pub fn show(window: &tauri::WebviewWindow, frame: Rect) -> bool {
    let _ = window.set_position(tauri::PhysicalPosition::new(frame.x, frame.y));
    #[cfg(target_os = "macos")]
    order_front(window);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window.show();
    }
    true
}

/// Tauri's show makes the window key, which activates Zephyr and takes the target app out
/// of front. Ordering it front regardless shows it and leaves the app in front alone.
#[cfg(target_os = "macos")]
fn order_front(window: &tauri::WebviewWindow) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
    let Ok(pointer) = window.ns_window() else {
        return;
    };
    let pointer = pointer as usize;
    let _ = window.run_on_main_thread(move || {
        // SAFETY: the overlay's live NSWindow, used on the main thread.
        let ns_window = unsafe { &*(pointer as *const NSWindow) };
        ns_window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        ns_window.setHidesOnDeactivate(false);
        ns_window.orderFrontRegardless();
    });
}

pub fn hide(window: &tauri::WebviewWindow) {
    // Shown with `orderFrontRegardless`, so Tauri still thinks it is hidden and its own
    // hide does nothing.
    #[cfg(target_os = "macos")]
    if let Ok(pointer) = window.ns_window() {
        use objc2_app_kit::NSWindow;
        let pointer = pointer as usize;
        let _ = window.run_on_main_thread(move || {
            // SAFETY: the overlay's live NSWindow, used on the main thread.
            let ns_window = unsafe { &*(pointer as *const NSWindow) };
            ns_window.orderOut(None);
        });
        return;
    }
    let _ = window.hide();
}

/// The screens as Tauri reports them. It can't say which one another app's window is on.
pub struct Desktop<'a>(pub &'a AppHandle);

fn display(monitor: tauri::Monitor) -> Display {
    let area = monitor.work_area();
    Display {
        area: Rect {
            x: area.position.x,
            y: area.position.y,
            width: area.size.width as i32,
            height: area.size.height as i32,
        },
        scale: monitor.scale_factor(),
    }
}

impl Screens for Desktop<'_> {
    fn of_window(&self, _window: isize) -> Option<Display> {
        None
    }

    fn of_foreground(&self) -> Option<Display> {
        None
    }

    fn at_cursor(&self) -> Option<Display> {
        let point = self.0.cursor_position().ok()?;
        self.0
            .monitor_from_point(point.x, point.y)
            .ok()
            .flatten()
            .map(display)
    }

    fn primary(&self) -> Option<Display> {
        self.0.primary_monitor().ok().flatten().map(display)
    }
}
