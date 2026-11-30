//! What happens to an app window, and when: built hidden, shown once its page has drawn or
//! the fallback has fired, brought forward when opened again, hidden or closed, with the Dock
//! icon following along. Nothing here touches a window. Everything done to one goes through
//! [`Desktop`], so the tests run it against a made-up desktop.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{AppWindow, Closing, Policy};

/// What the lifecycle does to the windows themselves.
pub trait Desktop {
    /// What a window is built from, beyond what it declares.
    type Plan;
    /// Whether there is a Dock for the app to be in.
    const DOCK: bool;

    fn exists(&self, label: &str) -> bool;
    /// Builds the window, hidden. `generation` tells this build of the label from an
    /// earlier one: it comes back with the fallback, and when the window is gone.
    fn build(&self, window: &AppWindow, generation: u64, plan: Self::Plan) -> Result<(), String>;
    /// Puts the window on screen unseen so its page draws, and calls
    /// [`Lifecycle::fallback`] after a moment, in case the page never says it has.
    fn await_paint(&self, label: &str, generation: u64);
    /// Makes a window being drawn unseen seeable, where it is. Returns whether it was one.
    fn finish_unseen(&self, label: &str) -> bool;
    /// Takes a window being drawn unseen back off screen.
    fn put_away(&self, label: &str);
    /// Whether the window is on screen, seen or not. `None` when there's no telling.
    fn visible(&self, label: &str) -> Option<bool>;
    fn show(&self, label: &str);
    fn unminimize(&self, label: &str);
    /// Brings the window to the front and gives it the keyboard.
    fn focus(&self, label: &str);
    fn hide(&self, label: &str);
    fn destroy(&self, label: &str);
    /// Puts the app in the Dock, or takes it out.
    fn dock(&self, regular: bool);
}

/// What is known about one window, from the start of its build until it is gone.
struct Known {
    policy: Policy,
    /// Which build of its label this is. A fallback or a goodbye meant for an earlier
    /// window under the same label carries another number, and is ignored.
    generation: u64,
    /// Its build hasn't finished, so there may be no window yet.
    building: bool,
    /// Whether it should be on screen once it can be: false for one built ahead of time,
    /// and for one hidden since.
    wanted: bool,
    /// Its next showing leaves the keyboard where it is.
    quiet: bool,
    /// Its page has said it has drawn.
    reported: bool,
}

struct State {
    builds: u64,
    windows: BTreeMap<String, Known>,
}

pub struct Lifecycle(Mutex<State>);

impl Lifecycle {
    pub const fn new() -> Self {
        Self(Mutex::new(State {
            builds: 0,
            windows: BTreeMap::new(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update<T>(&self, label: &str, change: impl FnOnce(&mut Known) -> T) -> Option<T> {
        self.state().windows.get_mut(label).map(change)
    }

    /// Opens the window: brought forward when it is there, built when it isn't. A window
    /// built `wanted` shows once its page has drawn. One that isn't stays hidden, ready
    /// for the next open.
    pub fn open<D: Desktop>(
        &self,
        desk: &D,
        window: &AppWindow,
        wanted: bool,
        plan: D::Plan,
    ) -> Result<(), String> {
        let label = window.label.as_ref();
        if desk.exists(label) {
            if wanted {
                self.show(desk, window);
            }
            return Ok(());
        }
        let generation = {
            let mut state = self.state();
            if let Some(known) = state.windows.get_mut(label)
                && known.building
            {
                // Already being built for someone else: that build shows it.
                if wanted {
                    known.wanted = true;
                    known.quiet = window.policy.quiet;
                }
                return Ok(());
            }
            state.builds += 1;
            let generation = state.builds;
            state.windows.insert(
                label.to_string(),
                Known {
                    policy: window.policy,
                    generation,
                    building: true,
                    wanted,
                    quiet: window.policy.quiet,
                    reported: false,
                },
            );
            generation
        };
        if let Err(err) = desk.build(window, generation, plan) {
            self.gone(label, generation);
            return Err(err);
        }
        // It may have been asked for, or hidden, while it was being built. A page that has
        // drawn already was shown when it said so.
        let waits = self.update(label, |known| {
            known.building = false;
            known.wanted && !known.reported
        });
        if waits == Some(true) {
            desk.await_paint(label, generation);
        }
        Ok(())
    }

    /// Brings the window forward if it is there, painted or not. False when it isn't.
    pub fn show<D: Desktop>(&self, desk: &D, window: &AppWindow) -> bool {
        let label = window.label.as_ref();
        if !desk.exists(label) {
            return false;
        }
        self.update(label, |known| known.wanted = true);
        desk.unminimize(label);
        desk.show(label);
        self.dock(desk);
        if !window.policy.quiet {
            desk.focus(label);
        }
        true
    }

    /// Hides the window, keeping it built.
    pub fn hide<D: Desktop>(&self, desk: &D, label: &str) {
        self.update(label, |known| known.wanted = false);
        desk.hide(label);
        self.dock(desk);
    }

    /// Closes the window for good.
    pub fn close<D: Desktop>(&self, desk: &D, label: &str) {
        self.update(label, |known| known.wanted = false);
        // Hidden first: the Dock goes by what is visible, and a window takes a moment to go.
        desk.hide(label);
        self.dock(desk);
        desk.destroy(label);
    }

    /// The window's page has drawn: a wanted window is shown, any other stays hidden.
    pub fn page_ready<D: Desktop>(&self, desk: &D, label: &str) {
        let wanted = self.update(label, |known| {
            known.reported = true;
            known.wanted
        });
        match wanted {
            Some(true) => {
                self.reveal(desk, label);
            }
            // Hidden before its page was ready: taken back off screen if it was drawing
            // unseen, since the fallback no longer will.
            Some(false) => desk.put_away(label),
            None => log::debug!("{label} reported in, and isn't an app window"),
        }
    }

    /// The wait for a page to draw is over: a window whose page still hasn't said so is
    /// shown as it is.
    pub fn fallback<D: Desktop>(&self, desk: &D, label: &str, generation: u64) {
        let silent = self.state().windows.get(label).is_some_and(|known| {
            // A page that reported in was already shown; if it's hidden now, the user hid it.
            known.generation == generation && !known.reported
        });
        if silent && self.reveal(desk, label) {
            log::info!("{label} never reported in; shown by the fallback");
        }
    }

    /// The close button. Returns whether the window stays.
    pub fn close_requested<D: Desktop>(&self, desk: &D, label: &str) -> bool {
        let closing = self
            .state()
            .windows
            .get(label)
            .map(|known| known.policy.closing);
        match closing {
            Some(Closing::Hides) => {
                self.hide(desk, label);
                true
            }
            Some(Closing::Asks) => true,
            Some(Closing::Destroys) => {
                desk.hide(label);
                self.dock(desk);
                false
            }
            None => false,
        }
    }

    /// The window is gone. One built under the same label since is left alone.
    pub fn gone(&self, label: &str, generation: u64) {
        let mut state = self.state();
        if state
            .windows
            .get(label)
            .is_some_and(|known| known.generation == generation)
        {
            state.windows.remove(label);
        }
    }

    /// Whether the window should be on screen, whether or not it is yet.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn wanted(&self, label: &str) -> bool {
        self.state()
            .windows
            .get(label)
            .is_some_and(|known| known.wanted)
    }

    /// Shows a window that was drawing unseen, or is hidden, and gives it the keyboard
    /// unless it comes up quietly. One already on screen is left as it is. Returns whether
    /// it showed anything.
    fn reveal<D: Desktop>(&self, desk: &D, label: &str) -> bool {
        if !desk.finish_unseen(label) && desk.visible(label) != Some(false) {
            return false;
        }
        desk.show(label);
        self.dock(desk);
        let quiet = self.update(label, |known| std::mem::take(&mut known.quiet));
        if quiet != Some(true) {
            desk.focus(label);
        }
        true
    }

    /// The app is in the Dock while a window that asks for it is visible.
    fn dock<D: Desktop>(&self, desk: &D) {
        if !D::DOCK {
            return;
        }
        let asking: Vec<String> = self
            .state()
            .windows
            .iter()
            .filter(|(_, known)| known.policy.dock)
            .map(|(label, _)| label.clone())
            .collect();
        desk.dock(asking.iter().any(|label| desk.visible(label) == Some(true)));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    const SETTINGS: AppWindow = AppWindow::new("settings", "Settings")
        .closing_hides()
        .in_the_dock();
    const SETUP: AppWindow = AppWindow::new("onboarding", "Setup").in_the_dock();
    const NOTE: AppWindow = AppWindow::new("note-1", "Note").closing_asks();

    #[derive(Clone, Copy)]
    struct Window {
        generation: u64,
        on_screen: bool,
        unseen: bool,
        minimized: bool,
    }

    /// A desktop of made-up windows: what is on it, what a person sees of it, and what the
    /// system would do next.
    #[derive(Default)]
    struct Desk<'a> {
        windows: RefCell<BTreeMap<String, Window>>,
        focused: RefCell<Option<String>>,
        in_dock: Cell<bool>,
        builds: Cell<u32>,
        /// The fallbacks still to fire: each window's label and build.
        fallbacks: RefCell<Vec<(String, u64)>>,
        /// The windows destroyed, which the lifecycle hasn't been told about yet.
        destroyed: RefCell<Vec<(String, u64)>>,
        /// Makes the next build fail.
        broken: Cell<bool>,
        /// Runs as the next build starts, before there is a window.
        as_it_starts: RefCell<Option<Meanwhile<'a>>>,
        /// Runs during the next build, once the window exists but isn't finished.
        once_it_exists: RefCell<Option<Meanwhile<'a>>>,
    }

    /// Something that happens on the desktop in the middle of a build.
    type Meanwhile<'a> = Box<dyn FnOnce(&Desk<'a>) + 'a>;

    impl<'a> Desk<'a> {
        fn change(&self, label: &str, change: impl FnOnce(&mut Window)) {
            if let Some(window) = self.windows.borrow_mut().get_mut(label) {
                change(window);
            }
        }

        fn window(&self, label: &str) -> Option<Window> {
            self.windows.borrow().get(label).copied()
        }

        /// Whether a person can see the window.
        fn seen(&self, label: &str) -> bool {
            self.window(label)
                .is_some_and(|window| window.on_screen && !window.unseen && !window.minimized)
        }

        fn has_focus(&self, label: &str) -> bool {
            self.focused.borrow().as_deref() == Some(label)
        }

        /// The person clicks into another app.
        fn look_away(&self) {
            *self.focused.borrow_mut() = Some("another app".into());
        }

        fn as_the_next_build_starts(&self, run: impl FnOnce(&Desk<'a>) + 'a) {
            *self.as_it_starts.borrow_mut() = Some(Box::new(run));
        }

        fn once_the_next_window_exists(&self, run: impl FnOnce(&Desk<'a>) + 'a) {
            *self.once_it_exists.borrow_mut() = Some(Box::new(run));
        }

        /// Time passes: every fallback set so far fires.
        fn wait(&self, windows: &Lifecycle) {
            let due = std::mem::take(&mut *self.fallbacks.borrow_mut());
            for (label, generation) in due {
                windows.fallback(self, &label, generation);
            }
        }

        /// The system catches up: the lifecycle hears of each window that was destroyed.
        fn settle(&self, windows: &Lifecycle) {
            let gone = std::mem::take(&mut *self.destroyed.borrow_mut());
            for (label, generation) in gone {
                windows.gone(&label, generation);
            }
        }

        /// The person presses the window's close button.
        fn press_close(&self, windows: &Lifecycle, label: &str) {
            if !windows.close_requested(self, label) {
                self.destroy(label);
                self.settle(windows);
            }
        }
    }

    impl Desktop for Desk<'_> {
        type Plan = ();
        const DOCK: bool = true;

        fn exists(&self, label: &str) -> bool {
            self.windows.borrow().contains_key(label)
        }

        fn build(&self, window: &AppWindow, generation: u64, _plan: ()) -> Result<(), String> {
            if self.broken.take() {
                return Err("no webview".into());
            }
            self.builds.set(self.builds.get() + 1);
            let as_it_starts = self.as_it_starts.borrow_mut().take();
            if let Some(run) = as_it_starts {
                run(self);
            }
            self.windows.borrow_mut().insert(
                window.label.to_string(),
                Window {
                    generation,
                    on_screen: false,
                    unseen: false,
                    minimized: false,
                },
            );
            let once_it_exists = self.once_it_exists.borrow_mut().take();
            if let Some(run) = once_it_exists {
                run(self);
            }
            Ok(())
        }

        fn await_paint(&self, label: &str, generation: u64) {
            self.change(label, |window| {
                window.on_screen = true;
                window.unseen = true;
            });
            self.fallbacks
                .borrow_mut()
                .push((label.to_string(), generation));
        }

        fn finish_unseen(&self, label: &str) -> bool {
            let was = self.window(label).is_some_and(|window| window.unseen);
            self.change(label, |window| window.unseen = false);
            was
        }

        fn put_away(&self, label: &str) {
            self.change(label, |window| {
                if window.unseen {
                    window.unseen = false;
                    window.on_screen = false;
                }
            });
        }

        fn visible(&self, label: &str) -> Option<bool> {
            self.window(label).map(|window| window.on_screen)
        }

        fn show(&self, label: &str) {
            self.change(label, |window| window.on_screen = true);
        }

        fn unminimize(&self, label: &str) {
            self.change(label, |window| window.minimized = false);
        }

        fn focus(&self, label: &str) {
            if self.exists(label) {
                *self.focused.borrow_mut() = Some(label.to_string());
            }
        }

        fn hide(&self, label: &str) {
            self.change(label, |window| window.on_screen = false);
        }

        fn destroy(&self, label: &str) {
            if let Some(window) = self.windows.borrow_mut().remove(label) {
                self.destroyed
                    .borrow_mut()
                    .push((label.to_string(), window.generation));
            }
        }

        fn dock(&self, regular: bool) {
            self.in_dock.set(regular);
        }
    }

    #[test]
    fn a_window_shows_and_takes_the_keyboard_once_its_page_has_drawn() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETUP, true, ()).unwrap();
        assert!(desk.exists("onboarding"));
        assert!(!desk.seen("onboarding"));
        assert!(!desk.has_focus("onboarding"));

        windows.page_ready(&desk, "onboarding");
        assert!(desk.seen("onboarding"));
        assert!(desk.has_focus("onboarding"));
    }

    #[test]
    fn the_fallback_leaves_a_window_that_reported_in_alone() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        windows.page_ready(&desk, "settings");

        // Hidden and out of focus by the time the fallback fires: the user's doing.
        windows.hide(&desk, "settings");
        desk.look_away();
        desk.wait(&windows);
        assert!(!desk.seen("settings"));
        assert!(!desk.has_focus("settings"));
    }

    #[test]
    fn a_page_that_never_reports_in_is_shown_by_the_fallback() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETUP, true, ()).unwrap();
        assert!(!desk.seen("onboarding"));

        desk.wait(&windows);
        assert!(desk.seen("onboarding"));
        assert!(desk.has_focus("onboarding"));
    }

    #[test]
    fn a_page_that_reports_in_twice_is_not_given_the_keyboard_again() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETUP, true, ()).unwrap();
        windows.page_ready(&desk, "onboarding");

        desk.look_away();
        windows.page_ready(&desk, "onboarding");
        assert!(desk.seen("onboarding"));
        assert!(!desk.has_focus("onboarding"));
    }

    #[test]
    fn a_quiet_window_comes_up_without_the_keyboard() {
        let quiet = NOTE.quietly();
        for by_fallback in [false, true] {
            let (windows, desk) = (Lifecycle::new(), Desk::default());
            desk.look_away();
            windows.open(&desk, &quiet, true, ()).unwrap();
            if by_fallback {
                desk.wait(&windows);
            } else {
                windows.page_ready(&desk, "note-1");
            }
            assert!(desk.seen("note-1"), "by fallback: {by_fallback}");
            assert!(!desk.has_focus("note-1"), "by fallback: {by_fallback}");
        }
    }

    #[test]
    fn a_window_built_ahead_of_time_stays_hidden_until_it_is_opened() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETTINGS, false, ()).unwrap();
        windows.page_ready(&desk, "settings");
        desk.wait(&windows);
        assert!(desk.exists("settings"));
        assert!(!desk.seen("settings"));
        assert!(!desk.in_dock.get());

        // Opened, it is there at once, with nothing more to build.
        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        assert!(desk.seen("settings"));
        assert!(desk.has_focus("settings"));
        assert_eq!(desk.builds.get(), 1);
    }

    #[test]
    fn a_window_built_ahead_and_opened_before_its_page_drew_shows_at_once() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETTINGS, false, ()).unwrap();
        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        assert!(desk.seen("settings"));
        assert!(desk.has_focus("settings"));

        // Its page drawing later changes nothing, and doesn't take the keyboard back.
        desk.look_away();
        windows.page_ready(&desk, "settings");
        assert!(desk.seen("settings"));
        assert!(!desk.has_focus("settings"));
    }

    #[test]
    fn a_window_hidden_before_its_page_drew_stays_hidden_when_it_does() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        windows.hide(&desk, "settings");
        desk.look_away();

        windows.page_ready(&desk, "settings");
        desk.wait(&windows);
        assert_eq!(desk.visible("settings"), Some(false));
        assert!(!desk.has_focus("settings"));

        // And the next open shows it as drawn, not unseen.
        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        assert!(desk.seen("settings"));
    }

    #[test]
    fn a_window_hidden_before_its_page_drew_is_still_shown_by_the_fallback() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        windows.hide(&desk, "settings");
        desk.look_away();

        // Its page never reports in.
        desk.wait(&windows);
        assert!(desk.seen("settings"));
        assert!(desk.has_focus("settings"));
    }

    #[test]
    fn opening_a_window_again_brings_it_forward() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &NOTE, true, ()).unwrap();
        windows.page_ready(&desk, "note-1");
        desk.change("note-1", |window| window.minimized = true);
        desk.look_away();
        assert!(!desk.seen("note-1"));

        windows.open(&desk, &NOTE, true, ()).unwrap();
        assert!(desk.seen("note-1"));
        assert!(desk.has_focus("note-1"));
        assert_eq!(desk.builds.get(), 1);
    }

    #[test]
    fn a_quiet_window_is_brought_forward_without_the_keyboard() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &NOTE, true, ()).unwrap();
        windows.page_ready(&desk, "note-1");
        desk.change("note-1", |window| window.minimized = true);
        desk.look_away();

        assert!(windows.show(&desk, &NOTE.quietly()));
        assert!(desk.seen("note-1"));
        assert!(!desk.has_focus("note-1"));
    }

    #[test]
    fn a_window_that_is_not_open_cannot_be_brought_forward() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        assert!(!windows.show(&desk, &NOTE));
        assert_eq!(desk.builds.get(), 0);
    }

    #[test]
    fn a_close_button_that_hides_keeps_the_window_for_the_next_open() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        windows.page_ready(&desk, "settings");

        desk.press_close(&windows, "settings");
        assert!(desk.exists("settings"));
        assert!(!desk.seen("settings"));

        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        assert!(desk.seen("settings"));
        assert!(desk.has_focus("settings"));
        assert_eq!(desk.builds.get(), 1);
    }

    #[test]
    fn a_close_button_that_destroys_means_the_next_open_builds_again() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETUP, true, ()).unwrap();
        windows.page_ready(&desk, "onboarding");

        desk.press_close(&windows, "onboarding");
        assert!(!desk.exists("onboarding"));

        windows.open(&desk, &SETUP, true, ()).unwrap();
        assert!(!desk.seen("onboarding"));
        windows.page_ready(&desk, "onboarding");
        assert!(desk.seen("onboarding"));
        assert_eq!(desk.builds.get(), 2);
    }

    #[test]
    fn a_close_button_that_asks_leaves_the_window_up_until_it_is_closed() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &NOTE, true, ()).unwrap();
        windows.page_ready(&desk, "note-1");

        desk.press_close(&windows, "note-1");
        assert!(desk.seen("note-1"));

        windows.close(&desk, "note-1");
        assert!(!desk.exists("note-1"));
    }

    #[test]
    fn the_app_is_in_the_dock_while_a_window_that_asks_for_it_is_visible() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        // A note doesn't ask.
        windows.open(&desk, &NOTE, true, ()).unwrap();
        windows.page_ready(&desk, "note-1");
        assert!(!desk.in_dock.get());

        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        windows.page_ready(&desk, "settings");
        assert!(desk.in_dock.get());

        windows.open(&desk, &SETUP, true, ()).unwrap();
        desk.wait(&windows);
        windows.hide(&desk, "settings");
        assert!(desk.in_dock.get(), "setup is still open");

        windows.close(&desk, "onboarding");
        assert!(!desk.in_dock.get());

        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        assert!(desk.in_dock.get());
        desk.press_close(&windows, "settings");
        assert!(!desk.in_dock.get());
    }

    #[test]
    fn closing_the_last_dock_window_with_its_button_takes_the_app_out_of_the_dock() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &SETUP, true, ()).unwrap();
        windows.page_ready(&desk, "onboarding");
        assert!(desk.in_dock.get());

        desk.press_close(&windows, "onboarding");
        assert!(!desk.in_dock.get());
    }

    #[test]
    fn a_window_asked_for_while_it_is_being_built_ahead_shows_once_that_build_has_drawn() {
        let windows = Lifecycle::new();
        let desk = Desk::default();
        // Opened from elsewhere before the build has made a window.
        desk.as_the_next_build_starts(|desk| windows.open(desk, &SETTINGS, true, ()).unwrap());
        windows.open(&desk, &SETTINGS, false, ()).unwrap();
        assert_eq!(desk.builds.get(), 1);
        assert!(!desk.seen("settings"));

        windows.page_ready(&desk, "settings");
        assert!(desk.seen("settings"));
        assert!(desk.has_focus("settings"));
    }

    #[test]
    fn a_window_hidden_again_while_it_is_being_built_stays_hidden() {
        let windows = Lifecycle::new();
        let desk = Desk::default();
        desk.as_the_next_build_starts(|desk| windows.hide(desk, "settings"));
        windows.open(&desk, &SETTINGS, true, ()).unwrap();
        windows.page_ready(&desk, "settings");
        desk.wait(&windows);
        assert_eq!(desk.visible("settings"), Some(false));
    }

    #[test]
    fn a_failed_build_leaves_nothing_behind() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        desk.broken.set(true);
        assert!(windows.open(&desk, &SETUP, true, ()).is_err());
        assert!(!desk.exists("onboarding"));

        windows.open(&desk, &SETUP, true, ()).unwrap();
        windows.page_ready(&desk, "onboarding");
        assert!(desk.seen("onboarding"));
    }

    #[test]
    fn a_fallback_set_for_an_earlier_window_leaves_the_next_one_under_its_label_alone() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &NOTE, true, ()).unwrap();
        let earlier = std::mem::take(&mut *desk.fallbacks.borrow_mut());
        windows.close(&desk, "note-1");
        desk.settle(&windows);

        // Reopened, and still drawing unseen when the first window's fallback fires.
        windows.open(&desk, &NOTE, true, ()).unwrap();
        for (label, generation) in earlier {
            windows.fallback(&desk, &label, generation);
        }
        assert!(!desk.seen("note-1"));

        windows.page_ready(&desk, "note-1");
        assert!(desk.seen("note-1"));
    }

    #[test]
    fn a_window_reopened_before_the_last_one_is_known_gone_keeps_its_own_record() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.open(&desk, &NOTE, true, ()).unwrap();
        windows.close(&desk, "note-1");

        // The first window's going is only heard of after the second is built.
        windows.open(&desk, &NOTE, true, ()).unwrap();
        desk.settle(&windows);
        windows.page_ready(&desk, "note-1");
        assert!(desk.seen("note-1"));
        assert!(desk.has_focus("note-1"));
    }

    #[test]
    fn a_page_that_draws_before_its_window_is_finished_is_shown_and_not_hidden_again() {
        let windows = Lifecycle::new();
        let desk = Desk::default();
        desk.once_the_next_window_exists(|desk| windows.page_ready(desk, "onboarding"));
        windows.open(&desk, &SETUP, true, ()).unwrap();
        assert!(desk.seen("onboarding"));
        assert!(desk.has_focus("onboarding"));
        assert!(desk.fallbacks.borrow().is_empty());
    }

    #[test]
    fn a_report_from_a_window_that_is_not_an_app_window_does_nothing() {
        let (windows, desk) = (Lifecycle::new(), Desk::default());
        windows.page_ready(&desk, "update");
        assert!(!desk.exists("update"));
        assert!(desk.focused.borrow().is_none());
    }
}
