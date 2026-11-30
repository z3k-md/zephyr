//! Agendas from iCalendar feeds (a secret Google, Outlook or iCloud link).
//!
//! The link stays in the keychain. Settings keep the name, color and order. Events are
//! held in memory only, from local midnight a day ago through the end of the day two days
//! ahead, so today and tomorrow are complete. A background thread refreshes every five
//! minutes, and again when the bar is summoned if the copy is older than that. A feed that
//! fails waits longer each time, up to five minutes.

mod feeds;
mod ics;
mod live;
mod meeting;
mod refresh;

use serde::Serialize;

pub use feeds::{SECRET_SERVICE, move_feed, next_color, validate_link, validate_name};
pub use live::{agenda, on_summon, refresh, start};

/// A feed as Settings stores it. The link is not here; it lives in the keychain.
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Feed {
    pub id: String,
    pub name: String,
    pub color: String,
    pub order: u32,
}

/// One occurrence, already limited to the window the bar shows.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub feed_id: String,
    pub color: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub all_day: bool,
    /// Inclusive first day, `YYYY-MM-DD`, for an all-day event.
    pub start_date: String,
    /// Exclusive last day, `YYYY-MM-DD`, for an all-day event.
    pub end_date: String,
    pub location: String,
    pub url: String,
    pub provider: String,
}

/// A feed plus when it last updated, or the error, for Settings.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FeedStatus {
    pub id: String,
    pub name: String,
    pub color: String,
    pub order: u32,
    pub updated_at: u64,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Agenda {
    pub events: Vec<Event>,
    pub feeds: Vec<FeedStatus>,
}

fn strip_prefix_ignore_ascii<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .and_then(|_| text.get(prefix.len()..))
}
