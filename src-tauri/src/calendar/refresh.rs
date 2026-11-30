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
