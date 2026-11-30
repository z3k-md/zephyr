//! What happens to the bar, and when: drawn unseen at startup, shown or focused by a summon,
//! hidden on Esc or when it loses focus, and kept up while a summon, a move or a drag has the
//! focus changing hands. Nothing here touches a window. What happens goes in as an [`Event`],
//! and what to do about it comes out as [`Effect`]s, in the order to do them; `native` does
//! them to the real window, and the tests to a made-up one.

use std::time::Duration;

/// How long after a summon a focus loss is ignored: the window takes a moment to get the
/// keyboard, and loses it on the way.
pub const SUMMON_SETTLES: Duration = Duration::from_millis(350);
/// How long after a move a focus loss is ignored: a drop hands the focus around too.
pub const MOVE_SETTLES: Duration = Duration::from_millis(400);
/// How long the bar's moves must stop before its place is saved.
pub const SAVE_AFTER: Duration = Duration::from_millis(300);
/// How long after a drop the bar's moves still count as the user's.
pub const DRAG_ENDS: Duration = Duration::from_millis(500);
// Longer than the save's wait, so the drop's own position is still saved.
const _: () = assert!(DRAG_ENDS.as_millis() > SAVE_AFTER.as_millis());
/// How long the bar's page gets to paint the list it drew again, before the window drawn
/// unseen at startup is put away.
pub const REDRAW_PAINTS: Duration = Duration::from_millis(300);
/// How long the bar's page has to report its first paint before the window drawn unseen at
/// startup is put away regardless.
pub const GIVE_UP: Duration = Duration::from_secs(5);

/// Something that happened to the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Startup: the window is to go on screen unseen, so its page paints before the first
    /// summon.
    DrawnUnseen,
    /// The bar's page has painted its first frame.
    PagePainted,
    /// The apps are found, or the wait for them is over.
    AppsFound,
    /// The bar was asked for. `on_screen` is what the system says of its window right now.
    Summon { on_screen: bool },
    /// The summon shortcut: opens the bar, or closes one that is up.
    Toggle { on_screen: bool },
    /// The bar is done with: a row ran, or something needs it out of the way.
    Hide,
    /// Esc: the bar goes, and the app that was in front gets the keyboard back.
    Dismiss,
    /// The window lost the keyboard.
    FocusLost,
    /// macOS: the user switched desktops.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    SpaceChanged { on_screen: bool },
    /// The user began moving the bar.
    DragStarted,
    /// The move ended.
    Dropped,
    /// The system moves the window from here, and won't say when it stops.
    #[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
    DragLeftToSystem,
    /// A file is being dragged out of the bar.
    DragOutStarted,
    /// The drag out ended: dropped somewhere, or cancelled.
    DragOutEnded { dropped: bool },
    /// The window is somewhere new.
    Moved { x: i32, y: i32 },
    /// A timer set by [`Effect::Start`] ran out. `id` is the one it was set with.
    Timer { timer: Timer, id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timer {
    /// Ends the wait after a summon or a move, so a focus loss hides the bar again.
    Settle,
    /// Ends a drag after its drop.
    EndDrag,
    /// Saves where a drag left the bar.
    Save,
    /// Puts the window drawn unseen at startup away, once its page has painted.
    PutAway,
    /// The same, for a page that never said it had.
    GiveUp,
}

impl Timer {
    const KINDS: usize = Timer::GiveUp as usize + 1;
}

/// A point in a summon that a feature can ask to hear of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// Before the bar takes the front.
    Before,
    /// The bar is up; its page hasn't heard yet.
    Up,
    /// The bar's page has been told.
    Told,
}

/// Which summons something that asked to hear of them is told about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Summons {
    /// Every one, whether it opens the bar or finds it already up.
    Every,
    /// Only one that opens the bar.
    Opening,
}

/// Whatever asked to hear of a summon, in the order it asked.
pub struct Listeners<F>(Vec<(Moment, Summons, F)>);

impl<F: Copy> Listeners<F> {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    pub fn add(&mut self, at: Moment, which: Summons, listener: F) {
        self.0.push((at, which, listener));
    }

    /// Who is told at this moment of a summon, in the order they asked. `opened` is false
    /// for a summon that found the bar already up.
    pub fn told(&self, at: Moment, opened: bool) -> Vec<F> {
        self.0
            .iter()
            .filter(|(when, which, _)| *when == at && (opened || *which == Summons::Every))
            .map(|(_, _, listener)| *listener)
            .collect()
    }
}

/// What the bar's page is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// The bar was summoned.
    Shown,
    /// The bar was summoned while it was already up.
    Focus,
    Hidden,
    /// The apps are found, so the first list can be drawn again.
    Redraw,
}

/// Something to do to the bar's window, or on its behalf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Call whatever asked to hear of a summon at this moment. `opened` is false for a
    /// summon that found the bar already up.
    Notify {
        at: Moment,
        opened: bool,
    },
    /// Put the window on screen unseen, so its page paints.
    DrawUnseen,
    /// Make the window drawn unseen seeable, where it is.
    FinishUnseen,
    /// Take the window drawn unseen back off screen.
    PutAway,
    /// Wait for the apps to be found, then send [`Event::AppsFound`].
    AwaitApps,
    /// macOS: remember the app in front, which gets the keyboard back on a dismiss.
    RememberFront,
    /// macOS: give the keyboard back to the app that was in front.
    RestoreFront,
    /// Put the bar where it opens.
    Place,
    /// Show the window and give it the keyboard.
    Show,
    Hide,
    Tell(Told),
    /// Send [`Event::Timer`] with this `id` once `after` has passed. An earlier one of its
    /// kind may still come in; the bar ignores it.
    Start {
        timer: Timer,
        id: u64,
        after: Duration,
    },
    /// Remember where the user left the bar.
    Save {
        x: i32,
        y: i32,
    },
}

/// Where the window is, as far as the bar has been told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Window {
    Hidden,
    /// On screen but not seeable, at startup, so its page paints.
    Unseen,
    Shown,
}

pub struct Bar {
    window: Window,
    /// A summon, a move or a drag has the focus changing hands, so losing it doesn't hide
    /// the bar.
    held: bool,
    /// The user is moving the bar, so where it goes is theirs to remember, unlike the moves
    /// the app makes itself.
    dragging: bool,
    /// The drag's last move, until it is saved.
    moved_to: Option<(i32, i32)>,
    /// How many timers have been set, which numbers the next one.
    timers_set: u64,
    /// The latest setting of each kind of timer, while it waits. Only that one counts when
    /// it runs out: an earlier setting, or one dropped since, is ignored.
    waiting: [Option<u64>; Timer::KINDS],
}

impl Bar {
    pub const fn new() -> Self {
        Self {
            window: Window::Hidden,
            held: false,
            dragging: false,
            moved_to: None,
            timers_set: 0,
            waiting: [None; Timer::KINDS],
        }
    }

    /// Whether the bar is open: summoned, and not hidden since.
    pub fn is_open(&self) -> bool {
        self.window == Window::Shown
    }

    /// Whether the user is moving the bar.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn dragging(&self) -> bool {
        self.dragging
    }

    /// Takes in what happened, and says what to do about it, in order.
    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::DrawnUnseen => {
                self.window = Window::Unseen;
                vec![Effect::DrawUnseen, self.start(Timer::GiveUp, GIVE_UP)]
            }
            // Its first list can predate the app scan, so once that's done it draws the list
            // again, and gets a moment longer for that to paint.
            Event::PagePainted if self.window == Window::Unseen => vec![Effect::AwaitApps],
            Event::PagePainted => Vec::new(),
            Event::AppsFound => vec![
                Effect::Tell(Told::Redraw),
                self.start(Timer::PutAway, REDRAW_PAINTS),
            ],
            Event::Summon { on_screen } => self.summon(on_screen),
            Event::Toggle { on_screen } if self.seen(on_screen) => self.dismiss(),
            Event::Toggle { on_screen } => self.summon(on_screen),
            Event::Hide => self.hide(),
            Event::Dismiss => self.dismiss(),
            // The one rule for a focus loss: it hides the bar unless something has the
            // focus changing hands.
            Event::FocusLost if self.held => Vec::new(),
            Event::FocusLost => self.hide(),
            // Whatever the system has on screen goes, a window still drawing unseen included.
            Event::SpaceChanged { on_screen: true } => self.hide(),
            Event::SpaceChanged { on_screen: false } => Vec::new(),
            Event::DragStarted => {
                self.dragging = true;
                // The move hands the focus around until it's over. A settle already waiting
                // isn't dropped: it still ends the hold when it runs out.
                self.held = true;
                // A drop from just before settling late doesn't end this drag.
                self.cancel(Timer::EndDrag);
                Vec::new()
            }
            // Once the drop's last move is saved, later moves are the app's (re-centering a
            // wider view), not the user's.
            Event::Dropped => vec![
                self.start(Timer::Settle, MOVE_SETTLES),
                self.start(Timer::EndDrag, DRAG_ENDS),
            ],
            Event::DragLeftToSystem => vec![self.start(Timer::Settle, MOVE_SETTLES)],
            // The focus goes wherever the file is dropped.
            Event::DragOutStarted => {
                self.held = true;
                Vec::new()
            }
            // Dropped, the file went somewhere and the bar goes too. Cancelled, it stays.
            Event::DragOutEnded { dropped: true } => {
                self.held = false;
                self.hide()
            }
            Event::DragOutEnded { dropped: false } => {
                vec![self.start(Timer::Settle, MOVE_SETTLES)]
            }
            Event::Moved { x, y } if self.dragging => {
                self.moved_to = Some((x, y));
                vec![self.start(Timer::Save, SAVE_AFTER)]
            }
            Event::Moved { .. } => Vec::new(),
            Event::Timer { timer, id } if self.due(timer, id) => self.ran_out(timer),
            Event::Timer { .. } => Vec::new(),
        }
    }

    /// Sets a timer, in place of any of its kind still waiting.
    fn start(&mut self, timer: Timer, after: Duration) -> Effect {
        self.timers_set += 1;
        let id = self.timers_set;
        self.waiting[timer as usize] = Some(id);
        Effect::Start { timer, id, after }
    }

    /// Drops the timer of this kind that is waiting, if one is.
    fn cancel(&mut self, timer: Timer) {
        self.waiting[timer as usize] = None;
    }

    /// Whether a timer that ran out is the one still being waited for, which it then stops
    /// being.
    fn due(&mut self, timer: Timer, id: u64) -> bool {
        let due = self.waiting[timer as usize] == Some(id);
        if due {
            self.waiting[timer as usize] = None;
        }
        due
    }

    fn ran_out(&mut self, timer: Timer) -> Vec<Effect> {
        match timer {
            Timer::Settle => {
                self.held = false;
                Vec::new()
            }
            Timer::EndDrag => {
                self.dragging = false;
                Vec::new()
            }
            Timer::Save => self
                .moved_to
                .take()
                .map(|(x, y)| Effect::Save { x, y })
                .into_iter()
                .collect(),
            Timer::PutAway | Timer::GiveUp => self.put_away(),
        }
    }

    /// Whether a person can see the bar. The system has the last word on what is on screen;
    /// a window still drawing unseen counts as hidden.
    fn seen(&self, on_screen: bool) -> bool {
        self.window != Window::Unseen && on_screen
    }

    /// Shows the bar where it opens, or gives the keyboard back to one that is already up.
    fn summon(&mut self, on_screen: bool) -> Vec<Effect> {
        let opened = !self.seen(on_screen);
        let mut effects = vec![Effect::Notify {
            at: Moment::Before,
            opened,
        }];
        if self.window == Window::Unseen {
            effects.push(Effect::FinishUnseen);
        }
        // This summon's own wait replaces whichever was running.
        self.cancel(Timer::Settle);
        self.held = true;
        if opened {
            // From here the window's moves are the app's own, starting with where it opens.
            self.dragging = false;
            effects.extend([Effect::RememberFront, Effect::Place]);
        }
        effects.push(Effect::Show);
        self.window = Window::Shown;
        effects.extend([
            Effect::Notify {
                at: Moment::Up,
                opened,
            },
            Effect::Tell(if opened { Told::Shown } else { Told::Focus }),
            Effect::Notify {
                at: Moment::Told,
                opened,
            },
            self.start(Timer::Settle, SUMMON_SETTLES),
        ]);
        effects
    }

    /// Hides the window and tells its page, whatever the bar was doing: one already hidden
    /// is hidden and its page told again. Hiding only pauses what the page was doing; an
    /// answer keeps streaming for when it's opened again.
    fn hide(&mut self) -> Vec<Effect> {
        if self.window == Window::Shown {
            self.window = Window::Hidden;
        }
        vec![Effect::Hide, Effect::Tell(Told::Hidden)]
    }

    fn dismiss(&mut self) -> Vec<Effect> {
        let mut effects = self.hide();
        effects.push(Effect::RestoreFront);
        effects
    }

    /// Takes the window drawn unseen at startup back off screen, unless a summon got there
    /// first.
    fn put_away(&mut self) -> Vec<Effect> {
        if self.window != Window::Unseen {
            return Vec::new();
        }
        self.window = Window::Hidden;
        vec![Effect::PutAway]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up desktop with the bar's window on it: what the system would say of the
    /// window, what a person and the bar's page would have seen, and a clock for the timers.
    struct Desk {
        bar: Bar,
        /// What the system says: an unseen window counts as on screen.
        on_screen: bool,
        unseen: bool,
        has_keyboard: bool,
        /// Milliseconds since the desk was made.
        now: u64,
        /// Every timer still to run out, as asked for: its kind, its id, and when.
        timers: Vec<(Timer, u64, u64)>,
        told: Vec<Told>,
        /// What asked to hear of a summon, by name.
        listeners: Listeners<&'static str>,
        /// Who heard of a summon, with "shown" and "told" where the window showed and its
        /// page was told.
        heard: Vec<&'static str>,
        placed: u32,
        saved: Vec<(i32, i32)>,
        front_remembered: u32,
        front_restored: u32,
        awaiting_apps: bool,
    }

    impl Desk {
        fn new() -> Self {
            Self {
                bar: Bar::new(),
                on_screen: false,
                unseen: false,
                has_keyboard: false,
                now: 0,
                timers: Vec::new(),
                told: Vec::new(),
                listeners: Listeners::new(),
                heard: Vec::new(),
                placed: 0,
                saved: Vec::new(),
                front_remembered: 0,
                front_restored: 0,
                awaiting_apps: false,
            }
        }

        /// A desk whose bar was summoned long enough ago to have settled.
        fn with_the_bar_up() -> Self {
            let mut desk = Self::new();
            desk.summon();
            desk.wait(1000);
            desk
        }

        /// Hands the bar an event and does what it says. A window hidden while it has the
        /// keyboard loses it, which the bar hears next, as it would from the system.
        fn send(&mut self, event: Event) -> Vec<Effect> {
            let effects = self.bar.handle(event);
            let mut lost_keyboard = false;
            for effect in &effects {
                match *effect {
                    Effect::Notify { at, opened } => {
                        self.heard.extend(self.listeners.told(at, opened));
                    }
                    Effect::DrawUnseen => {
                        self.on_screen = true;
                        self.unseen = true;
                    }
                    Effect::FinishUnseen => self.unseen = false,
                    Effect::PutAway => {
                        self.on_screen = false;
                        self.unseen = false;
                    }
                    Effect::AwaitApps => self.awaiting_apps = true,
                    Effect::RememberFront => self.front_remembered += 1,
                    Effect::RestoreFront => self.front_restored += 1,
                    Effect::Place => self.placed += 1,
                    Effect::Show => {
                        self.on_screen = true;
                        self.has_keyboard = true;
                        self.heard.push("shown");
                    }
                    Effect::Hide => {
                        self.on_screen = false;
                        lost_keyboard |= std::mem::take(&mut self.has_keyboard);
                    }
                    Effect::Tell(told) => {
                        self.told.push(told);
                        if matches!(told, Told::Shown | Told::Focus) {
                            self.heard.push("told");
                        }
                    }
                    Effect::Start { timer, id, after } => {
                        let at = self.now + after.as_millis() as u64;
                        self.timers.push((timer, id, at));
                    }
                    Effect::Save { x, y } => self.saved.push((x, y)),
                }
            }
            if lost_keyboard {
                self.send(Event::FocusLost);
            }
            effects
        }

        /// Time passes, and the bar hears of each timer that runs out in it, soonest first:
        /// every one that was asked for, whether or not the bar still wants it.
        fn wait(&mut self, ms: u64) {
            let until = self.now + ms;
            while let Some(&(timer, id, at)) = self
                .timers
                .iter()
                .filter(|(_, _, at)| *at <= until)
                .min_by_key(|(_, id, at)| (*at, *id))
            {
                self.timers.retain(|(_, other, _)| *other != id);
                self.now = at;
                self.send(Event::Timer { timer, id });
            }
            self.now = until;
        }

        fn summon(&mut self) -> Vec<Effect> {
            self.send(Event::Summon {
                on_screen: self.on_screen,
            })
        }

        fn press_the_shortcut(&mut self) -> Vec<Effect> {
            self.send(Event::Toggle {
                on_screen: self.on_screen,
            })
        }

        /// The person clicks into another app.
        fn click_away(&mut self) {
            self.has_keyboard = false;
            self.send(Event::FocusLost);
        }

        fn switch_desktops(&mut self) {
            self.send(Event::SpaceChanged {
                on_screen: self.on_screen,
            });
        }

        fn move_to(&mut self, x: i32, y: i32) {
            self.send(Event::Moved { x, y });
        }

        /// Whether a person can see the bar.
        fn seen(&self) -> bool {
            self.on_screen && !self.unseen
        }

        /// The bar is up, and says so.
        fn up(&self) -> bool {
            self.seen() && self.bar.is_open()
        }

        /// The bar is gone, and says so.
        fn gone(&self) -> bool {
            !self.on_screen && !self.bar.is_open()
        }
    }

    /// What the bar said to do, with each timer's id left out: it only tells one setting of
    /// a timer from the next.
    fn plan(effects: Vec<Effect>) -> Vec<Effect> {
        let without_id = |effect| match effect {
            Effect::Start { timer, after, .. } => start(timer, after),
            other => other,
        };
        effects.into_iter().map(without_id).collect()
    }

    fn start(timer: Timer, after: Duration) -> Effect {
        Effect::Start {
            timer,
            id: 0,
            after,
        }
    }

    fn notify(at: Moment, opened: bool) -> Effect {
        Effect::Notify { at, opened }
    }

    #[test]
    fn a_summon_places_the_bar_shows_it_and_tells_its_page_in_that_order() {
        let mut desk = Desk::new();
        assert_eq!(
            plan(desk.summon()),
            [
                notify(Moment::Before, true),
                Effect::RememberFront,
                Effect::Place,
                Effect::Show,
                notify(Moment::Up, true),
                Effect::Tell(Told::Shown),
                notify(Moment::Told, true),
                start(Timer::Settle, SUMMON_SETTLES),
            ]
        );
        assert!(desk.up());
        assert!(desk.has_keyboard);
    }

    #[test]
    fn a_second_summon_while_shown_focuses_instead_of_showing_again() {
        let mut desk = Desk::with_the_bar_up();
        // The keyboard went elsewhere without the bar hiding, as it can during a hold.
        desk.has_keyboard = false;
        assert_eq!(
            plan(desk.summon()),
            [
                notify(Moment::Before, false),
                Effect::Show,
                notify(Moment::Up, false),
                Effect::Tell(Told::Focus),
                notify(Moment::Told, false),
                start(Timer::Settle, SUMMON_SETTLES),
            ]
        );
        assert!(desk.up());
        assert!(desk.has_keyboard);
        assert_eq!(desk.placed, 1, "it stays where it is");
        assert_eq!(
            desk.front_remembered, 1,
            "the app in front is still the first one"
        );
        assert_eq!(desk.told, [Told::Shown, Told::Focus]);
    }

    #[test]
    fn what_asked_to_hear_of_a_summon_hears_at_its_moment_in_the_order_it_asked() {
        let mut desk = Desk::new();
        let listeners = [
            (Moment::Told, Summons::Opening, "updates"),
            (Moment::Before, Summons::Every, "open windows"),
            (Moment::Up, Summons::Opening, "readings"),
            (Moment::Before, Summons::Every, "apps"),
            (Moment::Up, Summons::Every, "now playing"),
            (Moment::Up, Summons::Opening, "calendar"),
        ];
        for (at, which, name) in listeners {
            desk.listeners.add(at, which, name);
        }

        desk.summon();
        assert_eq!(
            desk.heard,
            [
                "open windows",
                "apps",
                "shown",
                "readings",
                "now playing",
                "calendar",
                "told",
                "updates"
            ]
        );

        // A summon that finds the bar up is heard of only by what asked for every one.
        desk.heard.clear();
        desk.summon();
        assert_eq!(
            desk.heard,
            ["open windows", "apps", "shown", "now playing", "told"]
        );

        // Hidden and opened again, it is an opening once more.
        desk.send(Event::Dismiss);
        desk.heard.clear();
        desk.summon();
        assert_eq!(desk.heard.len(), 8);
    }

    #[test]
    fn a_focus_loss_hides_the_bar() {
        let mut desk = Desk::with_the_bar_up();
        desk.click_away();
        assert!(desk.gone());
        assert_eq!(desk.told, [Told::Shown, Told::Hidden]);
        assert_eq!(
            desk.front_restored, 0,
            "the app clicked into keeps the keyboard"
        );
    }

    #[test]
    fn a_focus_loss_right_after_a_summon_is_ignored_until_the_summon_has_settled() {
        let mut desk = Desk::new();
        desk.summon();
        desk.wait(349);
        desk.click_away();
        assert!(desk.up());

        desk.wait(1);
        desk.click_away();
        assert!(desk.gone());
    }

    #[test]
    fn a_summon_while_another_settles_waits_afresh() {
        let mut desk = Desk::new();
        desk.summon();
        desk.wait(300);
        desk.summon();
        // The first summon's wait would have ended by now.
        desk.wait(349);
        desk.click_away();
        assert!(desk.up());

        desk.wait(1);
        desk.click_away();
        assert!(desk.gone());
    }

    #[test]
    fn a_focus_loss_while_dragging_does_not_hide() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragStarted);
        desk.click_away();
        assert!(desk.up());

        // However long the drag goes on.
        desk.wait(60_000);
        desk.click_away();
        assert!(desk.up());
    }

    #[test]
    fn a_focus_loss_in_the_settle_window_after_a_move_does_not_hide() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragStarted);
        desk.wait(2000);
        desk.send(Event::Dropped);
        desk.wait(399);
        desk.click_away();
        assert!(desk.up());

        desk.wait(1);
        desk.click_away();
        assert!(desk.gone());
    }

    #[test]
    fn a_drag_begun_while_a_summon_settles_is_let_go_when_that_wait_ends() {
        let mut desk = Desk::new();
        desk.summon();
        desk.wait(100);
        desk.send(Event::DragStarted);
        desk.wait(249);
        desk.click_away();
        assert!(desk.up());

        // The summon's wait runs out mid-drag, and takes the drag's hold with it.
        desk.wait(1);
        desk.click_away();
        assert!(desk.gone());
    }

    #[test]
    fn a_drag_begun_while_the_last_move_settles_is_let_go_when_that_wait_ends() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragStarted);
        desk.send(Event::Dropped);
        desk.wait(200);
        desk.send(Event::DragStarted);
        desk.wait(200);
        desk.click_away();
        assert!(desk.gone());
    }

    #[test]
    fn esc_hides_at_once_and_hands_the_keyboard_back() {
        let mut desk = Desk::new();
        desk.summon();
        // Still settling, and mid-drag too: neither keeps the bar up.
        desk.send(Event::DragStarted);
        assert_eq!(
            desk.send(Event::Dismiss),
            [
                Effect::Hide,
                Effect::Tell(Told::Hidden),
                Effect::RestoreFront
            ]
        );
        assert!(desk.gone());
    }

    #[test]
    fn hiding_gives_no_keyboard_back() {
        let mut desk = Desk::with_the_bar_up();
        assert_eq!(
            desk.send(Event::Hide),
            [Effect::Hide, Effect::Tell(Told::Hidden)]
        );
        assert!(desk.gone());
        assert_eq!(desk.front_restored, 0);
    }

    #[test]
    fn the_page_is_told_twice_when_a_settled_bar_is_hidden() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::Hide);
        // Once for the hide, and once for the focus loss the hide causes.
        assert_eq!(desk.told, [Told::Shown, Told::Hidden, Told::Hidden]);

        // During a hold the focus loss is ignored, so only once.
        let mut desk = Desk::new();
        desk.summon();
        desk.send(Event::Hide);
        assert_eq!(desk.told, [Told::Shown, Told::Hidden]);
    }

    #[test]
    fn a_bar_that_is_already_hidden_is_hidden_and_its_page_told_again() {
        let mut desk = Desk::new();
        assert_eq!(
            desk.send(Event::Hide),
            [Effect::Hide, Effect::Tell(Told::Hidden)]
        );
        assert_eq!(
            desk.send(Event::FocusLost),
            [Effect::Hide, Effect::Tell(Told::Hidden)]
        );
        assert!(desk.gone());
    }

    #[test]
    fn the_summon_shortcut_opens_the_bar_and_closes_it_like_esc() {
        let mut desk = Desk::new();
        desk.press_the_shortcut();
        assert!(desk.up());
        assert_eq!(desk.told, [Told::Shown]);

        desk.wait(1000);
        let effects = desk.press_the_shortcut();
        assert!(desk.gone());
        assert_eq!(effects.last(), Some(&Effect::RestoreFront));

        desk.press_the_shortcut();
        assert!(desk.up());
        assert_eq!(desk.placed, 2);
    }

    #[test]
    fn the_shortcut_goes_by_what_the_system_has_on_screen() {
        // Up as far as the bar knows, but the system says the window isn't there.
        let mut desk = Desk::with_the_bar_up();
        desk.on_screen = false;
        desk.press_the_shortcut();
        assert!(desk.up());
        assert_eq!(desk.told, [Told::Shown, Told::Shown]);
        assert_eq!(desk.placed, 2);
    }

    #[test]
    fn a_bar_still_drawing_unseen_counts_as_hidden() {
        let mut desk = Desk::new();
        desk.send(Event::DrawnUnseen);
        assert!(desk.on_screen);
        assert!(!desk.seen());
        assert!(!desk.bar.is_open());

        // The shortcut opens it rather than closing it, and it is made seeable first.
        let effects = desk.press_the_shortcut();
        assert_eq!(
            effects[..5],
            [
                notify(Moment::Before, true),
                Effect::FinishUnseen,
                Effect::RememberFront,
                Effect::Place,
                Effect::Show,
            ]
        );
        assert!(desk.up());
        assert_eq!(desk.told, [Told::Shown]);
    }

    #[test]
    fn the_bar_drawn_unseen_is_put_away_once_its_page_has_drawn_the_apps() {
        let mut desk = Desk::new();
        assert_eq!(
            plan(desk.send(Event::DrawnUnseen)),
            [Effect::DrawUnseen, start(Timer::GiveUp, GIVE_UP)]
        );
        desk.wait(800);
        desk.send(Event::PagePainted);
        assert!(desk.awaiting_apps);

        desk.wait(400);
        desk.send(Event::AppsFound);
        assert_eq!(desk.told, [Told::Redraw]);
        desk.wait(299);
        assert!(desk.on_screen);

        desk.wait(1);
        assert!(desk.gone());
        assert!(!desk.unseen);

        // The first summon then shows a window that isn't being drawn unseen any more.
        assert!(!desk.summon().contains(&Effect::FinishUnseen));
        assert!(desk.up());
    }

    #[test]
    fn a_page_that_never_reports_in_is_put_away_after_five_seconds() {
        let mut desk = Desk::new();
        desk.send(Event::DrawnUnseen);
        desk.wait(4999);
        assert!(desk.on_screen);

        desk.wait(1);
        assert!(desk.gone());
        assert!(!desk.awaiting_apps);
    }

    #[test]
    fn a_bar_summoned_while_it_draws_unseen_is_not_put_away_afterwards() {
        // Summoned before its page reported in.
        let mut desk = Desk::new();
        desk.send(Event::DrawnUnseen);
        desk.summon();
        assert!(desk.send(Event::PagePainted).is_empty());
        desk.wait(10_000);
        assert!(desk.up());

        // Summoned while the apps were still being found: the list is still drawn again.
        let mut desk = Desk::new();
        desk.send(Event::DrawnUnseen);
        desk.send(Event::PagePainted);
        desk.summon();
        desk.send(Event::AppsFound);
        desk.wait(10_000);
        assert!(desk.up());
        assert_eq!(desk.told, [Told::Shown, Told::Redraw]);
    }

    #[test]
    fn a_drag_out_of_the_bar_keeps_it_up_until_the_drop_hides_it() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragOutStarted);
        desk.click_away();
        assert!(desk.up());

        desk.send(Event::DragOutEnded { dropped: true });
        assert!(desk.gone());
    }

    #[test]
    fn a_cancelled_drag_out_keeps_the_bar_and_lets_the_focus_settle() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragOutStarted);
        desk.click_away();
        desk.send(Event::DragOutEnded { dropped: false });
        desk.wait(399);
        desk.click_away();
        assert!(desk.up());

        desk.wait(1);
        desk.click_away();
        assert!(desk.gone());
    }

    #[test]
    fn only_the_moves_of_a_drag_are_remembered_once_they_stop() {
        let mut desk = Desk::new();
        desk.summon();
        // Where it opens is the app's doing.
        desk.move_to(620, 180);
        desk.wait(1000);
        assert!(desk.saved.is_empty());

        desk.send(Event::DragStarted);
        for x in 0..50 {
            desk.move_to(600 + x, 200);
            desk.wait(16);
        }
        assert!(desk.saved.is_empty());
        desk.wait(283);
        assert!(desk.saved.is_empty());
        desk.wait(1);
        assert_eq!(desk.saved, [(649, 200)]);
    }

    #[test]
    fn the_move_a_drop_makes_is_remembered_and_the_moves_the_app_makes_after_it_are_not() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragStarted);
        desk.move_to(300, 300);
        desk.send(Event::Dropped);
        // The drop lands on a guide a moment later.
        desk.wait(20);
        desk.move_to(310, 293);
        desk.wait(479);
        assert_eq!(desk.saved, [(310, 293)]);

        // The drag is over half a second after the drop: a wider view re-centering isn't
        // the user's move.
        desk.wait(1);
        desk.move_to(210, 293);
        desk.wait(1000);
        assert_eq!(desk.saved, [(310, 293)]);
    }

    #[test]
    fn a_drag_begun_soon_after_a_drop_is_not_ended_by_that_drop() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragStarted);
        desk.send(Event::Dropped);
        desk.wait(400);
        desk.send(Event::DragStarted);
        // The first drop's half second is long over.
        desk.wait(5000);
        desk.move_to(40, 50);
        desk.wait(300);
        assert_eq!(desk.saved, [(40, 50)]);
    }

    #[test]
    fn a_bar_opened_again_stops_remembering_moves() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragStarted);
        desk.send(Event::Dropped);
        desk.send(Event::Dismiss);
        desk.wait(100);
        // Opened again within the drop's half second: where it opens isn't a drag's move.
        desk.summon();
        desk.move_to(620, 180);
        desk.wait(1000);
        assert!(desk.saved.is_empty());
    }

    #[test]
    fn a_move_left_to_the_system_settles_at_once_and_stays_a_drag() {
        let mut desk = Desk::with_the_bar_up();
        desk.send(Event::DragStarted);
        desk.send(Event::DragLeftToSystem);
        desk.wait(399);
        desk.click_away();
        assert!(desk.up());

        // Nothing says when the move stops, so its moves go on being remembered.
        desk.wait(60_000);
        desk.move_to(7, 9);
        desk.wait(300);
        assert_eq!(desk.saved, [(7, 9)]);
        desk.click_away();
        assert!(desk.gone());
    }

    #[test]
    fn switching_desktops_hides_whatever_is_on_screen() {
        // Even a bar that has only just been summoned.
        let mut desk = Desk::new();
        desk.summon();
        desk.switch_desktops();
        assert!(desk.gone());
        assert_eq!(desk.front_restored, 0);

        // A hidden bar's page hears nothing.
        desk.wait(1000);
        desk.switch_desktops();
        assert_eq!(desk.told, [Told::Shown, Told::Hidden]);

        // A window still drawing unseen is on screen as far as the system goes, so it is
        // hidden as well, though the bar still has it down as drawing.
        let mut desk = Desk::new();
        desk.send(Event::DrawnUnseen);
        desk.switch_desktops();
        assert!(!desk.on_screen);
        assert_eq!(desk.told, [Told::Hidden]);
        assert!(desk.summon().contains(&Effect::FinishUnseen));
    }
}
