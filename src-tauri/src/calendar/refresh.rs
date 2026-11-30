//! When each feed is fetched, and what the agenda holds.
//!
//! A feed is fetched when it is new, and again once its copy is five minutes old. One that
//! fails is tried again after 30 seconds, then one, two and five minutes, and a summon does
//! not shorten that wait. A failed fetch keeps the events the feed last loaded.
//!
//! The clock, the saved feeds, the fetch and the bar are reached through a [`Host`], so the
//! schedule can be run against a scripted one.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use super::{Agenda, Event, Feed, FeedStatus};

const FRESH_MS: u64 = 5 * 60 * 1000;
/// How long the loop sleeps when nothing wakes it.
const TICK: Duration = Duration::from_secs(15);
/// A feed keeps this many events, the first it is given.
const MAX_EVENTS: usize = 300;

/// What the refresh needs from the app around it.
pub(super) trait Host {
    /// Now, in ms since the epoch.
    fn now_ms(&self) -> u64;
    /// The feeds saved in Settings.
    fn feeds(&self) -> Vec<Feed>;
    /// A feed's events, or the error Settings shows beside it.
    fn fetch(&self, id: &str) -> Result<Vec<Event>, String>;
    /// Sends the agenda to the bar.
    fn emit(&self, agenda: &Agenda);
}

struct FeedMem {
    id: String,
    name: String,
    color: String,
    order: u32,
    updated_at: u64,
    error: String,
    failures: u32,
    tried_at: u64,
    events: Vec<Event>,
}

struct Shared {
    feeds: Vec<FeedMem>,
    /// Bumped when settings change, so a refresh that lands mid-fetch is not missed.
    generation: u64,
    /// The bar was summoned.
    summon: bool,
}

/// The feeds held in memory, and the loop that keeps them fresh.
pub(super) struct Refresher {
    shared: Mutex<Shared>,
    wake: Condvar,
}

/// What the loop does after a pass.
enum Next<'a> {
    /// Settings changed or the bar was summoned during the pass, so another follows at once.
    Again,
    /// Nothing is waiting. The loop sleeps on this lock until woken, or for one tick.
    Sleep(MutexGuard<'a, Shared>),
    /// The lock is poisoned.
    Stop,
}

impl Refresher {
    pub(super) fn new() -> Self {
        Self {
            shared: Mutex::new(Shared {
                feeds: Vec::new(),
                generation: 0,
                summon: false,
            }),
            wake: Condvar::new(),
        }
    }

    /// The events and feed statuses held in memory.
    pub(super) fn agenda(&self) -> Agenda {
        let Ok(guard) = self.shared.lock() else {
            return Agenda::default();
        };
        snapshot(&guard.feeds)
    }

    /// Settings changed: the loop reads the feed list again and fetches anything new.
    pub(super) fn settings_changed(&self) {
        self.nudge(|shared| shared.generation = shared.generation.wrapping_add(1));
    }

    /// The bar was summoned: the loop looks at the feeds now instead of at its next tick.
    pub(super) fn summoned(&self) {
        self.nudge(|shared| shared.summon = true);
    }

    fn nudge(&self, mark: impl FnOnce(&mut Shared)) {
        if let Ok(mut guard) = self.shared.lock() {
            mark(&mut guard);
            self.wake.notify_one();
        }
    }

    /// Keeps the feeds fresh for as long as the app runs.
    pub(super) fn run(&self, host: &impl Host) {
        loop {
            match self.pass(host) {
                Next::Again => {}
                Next::Sleep(guard) => {
                    let _ = self.wake.wait_timeout(guard, TICK);
                }
                Next::Stop => return,
            }
        }
    }

    /// One trip round the loop: takes up what changed in Settings, fetches the feeds that
    /// are due, and sends the bar the agenda if anything was fetched or the list changed.
    fn pass(&self, host: &impl Host) -> Next<'_> {
        let seen = {
            let Ok(guard) = self.shared.lock() else {
                return Next::Stop;
            };
            guard.generation
        };
        let settings = host.feeds();
        let now = host.now_ms();
        let (due, changed) = {
            let Ok(mut guard) = self.shared.lock() else {
                return Next::Stop;
            };
            guard.summon = false;
            let changed = reconcile(&mut guard.feeds, &settings);
            let due = guard
                .feeds
                .iter()
                .filter(|feed| should_fetch(feed, now))
                .map(|feed| feed.id.clone())
                .collect::<Vec<_>>();
            (due, changed)
        };
        if !due.is_empty() {
            let mut results = Vec::new();
            for id in &due {
                // A panic in one feed is that feed's error. The thread keeps refreshing the rest.
                let result = catch_unwind(AssertUnwindSafe(|| host.fetch(id)));
                let result = match result {
                    Ok(result) => result,
                    Err(_) => {
                        log::warn!("calendar feed panicked");
                        Err("Couldn't read this calendar".into())
                    }
                };
                results.push((id.clone(), result));
            }
            if let Ok(mut guard) = self.shared.lock() {
                let fetched = host.now_ms();
                for (id, result) in results {
                    apply_fetch(&mut guard.feeds, &id, result, fetched);
                }
            }
        }
        if !due.is_empty() || changed {
            host.emit(&self.agenda());
        }
        let Ok(guard) = self.shared.lock() else {
            return Next::Stop;
        };
        if guard.generation != seen || guard.summon {
            return Next::Again;
        }
        Next::Sleep(guard)
    }
}

/// A feed is fetched when it has never loaded, is older than five minutes, or last failed
/// and its backoff has passed. A summon does not skip the backoff.
fn should_fetch(feed: &FeedMem, now: u64) -> bool {
    if feed.failures > 0 && now.saturating_sub(feed.tried_at) < backoff_ms(feed.failures) {
        return false;
    }
    feed.updated_at == 0
        || now.saturating_sub(feed.updated_at) >= FRESH_MS
        || !feed.error.is_empty()
}

fn backoff_ms(failures: u32) -> u64 {
    match failures {
        0 | 1 => 30_000,
        2 => 60_000,
        3 => 120_000,
        _ => FRESH_MS,
    }
}

/// Drops removed feeds, copies names and colors, and adds feeds that are new.
/// True when the list the bar shows changed.
fn reconcile(mem: &mut Vec<FeedMem>, settings: &[Feed]) -> bool {
    let mut changed = false;
    let before = mem.len();
    mem.retain(|feed| settings.iter().any(|saved| saved.id == feed.id));
    changed |= mem.len() != before;
    for saved in settings {
        if let Some(feed) = mem.iter_mut().find(|feed| feed.id == saved.id) {
            if feed.name != saved.name || feed.color != saved.color || feed.order != saved.order {
                changed = true;
            }
            feed.name.clone_from(&saved.name);
            if feed.color != saved.color {
                feed.color.clone_from(&saved.color);
                for event in &mut feed.events {
                    event.color.clone_from(&saved.color);
                }
            }
            feed.order = saved.order;
        } else {
            changed = true;
            mem.push(FeedMem {
                id: saved.id.clone(),
                name: saved.name.clone(),
                color: saved.color.clone(),
                order: saved.order,
                updated_at: 0,
                error: String::new(),
                failures: 0,
                tried_at: 0,
                events: Vec::new(),
            });
        }
    }
    changed
}

fn apply_fetch(feeds: &mut [FeedMem], id: &str, result: Result<Vec<Event>, String>, fetched: u64) {
    let Some(feed) = feeds.iter_mut().find(|feed| feed.id == id) else {
        return;
    };
    feed.tried_at = fetched;
    match result {
        Ok(mut events) => {
            events.truncate(MAX_EVENTS);
            for event in &mut events {
                event.feed_id.clone_from(&feed.id);
                event.color.clone_from(&feed.color);
            }
            feed.events = events;
            feed.updated_at = fetched;
            feed.error.clear();
            feed.failures = 0;
        }
        Err(err) => {
            log::warn!("calendar {}: {err}", feed.name);
            feed.failures = feed.failures.saturating_add(1);
            feed.error = err;
        }
    }
}

fn snapshot(feeds: &[FeedMem]) -> Agenda {
    let mut feeds: Vec<&FeedMem> = feeds.iter().collect();
    feeds.sort_by_key(|feed| (feed.order, feed.name.as_str()));
    let mut events = Vec::new();
    let mut status = Vec::new();
    for feed in feeds {
        events.extend(feed.events.iter().cloned());
        status.push(FeedStatus {
            id: feed.id.clone(),
            name: feed.name.clone(),
            color: feed.color.clone(),
            order: feed.order,
            updated_at: feed.updated_at,
            error: feed.error.clone(),
        });
    }
    Agenda {
        events,
        feeds: status,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    use super::*;

    const SECOND: u64 = 1000;
    const MINUTE: u64 = 60 * SECOND;
    /// When every scenario starts. Not zero, which a feed reads as never loaded.
    const START: u64 = 1_800_000_000_000;

    /// What a feed's link serves.
    #[derive(Clone)]
    enum Served {
        Events(Vec<Event>),
        Error(String),
        Panic,
    }

    /// Something that happens while a fetch is under way.
    type Midway = Box<dyn FnOnce(&Rig)>;

    /// What the loop does after a pass.
    #[derive(Debug, PartialEq)]
    enum Step {
        Again,
        Sleep,
    }

    /// A refresher with a scripted clock, feed list and network.
    struct Rig {
        refresher: Refresher,
        now: Cell<u64>,
        saved: RefCell<Vec<Feed>>,
        served: RefCell<HashMap<String, Served>>,
        /// How long each fetch takes.
        fetch_ms: Cell<u64>,
        midway: RefCell<Option<Midway>>,
        /// Each fetch: the feed, and the seconds since the start.
        fetches: RefCell<Vec<(String, i64)>>,
        emitted: RefCell<Vec<Agenda>>,
    }

    impl Host for Rig {
        fn now_ms(&self) -> u64 {
            self.now.get()
        }

        fn feeds(&self) -> Vec<Feed> {
            self.saved.borrow().clone()
        }

        fn fetch(&self, id: &str) -> Result<Vec<Event>, String> {
            let at = (self.now.get() as i64 - START as i64) / SECOND as i64;
            self.fetches.borrow_mut().push((id.to_string(), at));
            self.later(self.fetch_ms.get());
            let midway = self.midway.borrow_mut().take();
            if let Some(act) = midway {
                act(self);
            }
            let served = self.served.borrow().get(id).cloned();
            match served {
                Some(Served::Events(events)) => Ok(events),
                Some(Served::Error(error)) => Err(error),
                Some(Served::Panic) => panic!("a scripted panic"),
                None => Ok(Vec::new()),
            }
        }

        fn emit(&self, agenda: &Agenda) {
            self.emitted.borrow_mut().push(agenda.clone());
        }
    }

    impl Rig {
        /// Feeds saved in this order, each named for its id. A feed serves no events until told to.
        fn new(ids: &[&str]) -> Self {
            let rig = Self {
                refresher: Refresher::new(),
                now: Cell::new(START),
                saved: RefCell::default(),
                served: RefCell::default(),
                fetch_ms: Cell::new(0),
                midway: RefCell::default(),
                fetches: RefCell::default(),
                emitted: RefCell::default(),
            };
            for id in ids {
                rig.add(id);
            }
            rig
        }

        fn add(&self, id: &str) {
            let mut saved = self.saved.borrow_mut();
            let order = saved.len() as u32;
            saved.push(Feed {
                id: id.into(),
                name: id.into(),
                color: "#5b8def".into(),
                order,
            });
        }

        fn remove(&self, id: &str) {
            self.saved.borrow_mut().retain(|feed| feed.id != id);
        }

        fn edit(&self, id: &str, change: impl FnOnce(&mut Feed)) {
            let mut saved = self.saved.borrow_mut();
            change(saved.iter_mut().find(|feed| feed.id == id).unwrap());
        }

        fn serve(&self, id: &str, titles: &[&str]) {
            let events = titles.iter().map(|title| event(title)).collect();
            self.script(id, Served::Events(events));
        }

        fn fail(&self, id: &str, error: &str) {
            self.script(id, Served::Error(error.into()));
        }

        fn script(&self, id: &str, served: Served) {
            self.served.borrow_mut().insert(id.into(), served);
        }

        fn during_the_next_fetch(&self, act: impl FnOnce(&Rig) + 'static) {
            *self.midway.borrow_mut() = Some(Box::new(act));
        }

        /// One trip round the loop.
        fn pass(&self) -> Step {
            match self.refresher.pass(self) {
                Next::Again => Step::Again,
                Next::Sleep(_) => Step::Sleep,
                Next::Stop => panic!("the lock is poisoned"),
            }
        }

        /// The clock moves on with no pass, as it does while the computer sleeps.
        fn later(&self, ms: u64) {
            self.now.set(self.now.get() + ms);
        }

        /// The loop left alone for a while: it sleeps a full tick, passes, and sleeps again.
        fn idle(&self, ms: u64) {
            let tick = TICK.as_millis() as u64;
            assert_eq!(ms % tick, 0, "idle in whole ticks");
            for _ in 0..ms / tick {
                self.later(tick);
                self.pass();
            }
        }

        /// The bar is summoned, which wakes the loop for a pass.
        fn summon(&self) {
            self.refresher.summoned();
            self.pass();
        }

        /// The seconds after the start at which a feed was fetched.
        fn fetched(&self, id: &str) -> Vec<i64> {
            let fetches = self.fetches.borrow();
            let of_feed = fetches.iter().filter(|(feed, _)| feed == id);
            of_feed.map(|(_, at)| *at).collect()
        }

        fn titles(&self) -> Vec<String> {
            let events = self.refresher.agenda().events;
            events.into_iter().map(|event| event.title).collect()
        }

        fn feed_ids(&self) -> Vec<String> {
            let feeds = self.refresher.agenda().feeds;
            feeds.into_iter().map(|feed| feed.id).collect()
        }

        fn status(&self, id: &str) -> FeedStatus {
            let feeds = self.refresher.agenda().feeds;
            feeds.into_iter().find(|feed| feed.id == id).unwrap()
        }
    }

    /// An event as the parser hands it over, with no feed or color yet.
    fn event(title: &str) -> Event {
        Event {
            id: title.into(),
            feed_id: String::new(),
            color: String::new(),
            title: title.into(),
            start_ms: 0,
            end_ms: 0,
            all_day: false,
            start_date: String::new(),
            end_date: String::new(),
            location: String::new(),
            url: String::new(),
            provider: String::new(),
        }
    }

    #[test]
    fn a_feed_is_fetched_at_once_and_then_every_five_minutes() {
        let rig = Rig::new(&["work"]);
        rig.serve("work", &["Standup"]);
        rig.pass();
        rig.idle(10 * MINUTE);
        assert_eq!(rig.fetched("work"), [0, 300, 600]);
        assert_eq!(rig.titles(), ["Standup"]);
    }

    #[test]
    fn the_five_minutes_run_from_when_the_fetch_ended() {
        let rig = Rig::new(&["work"]);
        rig.fetch_ms.set(20 * SECOND);
        rig.pass();
        assert_eq!(rig.status("work").updated_at, START + 20 * SECOND);
        rig.idle(5 * MINUTE);
        assert_eq!(rig.fetched("work"), [0, 320]);
    }

    #[test]
    fn a_failing_feed_waits_longer_each_time_up_to_five_minutes() {
        let rig = Rig::new(&["work"]);
        rig.fail("work", "Couldn't reach the calendar");
        rig.pass();
        rig.idle(20 * MINUTE);
        assert_eq!(rig.fetched("work"), [0, 30, 90, 210, 510, 810, 1110]);
    }

    #[test]
    fn a_success_ends_the_backoff() {
        let rig = Rig::new(&["work"]);
        rig.fail("work", "Couldn't reach the calendar");
        rig.pass();
        rig.idle(90 * SECOND);
        assert_eq!(rig.fetched("work"), [0, 30, 90]);

        rig.serve("work", &["Standup"]);
        rig.idle(2 * MINUTE);
        assert_eq!(rig.fetched("work"), [0, 30, 90, 210]);
        assert_eq!(rig.status("work").error, "");

        rig.fail("work", "Couldn't reach the calendar");
        rig.idle(330 * SECOND);
        assert_eq!(rig.fetched("work"), [0, 30, 90, 210, 510, 540]);
    }

    #[test]
    fn a_summon_fetches_a_stale_feed_and_leaves_a_fresh_one() {
        let rig = Rig::new(&["work"]);
        rig.pass();
        rig.later(MINUTE);
        rig.summon();
        assert_eq!(rig.fetched("work"), [0]);
        rig.later(4 * MINUTE);
        rig.summon();
        assert_eq!(rig.fetched("work"), [0, 300]);
    }

    #[test]
    fn a_summon_does_not_cut_a_failing_feeds_wait_short() {
        let rig = Rig::new(&["work"]);
        rig.fail("work", "Couldn't reach the calendar");
        rig.pass();
        rig.later(10 * SECOND);
        rig.summon();
        assert_eq!(rig.fetched("work"), [0]);
        rig.later(20 * SECOND);
        rig.summon();
        assert_eq!(rig.fetched("work"), [0, 30]);
    }

    #[test]
    fn a_failed_fetch_keeps_the_last_good_events() {
        let rig = Rig::new(&["work"]);
        rig.serve("work", &["Standup", "Review"]);
        rig.pass();

        rig.fail("work", "That link isn't an iCal feed");
        rig.idle(5 * MINUTE);
        assert_eq!(rig.fetched("work"), [0, 300]);
        assert_eq!(rig.titles(), ["Standup", "Review"]);
        let status = rig.status("work");
        assert_eq!(status.error, "That link isn't an iCal feed");
        assert_eq!(status.updated_at, START);

        rig.serve("work", &["Planning"]);
        rig.idle(30 * SECOND);
        assert_eq!(rig.titles(), ["Planning"]);
        let status = rig.status("work");
        assert_eq!(status.error, "");
        assert_eq!(status.updated_at, START + 330 * SECOND);
    }

    #[test]
    fn a_feed_that_never_loaded_shows_its_error_and_no_events() {
        let rig = Rig::new(&["work"]);
        rig.fail("work", "The calendar link is missing");
        rig.pass();
        assert!(rig.titles().is_empty());
        let status = rig.status("work");
        assert_eq!(status.error, "The calendar link is missing");
        assert_eq!(status.updated_at, 0);
    }

    #[test]
    fn a_feed_that_panics_is_its_own_error_and_the_rest_still_load() {
        let rig = Rig::new(&["broken", "work"]);
        rig.script("broken", Served::Panic);
        rig.serve("work", &["Standup"]);
        rig.pass();
        assert_eq!(rig.titles(), ["Standup"]);
        assert_eq!(rig.status("broken").error, "Couldn't read this calendar");
        assert_eq!(rig.status("work").error, "");

        rig.idle(30 * SECOND);
        assert_eq!(rig.fetched("broken"), [0, 30]);
        assert_eq!(rig.fetched("work"), [0]);
    }

    #[test]
    fn events_take_their_feeds_id_and_color() {
        let rig = Rig::new(&["work"]);
        rig.serve("work", &["Standup"]);
        rig.pass();
        let agenda = rig.refresher.agenda();
        assert_eq!(agenda.events[0].feed_id, "work");
        assert_eq!(agenda.events[0].color, "#5b8def");

        rig.edit("work", |feed| feed.color = "#3cba8b".into());
        rig.idle(15 * SECOND);
        assert_eq!(rig.refresher.agenda().events[0].color, "#3cba8b");
        assert_eq!(rig.fetched("work"), [0]);
    }

    #[test]
    fn a_feed_keeps_its_first_300_events() {
        let rig = Rig::new(&["work"]);
        let titles: Vec<String> = (0..301).map(|index| format!("Event {index}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        rig.serve("work", &titles);
        rig.pass();
        let kept = rig.titles();
        assert_eq!(kept.len(), 300);
        assert_eq!(kept[299], "Event 299");
    }

    #[test]
    fn the_agenda_follows_the_order_in_settings() {
        let rig = Rig::new(&["work", "home"]);
        rig.serve("work", &["Standup"]);
        rig.serve("home", &["Dentist"]);
        rig.pass();
        assert_eq!(rig.feed_ids(), ["work", "home"]);
        assert_eq!(rig.titles(), ["Standup", "Dentist"]);

        rig.edit("home", |feed| feed.order = 0);
        rig.edit("work", |feed| feed.order = 1);
        rig.idle(15 * SECOND);
        assert_eq!(rig.feed_ids(), ["home", "work"]);
        assert_eq!(rig.titles(), ["Dentist", "Standup"]);
    }

    #[test]
    fn a_feed_added_in_settings_is_fetched_and_a_removed_one_is_dropped() {
        let rig = Rig::new(&["work"]);
        rig.serve("work", &["Standup"]);
        rig.serve("home", &["Dentist"]);
        rig.pass();

        rig.add("home");
        rig.idle(15 * SECOND);
        assert_eq!(rig.fetched("home"), [15]);
        assert_eq!(rig.fetched("work"), [0]);
        assert_eq!(rig.titles(), ["Standup", "Dentist"]);

        rig.remove("work");
        rig.idle(15 * SECOND);
        assert_eq!(rig.feed_ids(), ["home"]);
        assert_eq!(rig.titles(), ["Dentist"]);
    }

    #[test]
    fn the_bar_hears_of_a_fetch_or_a_settings_change_and_nothing_else() {
        let rig = Rig::new(&["work"]);
        rig.serve("work", &["Standup"]);
        rig.pass();
        assert_eq!(rig.emitted.borrow().len(), 1);

        rig.idle(MINUTE);
        assert_eq!(rig.emitted.borrow().len(), 1);

        rig.edit("work", |feed| feed.name = "Job".into());
        rig.idle(15 * SECOND);
        assert_eq!(rig.emitted.borrow().len(), 2);
        assert_eq!(rig.emitted.borrow()[1].feeds[0].name, "Job");

        rig.fail("work", "Couldn't reach the calendar");
        rig.idle(225 * SECOND);
        assert_eq!(rig.fetched("work"), [0, 300]);
        assert_eq!(rig.emitted.borrow().len(), 3);
        assert_eq!(rig.emitted.borrow()[2], rig.refresher.agenda());
        assert_eq!(
            rig.emitted.borrow()[2].feeds[0].error,
            "Couldn't reach the calendar"
        );
    }

    #[test]
    fn a_feed_added_while_another_is_fetched_does_not_wait_for_the_next_tick() {
        let rig = Rig::new(&["work"]);
        rig.during_the_next_fetch(|rig| {
            rig.add("home");
            rig.refresher.settings_changed();
        });
        assert_eq!(rig.pass(), Step::Again);
        assert_eq!(rig.pass(), Step::Sleep);
        assert_eq!(rig.fetched("home"), [0]);
    }

    #[test]
    fn a_summon_during_a_fetch_brings_one_more_pass() {
        let rig = Rig::new(&["work"]);
        rig.during_the_next_fetch(|rig| rig.refresher.summoned());
        assert_eq!(rig.pass(), Step::Again);
        assert_eq!(rig.pass(), Step::Sleep);
        assert_eq!(rig.fetched("work"), [0]);
    }

    #[test]
    fn a_wake_is_spent_by_the_pass_it_starts() {
        let rig = Rig::new(&["work"]);
        rig.refresher.settings_changed();
        rig.refresher.summoned();
        assert_eq!(rig.pass(), Step::Sleep);
    }

    #[test]
    fn a_clock_set_back_holds_the_refresh_until_it_catches_up() {
        let rig = Rig::new(&["work"]);
        rig.pass();
        rig.now.set(START - 60 * MINUTE);
        rig.idle(65 * MINUTE - 15 * SECOND);
        assert_eq!(rig.fetched("work"), [0]);
        rig.idle(15 * SECOND);
        assert_eq!(rig.fetched("work"), [0, 300]);
    }
}
