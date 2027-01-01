//! What the bar's lifecycle does to the real window: Tauri's, with Win32 and AppKit where
//! Tauri stops short.

use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WindowEvent};

use super::LABEL;
use super::lifecycle::{Effect, Event, Told};
use super::placement::{self, Screen};
use crate::timer;
use crate::window::unseen;

/// How long the bar's first list waits for the app scan before it is drawn again without it.
const APPS_WAIT: Duration = Duration::from_secs(3);

/// What the system says of the bar's window: whether it is on screen, seen or not. `None`
/// when there is no window.
pub fn on_screen(app: &AppHandle) -> Option<bool> {
    let window = app.get_webview_window(LABEL)?;
    Some(window.is_visible().unwrap_or(false))
}

/// Does what the lifecycle said, in order.
pub fn apply(app: &AppHandle, effects: &[Effect]) {
    if effects.is_empty() {
        return;
    }
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    for &effect in effects {
        match effect {
            Effect::Notify { at, opened } => super::notify(app, at, opened),
            Effect::DrawUnseen => unseen::draw(app, &window),
            Effect::FinishUnseen => {
                unseen::finish(app, &window);
            }
            Effect::PutAway => {
                unseen::put_away(app, &window);
            }
            Effect::AwaitApps => await_apps(app.clone(), Instant::now()),
            Effect::RememberFront => {
                #[cfg(target_os = "macos")]
                previous_app::remember();
            }
            Effect::RestoreFront => {
                #[cfg(target_os = "macos")]
                previous_app::restore();
            }
            Effect::Place => {
                if let Err(err) = place(&window) {
                    log::error!("couldn't place the bar: {err}");
                }
            }
            Effect::Show => show(app, &window),
            Effect::Hide => {
                let _ = window.hide();
            }
            Effect::Tell(told) => tell(app, told),
            Effect::Start { timer, id, after } => {
                let app = app.clone();
                timer::after(after, move || super::timer_ran(&app, timer, id));
            }
            Effect::Save { x, y } => save_place(app, x, y),
        }
    }
}

fn tell(app: &AppHandle, told: Told) {
    let sent = match told {
        Told::Shown => app.emit_to(LABEL, "bar-shown", ()),
        Told::Focus => app.emit_to(LABEL, "bar-focus", ()),
        // The bar remembers when it closed so reopening soon can return to the same view.
        Told::Hidden => app.emit_to(LABEL, "bar-hidden", ()),
        Told::Redraw => app.emit_to(LABEL, "bar-redraw", ()),
    };
    if let Err(err) = sent {
        log::error!("couldn't notify the bar: {err}");
    }
}

/// Sends [`Event::AppsFound`] once the app scan is done, or after 3 s without it.
fn await_apps(app: AppHandle, started: Instant) {
    if !crate::apps::index().scanned() && started.elapsed() < APPS_WAIT {
        timer::after(Duration::from_millis(50), move || await_apps(app, started));
        return;
    }
    super::feed(&app, Event::AppsFound);
}

fn save_place(app: &AppHandle, x: i32, y: i32) {
    let state = app.state::<crate::state::AppState>();
    let saved = state.update(|persisted| {
        persisted.bar_position = Some(crate::state::BarPosition { x, y });
        Ok(())
    });
    if let Err(err) = saved {
        log::error!("couldn't remember where the bar is: {err}");
    }
}

/// Listens to the bar's window: its close button, its focus and its moves.
pub fn watch(window: &tauri::WebviewWindow) {
    let watched = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            // Alt+F4 hides the bar like Esc does, so stats and the page hear about it.
            super::hide(watched.app_handle());
        }
        WindowEvent::Focused(false) => super::focus_lost(watched.app_handle()),
        WindowEvent::Moved(position) => {
            let (x, y) = (position.x, position.y);
            super::feed(watched.app_handle(), Event::Moved { x, y });
        }
        _ => {}
    });
}

/// Shows the window and gives it the keyboard.
fn show(app: &AppHandle, window: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    show_panel(app, window);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        if let Err(err) = window.show() {
            log::error!("couldn't show the bar: {err}");
        }
        let _ = window.unminimize();
        crate::window::force_foreground(window);
        if let Err(err) = window.set_focus() {
            log::error!("couldn't focus the bar: {err}");
        }
    }
}

/// Sizes the bar to its content. A width change (clipboard history is wider) keeps the bar
/// centered where it is.
pub fn set_height(app: &AppHandle, height: f64, width: Option<f64>) -> Result<(), String> {
    let window = app
        .get_webview_window(LABEL)
        .ok_or("Main window is missing")?;
    let scale = window.scale_factor().map_err(|err| err.to_string())?;
    let current = window.outer_size().map_err(|err| err.to_string())?;
    let current = (current.width, current.height);
    let Some(resize) = placement::resize(current, scale, height, width) else {
        return Ok(());
    };
    if let Some(shift) = resize.shift
        && let Ok(position) = window.outer_position()
    {
        let _ = window.set_position(PhysicalPosition::new(position.x + shift, position.y));
    }
    window
        .set_size(PhysicalSize::new(resize.width, resize.height))
        .map_err(|err| err.to_string())?;
    Ok(())
}

/// Puts the bar where it opens (see `placement::open_at`), at its width for that screen.
fn place(window: &tauri::WebviewWindow) -> Result<(), String> {
    let monitors = window.available_monitors().map_err(|err| err.to_string())?;
    let screens: Vec<Screen> = monitors.iter().map(screen).collect();
    let saved = window
        .app_handle()
        .state::<crate::state::AppState>()
        .snapshot()
        .ok()
        .and_then(|snapshot| snapshot.bar_position)
        .map(|spot| (spot.x, spot.y));
    let cursor = || {
        let cursor = window.cursor_position().map_err(|err| err.to_string())?;
        Ok((cursor.x, cursor.y))
    };
    let height = window.outer_size().ok().map(|size| size.height);
    let opening = placement::open_at(&screens, saved, cursor, height)?;

    window
        .set_size(PhysicalSize::new(opening.width, opening.height))
        .map_err(|err| err.to_string())?;
    window
        .set_position(PhysicalPosition::new(opening.x, opening.y))
        .map_err(|err| err.to_string())?;
    Ok(())
}

fn screen(monitor: &tauri::Monitor) -> Screen {
    let (position, size, work) = (monitor.position(), monitor.size(), monitor.work_area());
    Screen {
        bounds: (
            position.x,
            position.y,
            size.width as i32,
            size.height as i32,
        ),
        work: (
            work.position.x,
            work.position.y,
            work.size.width as i32,
            work.size.height as i32,
        ),
        scale: monitor.scale_factor(),
    }
}

#[cfg(target_os = "macos")]
tauri_nspanel::tauri_panel! {
    panel!(BarPanel {
        config: {
            can_become_key_window: true,
            can_become_main_window: false,
            is_floating_panel: true
        }
    })
}

/// macOS keeps a normal window off another app's full-screen Space even when it is marked
/// to join all Spaces, and showing it activates the app, which pulls the user back to the
/// desktop. Spotlight and Raycast use a non-activating panel instead: it floats over
/// full-screen apps and takes keystrokes without activating the app behind it.
#[cfg(target_os = "macos")]
pub fn make_panel(window: &tauri::WebviewWindow) -> Result<(), String> {
    use objc2_app_kit::{NSStatusWindowLevel, NSWindowCollectionBehavior, NSWindowStyleMask};
    use tauri_nspanel::WebviewWindowExt;

    let panel = window
        .to_panel::<BarPanel>()
        .map_err(|err| err.to_string())?;
    panel
        .add_style_mask(NSWindowStyleMask::NonactivatingPanel)
        .map_err(|err| err.to_string())?;
    // MoveToActiveSpace, not CanJoinAllSpaces: the bar opens on whichever Space is current,
    // but belongs to that one Space while up, so swiping to another desktop leaves it behind
    // instead of carrying it along (it then hides; see `hide_on_space_change`).
    panel.set_collection_behavior(
        NSWindowCollectionBehavior::MoveToActiveSpace
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    panel.set_level(NSStatusWindowLevel as i64);
    panel.set_hides_on_deactivate(false);
    Ok(())
}

/// Keeps Siri's window off the bar. A moment after typing stops in a multi-line box, macOS 27
/// attaches a small Siri window to it, which takes the keyboard when the pointer is over the
/// box. It stayed attached while the bar was hidden, so on the next summon typing went to
/// Siri instead of the bar.
///
/// AppKit first asks the view whether it `allowsWritingToolsAffordance`, and WebKit says yes
/// for any textarea. The web view's `writingToolsBehavior` setting doesn't change that, so
/// this answers for the web view: no for the bar's, and WebKit's own answer for the rest.
#[cfg(target_os = "macos")]
pub fn refuse_siri(window: &tauri::WebviewWindow) -> Result<(), String> {
    window
        .with_webview(|webview| {
            // SAFETY: the window's WKWebView, alive for this call, on the main thread.
            let web_view = unsafe { &*webview.inner().cast::<objc2::runtime::AnyObject>() };
            siri::refuse(web_view);
        })
        .map_err(|err| err.to_string())
}

#[cfg(target_os = "macos")]
mod siri {
    use std::ptr;
    use std::sync::atomic::{AtomicPtr, Ordering};

    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::{ffi, msg_send, sel};

    /// The bar's web view, which lasts as long as the app. Only ever compared with.
    static BAR: AtomicPtr<AnyObject> = AtomicPtr::new(ptr::null_mut());

    /// WebKit's class. Wry's subclass of it, which every window uses, gets the method: the
    /// object's own class can't be swapped, as AppKit may have swapped it already.
    fn webkit() -> Option<&'static AnyClass> {
        AnyClass::get(c"WKWebView")
    }

    extern "C-unwind" fn allows_affordance(this: &AnyObject, _: Sel) -> Bool {
        if ptr::eq(this, BAR.load(Ordering::Relaxed)) {
            return Bool::NO;
        }
        let Some(webkit) = webkit() else {
            return Bool::NO;
        };
        // SAFETY: WKWebView has this method (checked in `refuse`) and is a superclass of `this`.
        let allows: bool = unsafe { msg_send![super(this, webkit), allowsWritingToolsAffordance] };
        Bool::new(allows)
    }

    pub fn refuse(web_view: &AnyObject) {
        let selector = sel!(allowsWritingToolsAffordance);
        // Before macOS 15.4 there is nothing to refuse.
        let Some(webkit) = webkit() else { return };
        let Some(original) = webkit.instance_method(selector) else {
            return;
        };
        let wry = std::iter::successors(Some(web_view.class()), |class| class.superclass())
            .find(|class| class.superclass() == Some(webkit));
        let Some(wry) = wry else {
            log::error!("couldn't keep Siri off the bar: its web view isn't Wry's");
            return;
        };
        BAR.store(ptr::from_ref(web_view).cast_mut(), Ordering::Relaxed);
        // SAFETY: the same signature as the method it overrides, whose encoding it takes.
        let added = unsafe {
            let method: extern "C-unwind" fn(&AnyObject, Sel) -> Bool = allows_affordance;
            ffi::class_addMethod(
                ptr::from_ref(wry).cast_mut(),
                selector,
                std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel) -> Bool, Imp>(method),
                ffi::method_getTypeEncoding(original),
            )
        };
        if !added.as_bool() {
            log::error!("couldn't keep Siri off the bar: Wry answers for its web views now");
        }
    }
}

/// Closes the bar the moment the user switches desktops (a three-finger swipe, Ctrl+arrow),
/// like Spotlight, so it never lingers on the old Space or shows up on the new one. Its
/// view and text are kept, as with any other close.
#[cfg(target_os = "macos")]
pub fn hide_on_space_change(app: &AppHandle) {
    use objc2_app_kit::{NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification};
    use objc2_foundation::{NSNotification, NSOperationQueue};

    let app = app.clone();
    let block = block2::RcBlock::new(move |_: std::ptr::NonNull<NSNotification>| {
        let on_screen = on_screen(&app).unwrap_or(false);
        if on_screen {
            log::debug!("the Space changed, hiding the bar");
        }
        super::feed(&app, Event::SpaceChanged { on_screen });
    });
    // SAFETY: a main-queue observer for a workspace notification; the block only touches
    // the app handle, and the observer lives as long as the app.
    let observer = unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceActiveSpaceDidChangeNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
    };
    std::mem::forget(observer);
}

/// Shows the bar panel and gives it the keyboard without activating the app, so a
/// full-screen app stays on screen behind it.
#[cfg(target_os = "macos")]
fn show_panel(app: &AppHandle, window: &tauri::WebviewWindow) {
    use tauri_nspanel::ManagerExt;

    let Ok(panel) = app.get_webview_panel(window.label()) else {
        log::error!("the bar panel is missing");
        return;
    };
    let webview = window.clone();
    let result = app.run_on_main_thread(move || {
        panel.show_and_make_key();
        if let Err(err) = webview.as_ref().set_focus() {
            log::error!("couldn't focus the bar: {err}");
        }
    });
    if let Err(err) = result {
        log::error!("couldn't show the bar: {err}");
    }
}

/// Showing the bar activates the app, and macOS leaves an app with no visible window active,
/// so after Esc keystrokes went nowhere until the user clicked back into their app.
#[cfg(target_os = "macos")]
mod previous_app {
    use std::sync::Mutex;

    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};

    static PREVIOUS: Mutex<Option<Retained<NSRunningApplication>>> = Mutex::new(None);

    /// Remembers the app in front before the bar takes focus.
    pub fn remember() {
        let ours = NSRunningApplication::currentApplication().processIdentifier();
        let front = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .filter(|app| app.processIdentifier() != ours);
        if let Ok(mut previous) = PREVIOUS.lock() {
            *previous = front;
        }
    }

    /// Reactivates the remembered app. The app is still active here, so macOS honors it.
    pub fn restore() {
        let previous = PREVIOUS
            .lock()
            .ok()
            .and_then(|mut previous| previous.take());
        if let Some(app) = previous
            && !app.isTerminated()
        {
            app.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }
}
