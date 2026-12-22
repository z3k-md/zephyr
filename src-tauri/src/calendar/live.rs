//! The refresh as the app runs it: a background thread, the feeds saved in Settings, the
//! link in the keychain, the network and the machine's clock.

use std::sync::OnceLock;
use std::time::Duration;

use futures_util::StreamExt;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use tauri::{AppHandle, Emitter, Manager};

use super::feeds::{SECRET_SERVICE, normalize_feed_url, owner_email};
use super::ics::parse_events;
use super::refresh::{Host, Refresher};
use super::{Agenda, Event, Feed};
use crate::state::AppState;
use crate::util::now_ms;

/// A feed larger than this is refused. Checked on Content-Length, then again while streaming.
const MAX_FEED_BYTES: usize = 8 * 1024 * 1024;

static REFRESHER: OnceLock<Refresher> = OnceLock::new();

/// Starts the thread that keeps feeds fresh. Events are never written to disk.
pub fn start(app: &AppHandle) {
    if REFRESHER.set(Refresher::new()).is_err() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(refresher) = REFRESHER.get() {
            refresher.run(&Live { app });
        }
    });
}

/// The events and feed statuses held in memory.
pub fn agenda() -> Agenda {
    REFRESHER.get().map(Refresher::agenda).unwrap_or_default()
}

/// Settings changed: read the feed list again and fetch anything new.
pub fn refresh() {
    if let Some(refresher) = REFRESHER.get() {
        refresher.settings_changed();
    }
}

/// The bar was summoned. A feed older than five minutes is fetched, unless it's waiting
/// out a failure.
pub fn on_summon() {
    if let Some(refresher) = REFRESHER.get() {
        refresher.summoned();
    }
}

/// The running app.
struct Live {
    app: AppHandle,
}

impl Host for Live {
    fn now_ms(&self) -> u64 {
        now_ms()
    }

    fn feeds(&self) -> Vec<Feed> {
        self.app
            .state::<AppState>()
            .snapshot()
            .map(|persisted| persisted.calendar_feeds.clone())
            .unwrap_or_default()
    }

    fn fetch(&self, id: &str) -> Result<Vec<Event>, String> {
        let url = crate::secrets::get(SECRET_SERVICE, id)
            .map_err(|_| "Couldn't read the saved link".to_string())?
            .filter(|url| !url.is_empty())
            .ok_or_else(|| "The calendar link is missing".to_string())?;
        let owner = owner_email(&url);
        let url = normalize_feed_url(url.trim())
            .ok_or_else(|| "The calendar link is missing".to_string())?;
        let ics = tauri::async_runtime::block_on(fetch_ics(&url))?;
        let (now, zone) = local_clock();
        parse_events(&ics, owner.as_deref(), now, &zone)
    }

    fn emit(&self, agenda: &Agenda) {
        let _ = self.app.emit("calendar", agenda);
    }
}

fn local_clock() -> (Timestamp, TimeZone) {
    (Timestamp::now(), local_zone())
}

/// The machine's zone. Floating times use the offset in effect on their own date.
fn local_zone() -> TimeZone {
    TimeZone::try_system()
        .ok()
        .and_then(|zone| zone.iana_name().and_then(crate::zones::named))
        .unwrap_or(TimeZone::UTC)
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
