//! Time zones by IANA name, from the zone database built into the app, and the one rule for
//! a local time that happens twice or not at all.

use std::sync::OnceLock;

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::{AmbiguousOffset, TimeZone, TimeZoneDatabase};

fn db() -> &'static TimeZoneDatabase {
    static DB: OnceLock<TimeZoneDatabase> = OnceLock::new();
    DB.get_or_init(TimeZoneDatabase::bundled)
}

/// `Factory` is the database's placeholder for an unset zone, not a place.
const PLACEHOLDER: &str = "Factory";

/// The zone with exactly this name, case and all.
pub fn named(name: &str) -> Option<TimeZone> {
    if name == PLACEHOLDER {
        return None;
    }
    let zone = db().get(name).ok()?;
    (zone.iana_name() == Some(name)).then_some(zone)
}

/// This computer's zone: the one TZ names, else the system's own; UTC when neither can be
/// found.
pub fn local() -> TimeZone {
    TimeZone::try_system().unwrap_or(TimeZone::UTC)
}

/// Every zone name, in byte order.
pub fn names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names: Vec<String> = db()
            .available()
            .map(|name| name.as_str().to_string())
            .filter(|name| name != PLACEHOLDER)
            .collect();
        names.sort();
        names
    })
}

/// The moment `local` names in `zone`: the earlier one when clocks go back, none when they
/// skip it.
pub fn earliest(zone: &TimeZone, local: DateTime) -> Option<Timestamp> {
    let offset = match zone.to_ambiguous_timestamp(local).offset() {
        AmbiguousOffset::Unambiguous { offset } => offset,
        AmbiguousOffset::Fold { before, .. } => before,
        AmbiguousOffset::Gap { .. } => return None,
    };
    offset.to_timestamp(local).ok()
}
