//! The background thread that keeps feeds fresh, and the events it holds in memory.

use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use futures_util::StreamExt;
use tauri::{AppHandle, Emitter, Manager};

use super::feeds::{SECRET_SERVICE, normalize_feed_url, owner_email};
use super::ics::parse_events;
use super::{Agenda, Event, Feed, FeedStatus};
use crate::state::AppState;
use crate::util::now_ms;

const FRESH_MS: u64 = 5 * 60 * 1000;
/// A feed larger than this is refused. Checked on Content-Length, then again while streaming.
const MAX_FEED_BYTES: usize = 8 * 1024 * 1024;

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

static SHARED: OnceLock<(Mutex<Shared>, Condvar)> = OnceLock::new();

/// Starts the thread that keeps feeds fresh. Events are never written to disk.
pub fn start(app: &AppHandle) {
    let shared = Shared {
        feeds: Vec::new(),
        generation: 0,
        summon: false,
    };
    if SHARED.set((Mutex::new(shared), Condvar::new())).is_err() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || run(app));
}

/// The events and feed statuses held in memory.
pub fn agenda() -> Agenda {
    let Some((shared, _)) = SHARED.get() else {
        return Agenda::default();
    };
    let Ok(guard) = shared.lock() else {
        return Agenda::default();
    };
    snapshot(&guard.feeds)
}

/// Settings changed: read the feed list again and fetch anything new.
pub fn refresh() {
    wake(|shared| shared.generation = shared.generation.wrapping_add(1));
}

/// The bar was summoned. A feed older than five minutes is fetched, unless it's waiting
/// out a failure.
pub fn on_summon() {
    wake(|shared| shared.summon = true);
}

fn wake(mark: impl FnOnce(&mut Shared)) {
    let Some((shared, wake)) = SHARED.get() else {
        return;
    };
    if let Ok(mut guard) = shared.lock() {
        mark(&mut guard);
        wake.notify_one();
    }
}

fn run(app: AppHandle) {
    let Some((shared, wake)) = SHARED.get() else {
        return;
    };
    loop {
        let seen = {
            let Ok(guard) = shared.lock() else { return };
            guard.generation
        };
        let settings = app
            .state::<AppState>()
            .snapshot()
            .map(|persisted| persisted.calendar_feeds.clone())
            .unwrap_or_default();
        let now = now_ms();
        let (due, changed) = {
            let Ok(mut guard) = shared.lock() else { return };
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
                let result = std::panic::catch_unwind(|| fetch_feed(id));
                let result = match result {
                    Ok(result) => result,
                    Err(_) => {
                        log::warn!("calendar feed panicked");
                        Err("Couldn't read this calendar".into())
                    }
                };
                results.push((id.clone(), result));
            }
            if let Ok(mut guard) = shared.lock() {
                let fetched = now_ms();
                for (id, result) in results {
                    apply_fetch(&mut guard.feeds, &id, result, fetched);
                }
            }
        }
        if !due.is_empty() || changed {
            let _ = app.emit("calendar", &agenda());
        }
        let Ok(guard) = shared.lock() else { return };
        if guard.generation != seen || guard.summon {
            continue;
        }
        let _ = wake.wait_timeout(guard, Duration::from_secs(15));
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

fn fetch_feed(id: &str) -> Result<Vec<Event>, String> {
    let url = crate::secrets::get(SECRET_SERVICE, id)
        .map_err(|_| "Couldn't read the saved link".to_string())?
        .filter(|url| !url.is_empty())
        .ok_or_else(|| "The calendar link is missing".to_string())?;
    let owner = owner_email(&url);
    let url =
        normalize_feed_url(url.trim()).ok_or_else(|| "The calendar link is missing".to_string())?;
    let ics = tauri::async_runtime::block_on(fetch_ics(&url))?;
    let (now, zone) = local_clock();
    let mut events = parse_events(&ics, owner.as_deref(), now, zone)?;
    if events.len() > 300 {
        events.truncate(300);
    }
    Ok(events)
}

fn local_clock() -> (DateTime<Utc>, Tz) {
    (Utc::now(), local_zone())
}

/// The machine's zone. Floating times use the offset in effect on their own date.
fn local_zone() -> Tz {
    iana_time_zone::get_timezone()
        .ok()
        .and_then(|name| name.parse().ok())
        .unwrap_or(chrono_tz::UTC)
}

async fn fetch_ics(url: &str) -> Result<String, String> {
    let response = crate::util::http()
        .get(url)
        .timeout(Duration::from_secs(20))
        .header("accept", "text/calendar, text/plain, */*")
        .send()
        .await
        .map_err(|_| "Couldn't reach the calendar".to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("The calendar replied {status}"));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_FEED_BYTES as u64)
    {
        return Err("The calendar is too large".into());
    }
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| "Couldn't read the calendar".to_string())?;
        if body.len().saturating_add(chunk.len()) > MAX_FEED_BYTES {
            return Err("The calendar is too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}
