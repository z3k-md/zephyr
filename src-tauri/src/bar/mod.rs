//! The bar: the app's main window. A shortcut summons it over whatever is in front, Esc or a
//! click elsewhere hides it, and a Ctrl+drag (⌘-drag) moves it.
//!
//! Everything that shows, hides or moves the bar, or asks whether it is open, comes through
//! here: [`summon`] and [`toggle`] open it, [`open_on`] opens it on a view, [`hide`] and
//! [`dismiss`] close it, and [`is_open`] is the one answer to whether it is up. A feature
//! that refreshes when the bar is summoned asks to hear of it with [`on_summon`].
//!
//! What happens when is decided in `lifecycle`, which its tests run against a made-up
//! window: whether a summon shows the bar or only focuses it, and whether a focus loss hides
//! it. What that does to the real window is in `native`, the drag itself in `drag`, and the
//! arithmetic of where the bar goes in `placement`.

mod drag;
mod lifecycle;
mod native;
mod placement;
mod view;

use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::AppHandle;

use lifecycle::{Bar, Effect, Event, Listeners, Timer};

#[cfg(target_os = "macos")]
pub use drag::free_drag;
#[cfg(windows)]
pub use drag::install_snapping;
pub use drag::{prepare_grid, start as start_drag};
pub use lifecycle::{Moment, Summons};
pub use native::set_height;
#[cfg(target_os = "macos")]
pub use native::{hide_on_space_change, make_panel};
pub use view::View;

/// The label of the bar's window.
pub const LABEL: &str = "main";

static BAR: Mutex<Bar> = Mutex::new(Bar::new());

/// The bar's state, held only for as long as it takes to read or change it: never while
/// something is done to the window, which can come straight back here.
fn bar() -> MutexGuard<'static, Bar> {
    BAR.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells the lifecycle what happened, and does what it says.
fn feed(app: &AppHandle, event: Event) {
    let effects = bar().handle(event);
    native::apply(app, &effects);
}

/// What asked to hear of a summon.
static LISTENERS: Mutex<Listeners<fn(&AppHandle)>> = Mutex::new(Listeners::new());

/// Asks to hear of the bar being summoned. `run` is called at that moment of every summon,
/// or only of the ones that open the bar, after whatever asked before it.
pub fn on_summon(at: Moment, which: Summons, run: fn(&AppHandle)) {
    LISTENERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .add(at, which, run);
}

/// Calls what asked to hear of this moment of a summon.
fn notify(app: &AppHandle, at: Moment, opened: bool) {
    let told = LISTENERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .told(at, opened);
    for run in told {
        run(app);
    }
}

/// Whether the bar is open: summoned, and not hidden since. For work that only matters while
/// it is, and keys that go to the bar instead of an overlay.
pub fn is_open() -> bool {
    bar().is_open()
}

/// Whether the user is moving the bar.
#[cfg(windows)]
fn dragging() -> bool {
    bar().dragging()
}

/// Shows the bar where it opens and gives it the keyboard. One that is already up only gets
/// the keyboard back.
pub fn summon(app: &AppHandle) {
    let Some(on_screen) = native::on_screen(app) else {
        log::error!("main window is missing");
        return;
    };
    feed(app, Event::Summon { on_screen });
}

/// The summon shortcut: opens the bar, or closes it when it is already open, like Esc does.
pub fn toggle(app: &AppHandle) {
    let Some(on_screen) = native::on_screen(app) else {
        log::error!("main window is missing");
        return;
    };
    feed(app, Event::Toggle { on_screen });
}

/// Opens the bar on a view: summons it, then tells its page what to open, with what in it.
pub fn open_on(app: &AppHandle, view: View) {
    summon(app);
    view::open(app, view);
}

/// Hides the bar. Hiding only pauses whatever the bar was doing; an answer keeps streaming
/// for when it's opened again.
pub fn hide(app: &AppHandle) {
    feed(app, Event::Hide);
}

/// Hides the bar without acting on anything, giving focus back to whatever was in front.
pub fn dismiss(app: &AppHandle) {
    feed(app, Event::Dismiss);
}

/// A drag out of the bar has started: focus moves to wherever it's dropped, so the bar
/// mustn't hide on blur until it ends.
pub fn begin_drag_out() {
    // Nothing is done to the window for this.
    bar().handle(Event::DragOutStarted);
}

/// The drag ended: a drop hides the bar (the file went somewhere), a cancel keeps it.
pub fn end_drag_out(app: &AppHandle, dropped: bool) {
    feed(app, Event::DragOutEnded { dropped });
}

/// The bar's page has drawn its first frame. Drawn unseen at startup, the bar is put away
/// until it's summoned.
pub fn page_painted(app: &AppHandle) {
    crate::startup::mark("bar page loaded");
    feed(app, Event::PagePainted);
}

/// Starts listening to the bar's window and hides it until it's summoned. Meanwhile its page
/// is drawn unseen, once, so the first summon shows a page that has already painted; the
/// page reporting in puts it away again, and if it never does, a fallback does.
pub fn start(app: &AppHandle, window: &tauri::WebviewWindow) {
    native::watch(window);
    let _ = window.hide();
    if cfg!(any(target_os = "macos", windows)) {
        feed(app, Event::DrawnUnseen);
    }
}

/// The window lost the keyboard.
fn focus_lost(app: &AppHandle) {
    let effects = bar().handle(Event::FocusLost);
    if !effects.is_empty() {
        log::debug!("the bar lost focus, hiding it");
    }
    native::apply(app, &effects);
}

/// One of the lifecycle's timers ran out, on the timer thread.
fn timer_ran(app: &AppHandle, timer: Timer, id: u64) {
    let effects = bar().handle(Event::Timer { timer, id });
    let gave_up = timer == Timer::GiveUp && effects.contains(&Effect::PutAway);
    native::apply(app, &effects);
    if gave_up {
        log::info!("the bar never reported in; put away by the 5 s fallback");
    }
}
