//! Moving the bar: Ctrl+drag on Windows, ⌘-drag on macOS. The bar follows the pointer
//! freely while a grid over the screen shows where it would snap, and on the drop it lands
//! there.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use super::LABEL;
use super::lifecycle::Event;

/// Starts moving the bar. On macOS the page then drives the move (see `free_drag`) and
/// gets back where the bar is and the screen's scale.
pub fn start(app: &AppHandle) -> Result<Option<(i32, i32, f64)>, String> {
    let window = app
        .get_webview_window(LABEL)
        .ok_or("Main window is missing")?;
    super::feed(app, Event::DragStarted);
    log::info!("moving the bar");
    #[cfg(windows)]
    {
        // Tauri's start_dragging didn't move this window, so Windows' own move loop runs
        // instead, on the UI thread that owns the mouse capture. It returns on drop.
        let handle = app.clone();
        let result = app.run_on_main_thread(move || {
            if let Err(err) = drag_on_windows(&handle, &window) {
                log::error!("couldn't move the bar: {err}");
            }
            log::info!("bar dropped");
            crate::window::force_foreground(&window);
            let _ = window.set_focus();
            super::feed(&handle, Event::Dropped);
        });
        result.map(|_| None).map_err(|err| err.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = window;
        let started = free_drag::begin(app);
        // The page won't report a drop for a drag that never began.
        if started.is_none() {
            super::feed(app, Event::Dropped);
        }
        Ok(started)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let result = window.start_dragging().map(|_| None).map_err(|err| {
            log::error!("couldn't move the bar: {err}");
            err.to_string()
        });
        super::feed(app, Event::DragLeftToSystem);
        result
    }
}

/// Hands the mouse to Windows' window-move loop, which follows it until the button is up.
/// The bar moves freely; a grid shows over the screen meanwhile, with an outline where the
/// bar would snap, and on drop it lands there.
#[cfg(windows)]
fn drag_on_windows(app: &AppHandle, window: &tauri::WebviewWindow) -> Result<(), String> {
    use tauri::PhysicalPosition;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SYSCOMMAND};
    // SC_MOVE plus HTCAPTION: move by dragging, as if the title bar were held.
    const SC_DRAGMOVE: usize = 0xF012;
    let hwnd = window.hwnd().map_err(|err| err.to_string())?;
    grid::begin(app, hwnd);
    // SAFETY: plain Win32 calls on the bar's own window, from the UI thread that owns it;
    // SendMessageW returns once the move loop ends.
    unsafe {
        let _ = ReleaseCapture();
        SendMessageW(
            hwnd,
            WM_SYSCOMMAND,
            Some(WPARAM(SC_DRAGMOVE)),
            Some(LPARAM(0)),
        );
    }
    if let Some((x, y)) = grid::end() {
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
    Ok(())
}

/// The snap grid shown over the screen while the bar is dragged: its own transparent,
/// click-through window under the bar, made ahead of time (see [`prepare_grid`]) so the
/// drag never waits for it.
#[cfg(windows)]
mod grid {
    use std::sync::Mutex;

    use tauri::{AppHandle, Emitter, Manager};
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
    };

    use super::super::placement;

    #[derive(Default)]
    struct Drag {
        app: Option<AppHandle>,
        bar: isize,
        grid: isize,
        /// The work area the grid covers: x, y, width, height.
        area: (i32, i32, i32, i32),
        /// Where the bar lands on drop, when a guide is within reach.
        snap: Option<(i32, i32)>,
    }

    static DRAG: Mutex<Option<Drag>> = Mutex::new(None);

    /// The work area of the screen `rect` is mostly on.
    pub fn work_area(rect: &RECT) -> Option<(i32, i32, i32, i32)> {
        // SAFETY: `rect` is a valid RECT; with MONITOR_DEFAULTTONEAREST a monitor always
        // comes back.
        let monitor = unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) };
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

    fn place(grid: isize, bar: isize, area: (i32, i32, i32, i32)) {
        // SAFETY: both are window handles taken from live windows; a stale one only makes
        // the call fail.
        unsafe {
            // Right under the bar, so the bar stays on top of its own guides.
            let _ = SetWindowPos(
                HWND(grid as _),
                Some(HWND(bar as _)),
                area.0,
                area.1,
                area.2,
                area.3,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    pub fn begin(app: &AppHandle, bar: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `bar` is the bar's window handle and `rect` a RECT to fill.
        if unsafe { GetWindowRect(bar, &mut rect) }.is_err() {
            return;
        }
        let area = work_area(&rect).unwrap_or_default();
        let grid = app
            .get_webview_window("grid")
            .and_then(|window| window.hwnd().ok())
            .map(|hwnd| hwnd.0 as isize)
            .unwrap_or(0);
        if grid != 0 {
            let _ = app.emit_to("grid", "grid-preview", serde_json::Value::Null);
            place(grid, bar.0 as isize, area);
        }
        if let Ok(mut drag) = DRAG.lock() {
            *drag = Some(Drag {
                app: Some(app.clone()),
                bar: bar.0 as isize,
                grid,
                area,
                snap: None,
            });
        }
    }

    /// From the move loop: where the bar is about to be. Moves the grid along when the bar
    /// changes screens, and shows where it would snap.
    pub fn moving(rect: &RECT) {
        let Ok(mut guard) = DRAG.lock() else {
            return;
        };
        let Some(drag) = guard.as_mut() else {
            return;
        };
        let Some(area) = work_area(rect) else {
            return;
        };
        if area != drag.area {
            drag.area = area;
            if drag.grid != 0 {
                place(drag.grid, drag.bar, area);
            }
        }
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let (x, y) = placement::snap_position((rect.left, rect.top), area, width, height);
        drag.snap = ((x, y) != (rect.left, rect.top)).then_some((x, y));
        if let Some(app) = &drag.app {
            // Relative to the grid window, in physical pixels; the page scales them.
            let preview = drag.snap.map(|(x, y)| {
                serde_json::json!({
                    "x": x - area.0,
                    "y": y - area.1,
                    "width": width,
                    "height": height,
                })
            });
            let _ = app.emit_to(
                "grid",
                "grid-preview",
                preview.unwrap_or(serde_json::Value::Null),
            );
        }
    }

    /// The drop: hides the grid and says where the bar should land, if it snapped.
    pub fn end() -> Option<(i32, i32)> {
        let drag = DRAG.lock().ok()?.take()?;
        if drag.grid != 0 {
            // SAFETY: the grid window's handle; a stale one only makes the call fail.
            unsafe {
                let _ = ShowWindow(HWND(drag.grid as _), SW_HIDE);
            }
        }
        drag.snap
    }
}

/// Makes the snap grid's window ahead of the first drag (when Ctrl is first held on the
/// bar). It's built off the main thread, hidden, transparent and click-through.
pub fn prepare_grid(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window("grid").is_some() {
        return Ok(());
    }
    let window =
        WebviewWindowBuilder::new(app, "grid", WebviewUrl::App("index.html?view=grid".into()))
            .title("Zephyr grid")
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
            .build()
            .map_err(|err| err.to_string())?;
    window
        .set_ignore_cursor_events(true)
        .map_err(|err| err.to_string())
}

/// macOS: the bar's move, driven by the page. ⌘-drag sends the pointer's position and the
/// bar follows; the same grid as on Windows shows where it would snap, and on release it
/// lands there. (Windows uses its own move loop instead; see `drag_on_windows`.)
#[cfg(target_os = "macos")]
pub mod free_drag {
    use std::sync::Mutex;

    use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};

    use super::super::lifecycle::Event;
    use super::super::{LABEL, placement};

    struct Drag {
        /// The work area the grid covers: x, y, width, height, in physical pixels.
        area: (i32, i32, i32, i32),
        snap: Option<(i32, i32)>,
    }

    static DRAG: Mutex<Option<Drag>> = Mutex::new(None);

    fn work_area(window: &tauri::WebviewWindow) -> Option<(i32, i32, i32, i32)> {
        let monitor = window.current_monitor().ok().flatten()?;
        let area = monitor.work_area();
        Some((
            area.position.x,
            area.position.y,
            area.size.width as i32,
            area.size.height as i32,
        ))
    }

    fn place(app: &AppHandle, area: (i32, i32, i32, i32)) {
        if let Some(grid) = app.get_webview_window("grid") {
            let _ = grid.set_position(PhysicalPosition::new(area.0, area.1));
            let _ = grid.set_size(PhysicalSize::new(area.2 as u32, area.3 as u32));
            let _ = grid.show();
        }
    }

    /// Starts a move: shows the grid over the bar's screen. Returns where the bar is and
    /// the screen's scale, which the page needs to turn pointer moves into window moves.
    pub fn begin(app: &AppHandle) -> Option<(i32, i32, f64)> {
        let bar = app.get_webview_window(LABEL)?;
        let position = bar.outer_position().ok()?;
        let scale = bar.scale_factor().unwrap_or(1.0);
        let area = work_area(&bar).unwrap_or_default();
        let _ = app.emit_to("grid", "grid-preview", serde_json::Value::Null);
        place(app, area);
        if let Ok(mut drag) = DRAG.lock() {
            *drag = Some(Drag { area, snap: None });
        }
        Some((position.x, position.y, scale))
    }

    /// The bar's new top-left: moves it, follows it to another screen, previews the snap.
    pub fn moving(app: &AppHandle, x: i32, y: i32) {
        let Some(bar) = app.get_webview_window(LABEL) else {
            return;
        };
        let _ = bar.set_position(PhysicalPosition::new(x, y));
        let Ok(mut guard) = DRAG.lock() else {
            return;
        };
        let Some(drag) = guard.as_mut() else {
            return;
        };
        if let Some(area) = work_area(&bar)
            && area != drag.area
        {
            drag.area = area;
            place(app, area);
        }
        let Ok(size) = bar.outer_size() else {
            return;
        };
        let (width, height) = (size.width as i32, size.height as i32);
        let (sx, sy) = placement::snap_position((x, y), drag.area, width, height);
        drag.snap = ((sx, sy) != (x, y)).then_some((sx, sy));
        let preview = drag.snap.map(|(sx, sy)| {
            serde_json::json!({
                "x": sx - drag.area.0,
                "y": sy - drag.area.1,
                "width": width,
                "height": height,
            })
        });
        let _ = app.emit_to(
            "grid",
            "grid-preview",
            preview.unwrap_or(serde_json::Value::Null),
        );
    }

    /// The drop: hides the grid and puts the bar where it snapped, if it did.
    pub fn end(app: &AppHandle) {
        let Some(drag) = DRAG.lock().ok().and_then(|mut guard| guard.take()) else {
            return;
        };
        if let Some(grid) = app.get_webview_window("grid") {
            let _ = grid.hide();
        }
        if let (Some((x, y)), Some(bar)) = (drag.snap, app.get_webview_window(LABEL)) {
            let _ = bar.set_position(PhysicalPosition::new(x, y));
        }
        super::super::feed(app, Event::Dropped);
    }
}

/// Makes Windows' move loop show where the bar would snap while the user drags it (see
/// `placement::snap_position`).
#[cfg(windows)]
pub fn install_snapping(window: &tauri::WebviewWindow) {
    use windows::Win32::UI::Shell::SetWindowSubclass;
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(snap_while_moving), 0x5a50, 0);
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn snap_while_moving(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::Shell::DefSubclassProc;
    use windows::Win32::UI::WindowsAndMessaging::WM_MOVING;

    // The bar follows the mouse untouched (pulling it onto guides mid-drag made it jumpy);
    // the grid just shows where it would land, and the drop puts it there.
    if message == WM_MOVING && super::dragging() && lparam.0 != 0 {
        let rect = unsafe { &*(lparam.0 as *const RECT) };
        grid::moving(rect);
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
