//! iCalendar text to the events in the window the bar shows: content lines, time zones,
//! recurrence, overrides and cancellations.

use std::collections::HashSet;

use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use jiff::{SignedDuration, Span, Timestamp};

use super::meeting::meeting_link;
use super::{Event, strip_prefix_ignore_ascii};
use crate::zones::{earliest, named};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stamp {
    Instant(Timestamp),
    Date(Date),
}

#[derive(Clone, Debug)]
enum Anchor {
    Zoned(TimeZone),
    Utc,
    Floating,
}

#[derive(Clone, Debug)]
struct ByDay {
    nth: Option<i8>,
    weekday: Weekday,
}

#[derive(Clone, Copy, Debug)]
enum Freq {
    Minutely,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<u32>,
    until: Option<Stamp>,
    by_day: Vec<ByDay>,
    by_month_day: Vec<i32>,
    by_month: Vec<i8>,
    by_year_day: Vec<i32>,
    by_week_no: Vec<i32>,
    by_hour: Vec<i8>,
    by_minute: Vec<i8>,
    by_set_pos: Vec<i32>,
    wkst: Weekday,
    /// A part this parser does not expand. The series then keeps its first time, plus any RDATE.
    unhonored: Option<String>,
}

/// Weeks and days are civil days. Hours, minutes and seconds are exact.
#[derive(Clone, Copy, Debug)]
struct CalDuration {
    days: i64,
    seconds: i64,
}

#[derive(Clone, Debug)]
struct RawEvent {
    uid: String,
    summary: String,
    location: String,
    description: String,
    url: String,
    conference: String,
    status: String,
    declined: bool,
    start: Stamp,
    end: Option<Stamp>,
    duration: Option<CalDuration>,
    anchor: Anchor,
    rule: Option<Rule>,
    exdates: Vec<Stamp>,
    rdates: Vec<Stamp>,
    recurrence_id: Option<Stamp>,
}

struct Window {
    start: Timestamp,
    end: Timestamp,
    start_date: Date,
    end_date: Date,
}

/// Events in the window around `now`. `owner`, when known, drops events that address declined.
pub(super) fn parse_events(
    ics: &str,
    owner: Option<&str>,
    now: Timestamp,
    zone: &TimeZone,
) -> Result<Vec<Event>, String> {
    if !looks_like_ics(ics) {
        return Err("That link isn't an iCal feed".into());
    }
    let window = window_for(now, zone);
    let mut events = Vec::new();
    for group in group_events(read_events(ics, owner, zone)) {
        if group.master.declined || is_cancelled(&group.master.status) {
            continue;
        }
        events.extend(expand_group(&group.master, &group.overrides, &window, zone));
    }
    events.sort_by(|a, b| a.start_ms.cmp(&b.start_ms).then(a.title.cmp(&b.title)));
    Ok(events)
}

fn looks_like_ics(text: &str) -> bool {
    let lower = text.trim_start().to_ascii_lowercase();
    lower.contains("begin:vcalendar") || lower.contains("begin:vevent")
}

fn window_for(now: Timestamp, zone: &TimeZone) -> Window {
    let today = zone.to_datetime(now).date();
    let start_date = add_days(today, -1).unwrap_or(today);
    let end_date = add_days(today, 2).unwrap_or(today);
    Window {
        start: earliest(zone, start_date.to_datetime(Time::MIN)).unwrap_or(now),
        end: earliest(zone, end_date.to_datetime(Time::constant(23, 59, 59, 0))).unwrap_or(now),
        start_date,
        end_date,
    }
}

/// A local time read as UTC, held to the moments a timestamp can name.
fn utc(local: DateTime) -> Timestamp {
    Offset::UTC
        .to_timestamp(local)
        .unwrap_or(if local.year() > 0 {
            Timestamp::MAX
        } else {
            Timestamp::MIN
        })
}

fn add_days(date: Date, days: i64) -> Option<Date> {
    date.checked_add(Span::new().try_days(days).ok()?).ok()
}

struct Group {
    master: RawEvent,
    overrides: Vec<RawEvent>,
}

fn group_events(raws: Vec<RawEvent>) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut overrides = Vec::new();
    for raw in raws {
        if raw.recurrence_id.is_some() {
            overrides.push(raw);
        } else {
            groups.push(Group {
                master: raw,
                overrides: Vec::new(),
            });
        }
    }
    for extra in overrides {
        if let Some(group) = groups
            .iter_mut()
            .find(|group| group.master.uid == extra.uid)
        {
            group.overrides.push(extra);
        } else {
            let mut master = extra;
            master.rule = None;
            master.recurrence_id = None;
            groups.push(Group {
                master,
                overrides: Vec::new(),
            });
        }
    }
    groups
}

fn read_events(ics: &str, owner: Option<&str>, zone: &TimeZone) -> Vec<RawEvent> {
    let mut events = Vec::new();
    for props in extract_vevents(ics) {
        if let Some(raw) = build_raw(&props, owner, zone) {
            events.push(raw);
        }
    }
    events
}

/// One unfolded content line: the name, its parameters, and the value.
type ContentLine = (String, Vec<(String, String)>, String);

fn extract_vevents(text: &str) -> Vec<Vec<ContentLine>> {
    let mut events = Vec::new();
    let mut current: Option<Vec<ContentLine>> = None;
    let mut nested = 0i32;
    for line in unfold(text).lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, params, value)) = parse_content_line(line) else {
            continue;
        };
        if name.eq_ignore_ascii_case("BEGIN") {
            if value.eq_ignore_ascii_case("VEVENT") && current.is_none() {
                current = Some(Vec::new());
            } else if current.is_some() {
                nested += 1;
            }
            continue;
        }
        if name.eq_ignore_ascii_case("END") {
            if current.is_some() && nested == 0 && value.eq_ignore_ascii_case("VEVENT") {
                if let Some(event) = current.take() {
                    events.push(event);
                }
            } else if nested > 0 {
                nested -= 1;
            }
            continue;
        }
        if nested == 0
            && let Some(event) = current.as_mut()
        {
            event.push((name, params, value));
        }
    }
    events
}

fn unfold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split('\n');
    if let Some(first) = lines.next() {
        out.push_str(first.trim_end_matches('\r'));
    }
    for line in lines {
        let line = line.trim_end_matches('\r');
        if line.starts_with([' ', '\t']) {
            out.push_str(line.get(1..).unwrap_or(""));
        } else {
            out.push('\n');
            out.push_str(line);
        }
    }
    out
}

fn parse_content_line(line: &str) -> Option<ContentLine> {
    let (left, value) = split_unquoted(line, ':')?;
    let mut parts = split_unquoted_all(left, ';');
    if parts.is_empty() {
        return None;
    }
    let name = parts.remove(0);
    if name.is_empty() {
        return None;
    }
    let mut params = Vec::new();
    for part in parts {
        if let Some((key, val)) = part.split_once('=') {
            params.push((key.to_string(), unquote(val)));
        }
    }
    Some((name, params, value))
}

fn split_unquoted(text: &str, sep: char) -> Option<(&str, String)> {
    let mut quote = false;
    for (index, ch) in text.char_indices() {
        match ch {
            '"' => quote = !quote,
            found if found == sep && !quote => {
                return Some((&text[..index], text[index + ch.len_utf8()..].to_string()));
            }
            _ => {}
        }
    }
    None
}

fn split_unquoted_all(text: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = false;
    for ch in text.chars() {
        match ch {
            '"' => {
                quote = !quote;
                cur.push(ch);
            }
            found if found == sep && !quote => out.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    out.push(cur);
    out
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        value.get(1..value.len() - 1).unwrap_or(value).to_string()
    } else {
        value.to_string()
    }
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn param<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn build_raw(props: &[ContentLine], owner: Option<&str>, zone: &TimeZone) -> Option<RawEvent> {
    let start_prop = props
        .iter()
        .find(|(name, _, _)| name.eq_ignore_ascii_case("DTSTART"))?;
    let anchor = anchor_of(&start_prop.1, &start_prop.2);
    let start = parse_stamp(&start_prop.2, &start_prop.1, &anchor, zone)?;
    let mut raw = RawEvent {
        uid: String::new(),
        summary: String::new(),
        location: String::new(),
        description: String::new(),
        url: String::new(),
        conference: String::new(),
        status: String::new(),
        declined: false,
        start,
        end: None,
        duration: None,
        anchor: anchor.clone(),
        rule: None,
        exdates: Vec::new(),
        rdates: Vec::new(),
        recurrence_id: None,
    };
    for (name, params, value) in props {
        if name.eq_ignore_ascii_case("DTSTART") {
            continue;
        } else if name.eq_ignore_ascii_case("DTEND") {
            raw.end = parse_stamp(value, params, &anchor, zone);
        } else if name.eq_ignore_ascii_case("DURATION") {
            raw.duration = parse_duration(value);
        } else if name.eq_ignore_ascii_case("UID") {
            raw.uid = value.trim().to_string();
        } else if name.eq_ignore_ascii_case("SUMMARY") && raw.summary.is_empty() {
            raw.summary = unescape(value);
        } else if name.eq_ignore_ascii_case("LOCATION") && raw.location.is_empty() {
            raw.location = unescape(value);
        } else if name.eq_ignore_ascii_case("DESCRIPTION") && raw.description.is_empty() {
            raw.description = unescape(value);
        } else if name.eq_ignore_ascii_case("URL") && raw.url.is_empty() {
            raw.url = unescape(value).trim().to_string();
        } else if name.eq_ignore_ascii_case("X-GOOGLE-CONFERENCE") && raw.conference.is_empty() {
            raw.conference = unescape(value).trim().to_string();
        } else if name.eq_ignore_ascii_case("STATUS") {
            raw.status = value.trim().to_string();
        } else if name.eq_ignore_ascii_case("RRULE") && raw.rule.is_none() {
            raw.rule = parse_rule(value, &anchor, zone);
        } else if name.eq_ignore_ascii_case("EXDATE") {
            raw.exdates
                .extend(parse_stamp_list(value, params, &anchor, zone));
        } else if name.eq_ignore_ascii_case("RDATE") {
            raw.rdates
                .extend(parse_stamp_list(value, params, &anchor, zone));
        } else if name.eq_ignore_ascii_case("RECURRENCE-ID") {
            raw.recurrence_id = parse_stamp(value, params, &anchor, zone);
        } else if name.eq_ignore_ascii_case("ATTENDEE") && attendee_declined(params, value, owner) {
            raw.declined = true;
        }
    }
    Some(raw)
}

fn anchor_of(params: &[(String, String)], value: &str) -> Anchor {
    if value.trim().ends_with(['Z', 'z']) {
        return Anchor::Utc;
    }
    if let Some(tzid) = param(params, "TZID")
        && let Some(tz) = zone_from_tzid(tzid)
    {
        return Anchor::Zoned(tz);
    }
    Anchor::Floating
}

fn attendee_declined(params: &[(String, String)], value: &str, owner: Option<&str>) -> bool {
    let Some(owner) = owner else {
        return false;
    };
    let partstat = param(params, "PARTSTAT").unwrap_or("");
    if !partstat.eq_ignore_ascii_case("DECLINED") {
        return false;
    }
    email_of(value).eq_ignore_ascii_case(owner)
}

fn email_of(value: &str) -> &str {
    let value = value.trim();
    strip_prefix_ignore_ascii(value, "mailto:")
        .unwrap_or(value)
        .trim()
}

fn is_cancelled(status: &str) -> bool {
    status.eq_ignore_ascii_case("CANCELLED")
}

fn parse_stamp_list(
    value: &str,
    params: &[(String, String)],
    anchor: &Anchor,
    zone: &TimeZone,
) -> Vec<Stamp> {
    value
        .split(',')
        .filter_map(|part| parse_stamp(part, params, anchor, zone))
        .collect()
}

fn parse_stamp(
    value: &str,
    params: &[(String, String)],
    anchor: &Anchor,
    zone: &TimeZone,
) -> Option<Stamp> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let date_only = param(params, "VALUE").is_some_and(|kind| kind.eq_ignore_ascii_case("DATE"))
        || (!value.contains('T') && value.len() >= 8);
    if date_only {
        return Some(Stamp::Date(parse_date(value)?));
    }
    let naive = parse_naive(value)?;
    if value.ends_with(['Z', 'z']) {
        return Some(Stamp::Instant(Offset::UTC.to_timestamp(naive).ok()?));
    }
    if let Some(tzid) = param(params, "TZID")
        && let Some(tz) = zone_from_tzid(tzid)
    {
        return Some(Stamp::Instant(from_naive(naive, &Anchor::Zoned(tz), zone)));
    }
    Some(Stamp::Instant(from_naive(naive, anchor, zone)))
}

fn parse_date(value: &str) -> Option<Date> {
    let year: i16 = value.get(0..4)?.parse().ok()?;
    let month: i8 = value.get(4..6)?.parse().ok()?;
    let day: i8 = value.get(6..8)?.parse().ok()?;
    Date::new(year, month, day).ok()
}

fn parse_naive(value: &str) -> Option<DateTime> {
    let value = value.trim_end_matches(['Z', 'z']);
    let (date, time) = value.split_once('T')?;
    let date = parse_date(date)?;
    let hour: u32 = time.get(0..2)?.parse().ok()?;
    let minute: u32 = time.get(2..4)?.parse().ok()?;
    let second: u32 = time.get(4..6)?.parse().ok()?;
    let time = Time::new(
        hour.try_into().ok()?,
        minute.try_into().ok()?,
        second.try_into().ok()?,
        0,
    )
    .ok()?;
    Some(date.to_datetime(time))
}

fn parse_duration(value: &str) -> Option<CalDuration> {
    let mut rest = value.trim().strip_prefix(['P', 'p'])?;
    let mut weeks = 0i64;
    let mut days = 0i64;
    let mut hours = 0i64;
    let mut minutes = 0i64;
    let mut seconds = 0i64;
    let mut time = false;
    while !rest.is_empty() {
        if rest.starts_with(['T', 't']) {
            time = true;
            rest = rest.get(1..)?;
            continue;
        }
        let digits = rest
            .find(|ch: char| !ch.is_ascii_digit())
            .unwrap_or(rest.len());
        if digits == 0 {
            return None;
        }
        let count: i64 = rest.get(..digits)?.parse().ok()?;
        let unit = rest.get(digits..)?.chars().next()?;
        rest = rest.get(digits + unit.len_utf8()..)?;
        match unit.to_ascii_uppercase() {
            'W' => weeks = count,
            'D' => days = count,
            'H' => hours = count,
            'M' if time => minutes = count,
            'M' => days = days.saturating_add(count.saturating_mul(30)),
            'S' => seconds = count,
            'Y' => days = days.saturating_add(count.saturating_mul(365)),
            _ => return None,
        }
    }
    Some(CalDuration {
        days: weeks.saturating_mul(7).saturating_add(days),
        seconds: hours
            .saturating_mul(3600)
            .saturating_add(minutes.saturating_mul(60))
            .saturating_add(seconds),
    })
}

fn zone_from_tzid(tzid: &str) -> Option<TimeZone> {
    let tzid = tzid.trim().trim_matches('"');
    if let Some(tz) = named(tzid) {
        return Some(tz);
    }
    if tzid.eq_ignore_ascii_case("GMT") || tzid.eq_ignore_ascii_case("UTC") {
        return named("UTC");
    }
    if let Some(mapped) = windows_zone(tzid)
        && let Some(tz) = named(mapped)
    {
        return Some(tz);
    }
    let parts: Vec<&str> = tzid.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() >= 2 {
        let candidate = format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1]);
        if let Some(tz) = named(&candidate) {
            return Some(tz);
        }
    }
    None
}

fn windows_zone(name: &str) -> Option<&'static str> {
    Some(match name {
        "Aleutian Standard Time" => "America/Adak",
        "Hawaiian Standard Time" => "Pacific/Honolulu",
        "Alaskan Standard Time" => "America/Anchorage",
        "Pacific Standard Time" => "America/Los_Angeles",
        "US Mountain Standard Time" => "America/Phoenix",
        "Mountain Standard Time" => "America/Denver",
        "Central Standard Time" => "America/Chicago",
        "Eastern Standard Time" => "America/New_York",
        "US Eastern Standard Time" => "America/Indiana/Indianapolis",
        "Atlantic Standard Time" => "America/Halifax",
        "SA Pacific Standard Time" => "America/Bogota",
        "SA Western Standard Time" => "America/La_Paz",
        "Pacific SA Standard Time" => "America/Santiago",
        "E. South America Standard Time" => "America/Sao_Paulo",
        "Argentina Standard Time" => "America/Argentina/Buenos_Aires",
        "Newfoundland Standard Time" => "America/St_Johns",
        "GMT Standard Time" => "Europe/London",
        "Greenwich Standard Time" => "Atlantic/Reykjavik",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Romance Standard Time" => "Europe/Paris",
        "Central European Standard Time" => "Europe/Warsaw",
        "W. Central Africa Standard Time" => "Africa/Lagos",
        "GTB Standard Time" => "Europe/Bucharest",
        "Egypt Standard Time" => "Africa/Cairo",
        "South Africa Standard Time" => "Africa/Johannesburg",
        "FLE Standard Time" => "Europe/Kyiv",
        "Israel Standard Time" => "Asia/Jerusalem",
        "Russian Standard Time" => "Europe/Moscow",
        "Arab Standard Time" => "Asia/Riyadh",
        "E. Africa Standard Time" => "Africa/Nairobi",
        "India Standard Time" => "Asia/Kolkata",
        "SE Asia Standard Time" => "Asia/Bangkok",
        "China Standard Time" => "Asia/Shanghai",
        "Singapore Standard Time" => "Asia/Singapore",
        "Taipei Standard Time" => "Asia/Taipei",
        "W. Australia Standard Time" => "Australia/Perth",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "Korea Standard Time" => "Asia/Seoul",
        "AUS Central Standard Time" => "Australia/Darwin",
        "Cen. Australia Standard Time" => "Australia/Adelaide",
        "AUS Eastern Standard Time" => "Australia/Sydney",
        "E. Australia Standard Time" => "Australia/Brisbane",
        "Tasmania Standard Time" => "Australia/Hobart",
        "New Zealand Standard Time" => "Pacific/Auckland",
        "UTC" | "Coordinated Universal Time" => "UTC",
        _ => return None,
    })
}

fn from_naive(naive: DateTime, anchor: &Anchor, zone: &TimeZone) -> Timestamp {
    match anchor {
        Anchor::Zoned(tz) => zone_to_utc(naive, tz),
        Anchor::Utc => utc(naive),
        Anchor::Floating => zone_to_utc(naive, zone),
    }
}

/// A local time the clocks skip moves an hour later.
fn zone_to_utc(naive: DateTime, tz: &TimeZone) -> Timestamp {
    earliest(tz, naive)
        .or_else(|| {
            let next = naive.checked_add(SignedDuration::from_secs(3600)).ok()?;
            earliest(tz, next)
        })
        .unwrap_or_else(|| utc(naive))
}

fn to_naive(instant: Timestamp, anchor: &Anchor, zone: &TimeZone) -> DateTime {
    match anchor {
        Anchor::Zoned(tz) => tz.to_datetime(instant),
        Anchor::Utc => Offset::UTC.to_datetime(instant),
        Anchor::Floating => zone.to_datetime(instant),
    }
}

fn parse_rule(value: &str, anchor: &Anchor, zone: &TimeZone) -> Option<Rule> {
    let mut freq = None;
    let mut interval = 1i64;
    let mut count = None;
    let mut until = None;
    let mut by_day = Vec::new();
    let mut by_month_day = Vec::new();
    let mut by_month = Vec::new();
    let mut by_year_day = Vec::new();
    let mut by_week_no = Vec::new();
    let mut by_hour = Vec::new();
    let mut by_minute = Vec::new();
    let mut by_set_pos = Vec::new();
    let mut wkst = Weekday::Monday;
    let mut unhonored = None;
    for part in value.split(';') {
        let Some((key, val)) = part.split_once('=') else {
            continue;
        };
        let key = key.to_ascii_uppercase();
        match key.as_str() {
            "FREQ" => freq = parse_freq(val),
            "INTERVAL" => interval = val.parse::<i64>().unwrap_or(1).max(1),
            "COUNT" => count = val.parse().ok(),
            "UNTIL" => until = parse_stamp(val, &[], anchor, zone),
            "BYDAY" => match parse_byday(val) {
                days if days.is_empty() => note_unhonored(&mut unhonored, &key),
                days => by_day = days,
            },
            "BYMONTHDAY" => match kept_ints(val, |day| day != 0 && (-31..=31).contains(&day)) {
                Some(days) => by_month_day = days,
                None => note_unhonored(&mut unhonored, &key),
            },
            "BYMONTH" => match kept_ints(val, |month| (1..=12).contains(&month)) {
                Some(months) => by_month = months,
                None => note_unhonored(&mut unhonored, &key),
            },
            "BYYEARDAY" => match kept_ints(val, |day| day != 0 && (-366..=366).contains(&day)) {
                Some(days) => by_year_day = days,
                None => note_unhonored(&mut unhonored, &key),
            },
            "BYWEEKNO" => match kept_ints(val, |week| week != 0 && (-53..=53).contains(&week)) {
                Some(weeks) => by_week_no = weeks,
                None => note_unhonored(&mut unhonored, &key),
            },
            "BYHOUR" => match kept_ints(val, |hour| (0..24).contains(&hour)) {
                Some(hours) => by_hour = hours,
                None => note_unhonored(&mut unhonored, &key),
            },
            "BYMINUTE" => match kept_ints(val, |minute| (0..60).contains(&minute)) {
                Some(minutes) => by_minute = minutes,
                None => note_unhonored(&mut unhonored, &key),
            },
            "BYSETPOS" => match kept_ints(val, |pos| pos != 0) {
                Some(positions) => by_set_pos = positions,
                None => note_unhonored(&mut unhonored, &key),
            },
            "WKST" => wkst = weekday_token(val).unwrap_or(Weekday::Monday),
            _ => note_unhonored(&mut unhonored, &key),
        }
    }
    let freq = freq?;
    // A numbered weekday is only defined for months and years. Elsewhere it would match
    // every one of those weekdays, which is a wider series than the rule asked for.
    if by_day.iter().any(|day| day.nth.is_some()) && !matches!(freq, Freq::Monthly | Freq::Yearly) {
        note_unhonored(&mut unhonored, "BYDAY");
    }
    Some(Rule {
        freq,
        interval,
        count,
        until,
        by_day,
        by_month_day,
        by_month,
        by_year_day,
        by_week_no,
        by_hour,
        by_minute,
        by_set_pos,
        wkst,
        unhonored,
    })
}

fn note_unhonored(slot: &mut Option<String>, part: &str) {
    if slot.is_none() {
        *slot = Some(part.to_string());
    }
}

/// The numbers in a list that `keep` accepts, in the type the rule stores them as (`keep`
/// holds them to its range).
fn kept_ints<T: TryFrom<i32>>(value: &str, keep: impl Fn(i32) -> bool) -> Option<Vec<T>> {
    let parsed = parse_ints(value);
    if parsed.is_empty() {
        return None;
    }
    let kept: Vec<T> = parsed
        .into_iter()
        .filter(|number| keep(*number))
        .filter_map(|number| T::try_from(number).ok())
        .collect();
    if kept.is_empty() { None } else { Some(kept) }
}

fn parse_freq(value: &str) -> Option<Freq> {
    Some(match value.to_ascii_uppercase().as_str() {
        "MINUTELY" => Freq::Minutely,
        "HOURLY" => Freq::Hourly,
        "DAILY" => Freq::Daily,
        "WEEKLY" => Freq::Weekly,
        "MONTHLY" => Freq::Monthly,
        "YEARLY" => Freq::Yearly,
        _ => return None,
    })
}

fn parse_byday(value: &str) -> Vec<ByDay> {
    value.split(',').filter_map(parse_byday_token).collect()
}

fn parse_byday_token(token: &str) -> Option<ByDay> {
    let token = token.trim();
    if let Some(weekday) = weekday_token(token) {
        return Some(ByDay { nth: None, weekday });
    }
    let split = token.len().checked_sub(2)?;
    let nth = token.get(..split)?;
    let day = token.get(split..)?;
    Some(ByDay {
        nth: Some(nth.parse().ok()?),
        weekday: weekday_token(day)?,
    })
}

fn weekday_token(token: &str) -> Option<Weekday> {
    Some(match token.to_ascii_uppercase().as_str() {
        "MO" => Weekday::Monday,
        "TU" => Weekday::Tuesday,
        "WE" => Weekday::Wednesday,
        "TH" => Weekday::Thursday,
        "FR" => Weekday::Friday,
        "SA" => Weekday::Saturday,
        "SU" => Weekday::Sunday,
        _ => return None,
    })
}

fn parse_ints(value: &str) -> Vec<i32> {
    value
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect()
}

fn expand_group(
    master: &RawEvent,
    overrides: &[RawEvent],
    window: &Window,
    zone: &TimeZone,
) -> Vec<Event> {
    let Some((start, end)) = span(master, zone) else {
        return Vec::new();
    };
    // A DURATION's days stay civil. An end time is a fixed length, measured on the first instance.
    let duration = match master.duration {
        Some(duration) if master.end.is_none() => positive_duration(duration),
        _ => positive_duration(duration_between(start, end)),
    };
    let mut produced = match &master.rule {
        Some(rule) => generate(master, rule, window, zone),
        None => vec![start],
    };
    produced.extend(master.rdates.iter().copied());
    produced = dedup_stamps(produced, &master.anchor, zone);
    produced.retain(|stamp| {
        !master
            .exdates
            .iter()
            .any(|ex| same_stamp(*stamp, *ex, &master.anchor, zone))
    });
    let mut events = Vec::new();
    for stamp in produced {
        if overrides.iter().any(|extra| {
            extra
                .recurrence_id
                .is_some_and(|id| same_stamp(stamp, id, &master.anchor, zone))
        }) {
            continue;
        }
        let end = add_duration(stamp, duration, &master.anchor, zone);
        if let Some(event) = build_event(master, stamp, end, window) {
            events.push(event);
        }
    }
    for extra in overrides {
        if is_cancelled(&extra.status) || extra.declined {
            continue;
        }
        let merged = overlay(master, extra);
        let Some((start, end)) = span(&merged, zone) else {
            continue;
        };
        let end = if extra.end.is_none() && extra.duration.is_none() {
            add_duration(start, duration, &merged.anchor, zone)
        } else {
            end
        };
        if let Some(event) = build_event(&merged, start, end, window) {
            events.push(event);
        }
    }
    events
}

fn overlay(master: &RawEvent, extra: &RawEvent) -> RawEvent {
    let mut event = master.clone();
    event.start = extra.start;
    event.end = extra.end;
    event.duration = extra.duration.or(master.duration);
    if !extra.summary.is_empty() {
        event.summary.clone_from(&extra.summary);
    }
    if !extra.location.is_empty() {
        event.location.clone_from(&extra.location);
    }
    if !extra.description.is_empty() {
        event.description.clone_from(&extra.description);
    }
    if !extra.url.is_empty() {
        event.url.clone_from(&extra.url);
    }
    if !extra.conference.is_empty() {
        event.conference.clone_from(&extra.conference);
    }
    if !extra.status.is_empty() {
        event.status.clone_from(&extra.status);
    }
    event.declined = extra.declined;
    event.rule = None;
    event.recurrence_id = extra.recurrence_id;
    event.exdates.clear();
    event.rdates.clear();
    event
}

fn span(raw: &RawEvent, zone: &TimeZone) -> Option<(Stamp, Stamp)> {
    let start = raw.start;
    if let Some(end) = raw.end {
        return Some((start, end));
    }
    if let Some(duration) = raw.duration {
        return Some((start, add_duration(start, duration, &raw.anchor, zone)));
    }
    let end = match start {
        Stamp::Date(date) => Stamp::Date(add_days(date, 1).unwrap_or(date)),
        Stamp::Instant(instant) => Stamp::Instant(instant),
    };
    Some((start, end))
}

fn duration_between(start: Stamp, end: Stamp) -> CalDuration {
    match (start, end) {
        (Stamp::Instant(start), Stamp::Instant(end)) => CalDuration {
            days: 0,
            seconds: end.duration_since(start).as_secs(),
        },
        (Stamp::Date(start), Stamp::Date(end)) => CalDuration {
            days: end.duration_since(start).as_secs() / 86_400,
            seconds: 0,
        },
        _ => CalDuration {
            days: 0,
            seconds: 0,
        },
    }
}

fn positive_duration(duration: CalDuration) -> CalDuration {
    if duration.days < 0 || (duration.days == 0 && duration.seconds < 0) {
        CalDuration {
            days: 0,
            seconds: 0,
        }
    } else {
        duration
    }
}

fn add_duration(start: Stamp, duration: CalDuration, anchor: &Anchor, zone: &TimeZone) -> Stamp {
    match start {
        Stamp::Date(date) => {
            let days = if duration.days > 0 {
                duration.days
            } else if duration.seconds > 0 {
                1
            } else {
                0
            };
            Stamp::Date(add_days(date, days).unwrap_or(date))
        }
        Stamp::Instant(instant) => {
            if duration.days == 0 {
                let seconds = SignedDuration::from_secs(duration.seconds);
                return Stamp::Instant(instant.checked_add(seconds).unwrap_or(instant));
            }
            let naive = to_naive(instant, anchor, zone);
            let Some(shifted) = add_days(naive.date(), duration.days).and_then(|date| {
                date.to_datetime(naive.time())
                    .checked_add(SignedDuration::from_secs(duration.seconds))
                    .ok()
            }) else {
                return Stamp::Instant(instant);
            };
            Stamp::Instant(from_naive(shifted, anchor, zone))
        }
    }
}

/// The stamps in order, less any that [`same_stamp`] calls the same as one already kept. Kept
/// stamps are looked up by key, since a series a minute apart has tens of thousands.
fn dedup_stamps(stamps: Vec<Stamp>, anchor: &Anchor, zone: &TimeZone) -> Vec<Stamp> {
    let mut dates = HashSet::new();
    let mut seconds = HashSet::new();
    let mut instant_dates = HashSet::new();
    let mut kept = Vec::new();
    for stamp in stamps {
        let new = match stamp {
            Stamp::Date(date) => !instant_dates.contains(&date) && dates.insert(date),
            Stamp::Instant(instant) => {
                let date = to_naive(instant, anchor, zone).date();
                !dates.contains(&date) && seconds.insert(instant.as_second()) && {
                    instant_dates.insert(date);
                    true
                }
            }
        };
        if new {
            kept.push(stamp);
        }
    }
    kept
}

fn same_stamp(a: Stamp, b: Stamp, anchor: &Anchor, zone: &TimeZone) -> bool {
    match (a, b) {
        (Stamp::Date(a), Stamp::Date(b)) => a == b,
        (Stamp::Instant(a), Stamp::Instant(b)) => a.as_second() == b.as_second(),
        (Stamp::Date(date), Stamp::Instant(instant))
        | (Stamp::Instant(instant), Stamp::Date(date)) => {
            to_naive(instant, anchor, zone).date() == date
        }
    }
}

struct When<'a> {
    anchor: &'a Anchor,
    zone: &'a TimeZone,
    date_only: bool,
}

fn generate(master: &RawEvent, rule: &Rule, window: &Window, zone: &TimeZone) -> Vec<Stamp> {
    if let Some(part) = &rule.unhonored {
        log::warn!("calendar recurrence skips {part}");
        return vec![master.start];
    }
    let Some(start_naive) = stamp_naive(master.start, &master.anchor, zone) else {
        return vec![master.start];
    };
    let hard_end = rule
        .until
        .and_then(|until| stamp_naive(until, &master.anchor, zone))
        .unwrap_or_else(|| to_naive(window.end, &master.anchor, zone));
    let hard_end = hard_end.min(to_naive(window.end, &master.anchor, zone));
    let two_days_before = window
        .start
        .checked_sub(SignedDuration::from_secs(2 * 86_400))
        .unwrap_or(Timestamp::MIN);
    let not_before = to_naive(two_days_before, &master.anchor, zone);
    let when = When {
        anchor: &master.anchor,
        zone,
        date_only: matches!(master.start, Stamp::Date(_)),
    };
    let mut times = match rule.freq {
        Freq::Minutely => gen_stepped(
            start_naive,
            hard_end,
            not_before,
            SignedDuration::from_secs(rule.interval.saturating_mul(60)),
            rule,
            &when,
            true,
        ),
        Freq::Hourly => gen_stepped(
            start_naive,
            hard_end,
            not_before,
            SignedDuration::from_secs(rule.interval.saturating_mul(3600)),
            rule,
            &when,
            true,
        ),
        Freq::Daily => gen_stepped(
            start_naive,
            hard_end,
            not_before,
            SignedDuration::from_secs(rule.interval.saturating_mul(86_400)),
            rule,
            &when,
            false,
        ),
        Freq::Weekly => gen_weekly(start_naive, hard_end, rule, &when),
        Freq::Monthly => gen_monthly(start_naive, hard_end, rule, &when),
        Freq::Yearly => gen_yearly(start_naive, hard_end, rule, &when),
    };
    times.sort();
    times.dedup();
    times
        .into_iter()
        .map(|naive| {
            if when.date_only {
                Stamp::Date(naive.date())
            } else {
                Stamp::Instant(from_naive(naive, &master.anchor, zone))
            }
        })
        .collect()
}

fn stamp_naive(stamp: Stamp, anchor: &Anchor, zone: &TimeZone) -> Option<DateTime> {
    Some(match stamp {
        Stamp::Instant(instant) => to_naive(instant, anchor, zone),
        Stamp::Date(date) => date.to_datetime(Time::MIN),
    })
}

fn filters_empty(rule: &Rule) -> bool {
    rule.by_day.is_empty()
        && rule.by_month_day.is_empty()
        && rule.by_month.is_empty()
        && rule.by_year_day.is_empty()
        && rule.by_week_no.is_empty()
        && rule.by_hour.is_empty()
        && rule.by_minute.is_empty()
        && rule.by_set_pos.is_empty()
}

fn gen_stepped(
    start: DateTime,
    hard_end: DateTime,
    not_before: DateTime,
    step: SignedDuration,
    rule: &Rule,
    when: &When,
    jump: bool,
) -> Vec<DateTime> {
    let mut out = Vec::new();
    let mut seen = 0u32;
    let mut cursor = start;
    // Jumping counts every step, including a local time that does not exist, so only UTC uses it.
    if jump && filters_empty(rule) && matches!(when.anchor, Anchor::Utc) && start < not_before {
        let steps = steps_between(start, not_before, step);
        // More steps than a count can hold are past any COUNT.
        let skipped = u32::try_from(steps).unwrap_or(u32::MAX);
        if rule.count.is_some_and(|max| skipped >= max) {
            return out;
        }
        if let Some(next) = add_steps(start, step, steps) {
            cursor = next;
            seen = skipped;
        }
    }
    let mut guard = 0u32;
    while cursor <= hard_end && guard < 100_000 {
        guard += 1;
        if occurrence_ok(cursor, rule) && time_exists(cursor, when) {
            for time in select_setpos(vec![cursor], &rule.by_set_pos) {
                seen += 1;
                if rule.count.is_some_and(|max| seen > max) {
                    return out;
                }
                out.push(time);
            }
        }
        let Ok(next) = cursor.checked_add(step) else {
            break;
        };
        if next <= cursor {
            break;
        }
        cursor = next;
    }
    out
}

fn steps_between(start: DateTime, target: DateTime, step: SignedDuration) -> i64 {
    let step_secs = step.as_secs();
    if step_secs <= 0 || target <= start {
        return 0;
    }
    target.duration_since(start).as_secs() / step_secs
}

fn add_steps(start: DateTime, step: SignedDuration, steps: i64) -> Option<DateTime> {
    let secs = step.as_secs().checked_mul(steps)?;
    start.checked_add(SignedDuration::from_secs(secs)).ok()
}

fn gen_weekly(start: DateTime, hard_end: DateTime, rule: &Rule, when: &When) -> Vec<DateTime> {
    let days: Vec<Weekday> = if rule.by_day.is_empty() {
        vec![start.weekday()]
    } else {
        rule.by_day.iter().map(|day| day.weekday).collect()
    };
    let origin = week_start(start.date(), rule.wkst);
    let mut out = Vec::new();
    let mut seen = 0u32;
    let mut week = 0i64;
    while week < 20_000 {
        let Some(week_date) = add_days(origin, week * 7) else {
            break;
        };
        if week_date > hard_end.date() {
            break;
        }
        let mut batch = Vec::new();
        for day in &days {
            let offset = weekday_offset(*day, rule.wkst);
            let Some(date) = add_days(origin, week * 7 + offset) else {
                continue;
            };
            let time = date.to_datetime(start.time());
            if occurrence_ok(time, rule) {
                batch.push(time);
            }
        }
        batch.sort();
        batch.dedup();
        let batch = select_setpos(batch, &rule.by_set_pos);
        if !accept_times(&mut out, &mut seen, batch, start, hard_end, rule, when) {
            break;
        }
        week += rule.interval;
    }
    out
}

fn week_start(date: Date, wkst: Weekday) -> Date {
    let back = weekday_offset(date.weekday(), wkst);
    add_days(date, -back).unwrap_or(date)
}

fn weekday_offset(day: Weekday, wkst: Weekday) -> i64 {
    let day = i64::from(day.to_monday_zero_offset());
    let start = i64::from(wkst.to_monday_zero_offset());
    (day - start).rem_euclid(7)
}

fn gen_monthly(start: DateTime, hard_end: DateTime, rule: &Rule, when: &When) -> Vec<DateTime> {
    let mut out = Vec::new();
    let mut seen = 0u32;
    let first = start.date().first_of_month();
    let mut step = 0i32;
    while step < 2_400 {
        let Some(month_start) = Span::new()
            .try_months(step)
            .ok()
            .and_then(|months| first.checked_add(months).ok())
        else {
            break;
        };
        if month_start > hard_end.date() {
            break;
        }
        let (year, month) = (month_start.year(), month_start.month());
        if month_ok_month(month, rule) {
            let batch = select_setpos(month_times(year, month, start, rule), &rule.by_set_pos);
            if !accept_times(&mut out, &mut seen, batch, start, hard_end, rule, when) {
                break;
            }
        }
        let Some(next) = next_step(step, rule.interval) else {
            break;
        };
        step = next;
    }
    out
}

fn gen_yearly(start: DateTime, hard_end: DateTime, rule: &Rule, when: &When) -> Vec<DateTime> {
    let mut out = Vec::new();
    let mut seen = 0u32;
    let mut year = i32::from(start.year());
    // A year's weeks are its own, so its first can start in the December before it.
    let by_week = rule.by_month.is_empty() && !rule.by_week_no.is_empty();
    let last = i32::from(hard_end.year()) + i32::from(by_week);
    let mut guard = 0i32;
    while year <= last && guard < 500 {
        guard += 1;
        let Ok(this) = i16::try_from(year) else {
            break;
        };
        let mut batch = Vec::new();
        if by_week {
            batch.extend(week_no_times(this, start, rule));
        } else {
            let months = if rule.by_month.is_empty() {
                vec![start.month()]
            } else {
                rule.by_month.clone()
            };
            for month in months {
                batch.extend(month_times(this, month, start, rule));
            }
        }
        batch.sort();
        batch.dedup();
        let batch = select_setpos(batch, &rule.by_set_pos);
        if !accept_times(&mut out, &mut seen, batch, start, hard_end, rule, when) {
            break;
        }
        let Some(next) = next_step(year, rule.interval) else {
            break;
        };
        year = next;
    }
    out
}

/// The days of the year's weeks that BYWEEKNO names. Without a day to pick, each week gives
/// DTSTART's weekday.
fn week_no_times(year: i16, start: DateTime, rule: &Rule) -> Vec<DateTime> {
    let Some(first) = week1_start(year, rule.wkst) else {
        return Vec::new();
    };
    let Some(total) = weeks_in_year(year.into(), rule.wkst) else {
        return Vec::new();
    };
    let any_day =
        !rule.by_day.is_empty() || !rule.by_month_day.is_empty() || !rule.by_year_day.is_empty();
    let mut batch = Vec::new();
    for want in &rule.by_week_no {
        let number = if *want > 0 { *want } else { total + *want + 1 };
        if !(1..=total).contains(&number) {
            continue;
        }
        for day in 0..7 {
            let Some(date) = add_days(first, i64::from(number - 1) * 7 + day) else {
                continue;
            };
            let time = date.to_datetime(start.time());
            if (any_day || date.weekday() == start.weekday()) && occurrence_ok(time, rule) {
                batch.push(time);
            }
        }
    }
    batch
}

/// None once an interval too big to count would carry the series past any date.
fn next_step(step: i32, interval: i64) -> Option<i32> {
    step.checked_add(i32::try_from(interval).ok()?)
}

fn month_ok_month(month: i8, rule: &Rule) -> bool {
    rule.by_month.is_empty() || rule.by_month.contains(&month)
}

fn month_times(year: i16, month: i8, start: DateTime, rule: &Rule) -> Vec<DateTime> {
    let mut batch = Vec::new();
    for date in month_dates(year, month, start, rule) {
        let time = date.to_datetime(start.time());
        if occurrence_ok(time, rule) {
            batch.push(time);
        }
    }
    batch.sort();
    batch.dedup();
    batch
}

/// Keeps occurrences inside the window and the count. Times the zone skips are not counted.
/// False means the series is finished.
fn accept_times(
    out: &mut Vec<DateTime>,
    seen: &mut u32,
    times: Vec<DateTime>,
    start: DateTime,
    hard_end: DateTime,
    rule: &Rule,
    when: &When,
) -> bool {
    for time in times {
        if time < start {
            continue;
        }
        if time > hard_end {
            return false;
        }
        if !time_exists(time, when) {
            continue;
        }
        *seen += 1;
        if rule.count.is_some_and(|max| *seen > max) {
            return false;
        }
        out.push(time);
    }
    true
}

fn time_exists(naive: DateTime, when: &When) -> bool {
    if when.date_only {
        return true;
    }
    let zone = match when.anchor {
        Anchor::Utc => return true,
        Anchor::Zoned(tz) => tz,
        Anchor::Floating => when.zone,
    };
    !matches!(
        zone.to_ambiguous_timestamp(naive).offset(),
        AmbiguousOffset::Gap { .. }
    )
}

fn select_setpos(times: Vec<DateTime>, positions: &[i32]) -> Vec<DateTime> {
    if positions.is_empty() {
        return times;
    }
    let len = times.len() as i32;
    let mut picked = Vec::new();
    for pos in positions {
        let index = if *pos > 0 { *pos - 1 } else { len + *pos };
        if (0..len).contains(&index) {
            picked.push(times[index as usize]);
        }
    }
    picked.sort();
    picked.dedup();
    picked
}

fn occurrence_ok(time: DateTime, rule: &Rule) -> bool {
    (rule.by_month.is_empty() || rule.by_month.contains(&time.month()))
        && month_day_matches(time.date(), &rule.by_month_day)
        && year_day_matches(time.date(), &rule.by_year_day)
        && week_matches(time.date(), &rule.by_week_no, rule.wkst)
        && (rule.by_hour.is_empty() || rule.by_hour.contains(&time.hour()))
        && (rule.by_minute.is_empty() || rule.by_minute.contains(&time.minute()))
        && byday_matches(time.date(), rule)
}

fn month_day_matches(date: Date, days: &[i32]) -> bool {
    days.is_empty()
        || days
            .iter()
            .any(|day| month_day(date.year(), date.month(), *day) == Some(date))
}

fn year_day_matches(date: Date, days: &[i32]) -> bool {
    if days.is_empty() {
        return true;
    }
    let last = i32::from(date.days_in_year());
    let ordinal = i32::from(date.day_of_year());
    days.iter().any(|day| {
        let want = if *day > 0 { *day } else { last + *day + 1 };
        want == ordinal
    })
}

fn week_matches(date: Date, weeks: &[i32], wkst: Weekday) -> bool {
    if weeks.is_empty() {
        return true;
    }
    let Some((year, week)) = week_no(date, wkst) else {
        return false;
    };
    let total = weeks_in_year(year, wkst).unwrap_or(week);
    weeks.iter().any(|want| {
        let number = if *want > 0 { *want } else { total + *want + 1 };
        number == week
    })
}

fn byday_matches(date: Date, rule: &Rule) -> bool {
    rule.by_day.is_empty()
        || rule
            .by_day
            .iter()
            .any(|day| day.weekday == date.weekday() && nth_matches(date, day.nth))
}

fn nth_matches(date: Date, nth: Option<i8>) -> bool {
    let Some(nth) = nth else {
        return true;
    };
    nth_weekday(date.year(), date.month(), nth, date.weekday()) == Some(date)
}

/// Week 1 is the first week, starting on `wkst`, with at least four days in the year.
fn week_no(date: Date, wkst: Weekday) -> Option<(i32, i32)> {
    let this = date.year();
    for year in [this + 1, this, this - 1] {
        let start = week1_start(year, wkst)?;
        let next = week1_start(year + 1, wkst)?;
        if date >= start && date < next {
            let week = start.until(date).ok()?.get_days() / 7 + 1;
            return Some((year.into(), week));
        }
    }
    None
}

fn weeks_in_year(year: i32, wkst: Weekday) -> Option<i32> {
    let year = i16::try_from(year).ok()?;
    let start = week1_start(year, wkst)?;
    let next = week1_start(year + 1, wkst)?;
    Some(start.until(next).ok()?.get_days() / 7)
}

fn week1_start(year: i16, wkst: Weekday) -> Option<Date> {
    let jan1 = Date::new(year, 1, 1).ok()?;
    let start = week_start(jan1, wkst);
    if weekday_offset(jan1.weekday(), wkst) <= 3 {
        Some(start)
    } else {
        add_days(start, 7)
    }
}

fn month_dates(year: i16, month: i8, start: DateTime, rule: &Rule) -> Vec<Date> {
    if !rule.by_day.is_empty() {
        let mut dates = Vec::new();
        for day in &rule.by_day {
            if let Some(nth) = day.nth {
                if let Some(date) = nth_weekday(year, month, nth, day.weekday) {
                    dates.push(date);
                }
            } else {
                dates.extend(weekdays_in_month(year, month, day.weekday));
            }
        }
        dates.sort();
        dates.dedup();
        return dates;
    }
    if !rule.by_month_day.is_empty() {
        return rule
            .by_month_day
            .iter()
            .filter_map(|day| month_day(year, month, *day))
            .collect();
    }
    Date::new(year, month, start.day()).into_iter().collect()
}

/// The month's `nth` `weekday`, counting from its end when `nth` is negative.
fn nth_weekday(year: i16, month: i8, nth: i8, weekday: Weekday) -> Option<Date> {
    Date::new(year, month, 1)
        .ok()?
        .nth_weekday_of_month(nth, weekday)
        .ok()
}

fn weekdays_in_month(year: i16, month: i8, weekday: Weekday) -> Vec<Date> {
    let mut out = Vec::new();
    let Ok(mut date) = Date::new(year, month, 1) else {
        return out;
    };
    while date.month() == month {
        if date.weekday() == weekday {
            out.push(date);
        }
        let Some(next) = add_days(date, 1) else {
            break;
        };
        date = next;
    }
    out
}

/// The month's `day`, counting from its end when `day` is negative.
fn month_day(year: i16, month: i8, day: i32) -> Option<Date> {
    let first = Date::new(year, month, 1).ok()?;
    let number = match day {
        0 => return None,
        1.. => day,
        _ => i32::from(first.last_of_month().day()) + day + 1,
    };
    Date::new(year, month, i8::try_from(number).ok()?).ok()
}

fn build_event(raw: &RawEvent, start: Stamp, end: Stamp, window: &Window) -> Option<Event> {
    let meeting = meeting_link(&raw.conference, &raw.url, &raw.location, &raw.description);
    let title = if raw.summary.trim().is_empty() {
        "(No title)".to_string()
    } else {
        raw.summary.trim().chars().take(500).collect()
    };
    let location: String = raw.location.trim().chars().take(500).collect();
    match start {
        Stamp::Date(start_date) => {
            let end_date = match end {
                Stamp::Date(date) if date > start_date => date,
                _ => add_days(start_date, 1).unwrap_or(start_date),
            };
            if start_date > window.end_date || end_date <= window.start_date {
                return None;
            }
            Some(Event {
                id: event_id(&raw.uid, start),
                feed_id: String::new(),
                color: String::new(),
                title,
                start_ms: utc(start_date.to_datetime(Time::MIN)).as_millisecond(),
                end_ms: utc(end_date.to_datetime(Time::MIN)).as_millisecond(),
                all_day: true,
                start_date: iso_date(start_date),
                end_date: iso_date(end_date),
                location,
                url: meeting
                    .as_ref()
                    .map(|item| item.url.clone())
                    .unwrap_or_default(),
                provider: meeting
                    .map(|item| item.provider.to_string())
                    .unwrap_or_default(),
            })
        }
        Stamp::Instant(start_at) => {
            let end_at = match end {
                Stamp::Instant(instant) => instant,
                Stamp::Date(_) => start_at,
            };
            if start_at > window.end || end_at < window.start {
                return None;
            }
            Some(Event {
                id: event_id(&raw.uid, start),
                feed_id: String::new(),
                color: String::new(),
                title,
                start_ms: start_at.as_millisecond(),
                end_ms: end_at.as_millisecond(),
                all_day: false,
                start_date: String::new(),
                end_date: String::new(),
                location,
                url: meeting
                    .as_ref()
                    .map(|item| item.url.clone())
                    .unwrap_or_default(),
                provider: meeting
                    .map(|item| item.provider.to_string())
                    .unwrap_or_default(),
            })
        }
    }
}

fn event_id(uid: &str, start: Stamp) -> String {
    let key = match start {
        Stamp::Instant(instant) => instant.as_second().to_string(),
        Stamp::Date(date) => date.strftime("%Y%m%d").to_string(),
    };
    if uid.is_empty() {
        format!("event-{key}")
    } else {
        format!("{uid}@{key}")
    }
}

fn iso_date(date: Date) -> String {
    date.strftime("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use jiff::civil::{date, datetime};

    use super::*;

    fn utc(year: i16, month: i8, day: i8, hour: i8, minute: i8, second: i8) -> Timestamp {
        Offset::UTC
            .to_timestamp(datetime(year, month, day, hour, minute, second, 0))
            .unwrap()
    }

    fn tz(name: &str) -> TimeZone {
        crate::zones::named(name).unwrap()
    }

    fn parse_at(ics: &str, owner: Option<&str>, zone: &TimeZone) -> Vec<Event> {
        parse_in(ics, owner, utc(2026, 11, 3, 18, 0, 0), zone)
    }

    fn parse_in(ics: &str, owner: Option<&str>, now: Timestamp, zone: &TimeZone) -> Vec<Event> {
        parse_events(ics, owner, now, zone).unwrap()
    }

    fn titles(events: &[Event]) -> Vec<&str> {
        events.iter().map(|event| event.title.as_str()).collect()
    }

    #[test]
    fn folded_lines_and_escaped_text() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:fold\n\
DTSTART:20261103T150000Z\n\
DTEND:20261103T160000Z\n\
SUMMARY:Design\n  \
review\\, part\\n2\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(ics, None, &TimeZone::UTC);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "Design review, part\n2");
    }

    #[test]
    fn utc_event_with_duration() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:dur\n\
DTSTART:20261103T150000Z\n\
DURATION:PT45M\n\
SUMMARY:Design review\n\
LOCATION:Room 4\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(ics, None, &TimeZone::UTC);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "Design review");
        assert_eq!(events[0].location, "Room 4");
        assert_eq!(
            events[0].start_ms,
            utc(2026, 11, 3, 15, 0, 0).as_millisecond()
        );
        assert_eq!(
            events[0].end_ms,
            utc(2026, 11, 3, 15, 45, 0).as_millisecond()
        );
        assert!(!events[0].all_day);
    }

    #[test]
    fn tzid_and_windows_zone_and_floating() {
        let new_york = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:ny\n\
DTSTART;TZID=America/New_York:20261103T090000\n\
DTEND;TZID=America/New_York:20261103T100000\n\
SUMMARY:East\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(new_york, None, &TimeZone::UTC);
        assert_eq!(
            events[0].start_ms,
            utc(2026, 11, 3, 14, 0, 0).as_millisecond()
        );
        assert_eq!(
            events[0].end_ms,
            utc(2026, 11, 3, 15, 0, 0).as_millisecond()
        );

        let pacific = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:pt\n\
DTSTART;TZID=Pacific Standard Time:20261103T090000\n\
DTEND;TZID=Pacific Standard Time:20261103T100000\n\
SUMMARY:West\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(pacific, None, &TimeZone::UTC);
        assert_eq!(
            events[0].start_ms,
            utc(2026, 11, 3, 17, 0, 0).as_millisecond()
        );

        let floating = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:float\n\
DTSTART:20261103T090000\n\
DTEND:20261103T100000\n\
SUMMARY:Float\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(floating, None, &tz("America/New_York"));
        assert_eq!(
            events[0].start_ms,
            utc(2026, 11, 3, 14, 0, 0).as_millisecond()
        );
        assert_eq!(
            events[0].end_ms,
            utc(2026, 11, 3, 15, 0, 0).as_millisecond()
        );
    }

    #[test]
    fn all_day_event_covers_its_dates() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:day\n\
DTSTART;VALUE=DATE:20261103\n\
DTEND;VALUE=DATE:20261105\n\
SUMMARY:Offsite\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(ics, None, &TimeZone::UTC);
        assert_eq!(events.len(), 1);
        assert!(events[0].all_day);
        assert_eq!(events[0].start_date, "2026-11-03");
        assert_eq!(events[0].end_date, "2026-11-05");
        assert_eq!(events[0].title, "Offsite");
    }

    #[test]
    fn recurrence_exdate_override_and_count() {
        assert_eq!(date(2026, 11, 3).weekday(), Weekday::Tuesday);
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:series\n\
DTSTART:20261102T150000Z\n\
DTEND:20261102T160000Z\n\
RRULE:FREQ=WEEKLY;BYDAY=MO,WE,TH\n\
EXDATE:20261105T150000Z\n\
SUMMARY:Standup\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:series\n\
RECURRENCE-ID:20261102T150000Z\n\
DTSTART:20261102T170000Z\n\
DTEND:20261102T180000Z\n\
SUMMARY:Standup moved\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:daily\n\
DTSTART:20261104T120000Z\n\
DTEND:20261104T123000Z\n\
RRULE:FREQ=DAILY;COUNT=1\n\
SUMMARY:Once\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(ics, None, &TimeZone::UTC);
        assert_eq!(titles(&events), ["Standup moved", "Once", "Standup"]);
        let moved = events
            .iter()
            .find(|event| event.title == "Standup moved")
            .unwrap();
        assert_eq!(moved.start_ms, utc(2026, 11, 2, 17, 0, 0).as_millisecond());
        let standup = events
            .iter()
            .find(|event| event.title == "Standup")
            .unwrap();
        assert_eq!(
            standup.start_ms,
            utc(2026, 11, 4, 15, 0, 0).as_millisecond()
        );
        assert!(
            events
                .iter()
                .all(|event| event.start_ms != utc(2026, 11, 2, 15, 0, 0).as_millisecond())
        );
        assert!(
            events
                .iter()
                .all(|event| event.start_ms != utc(2026, 11, 5, 15, 0, 0).as_millisecond())
        );
    }

    #[test]
    fn monthly_first_tuesday_and_cancelled_instance() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:first\n\
DTSTART:20261103T150000Z\n\
DTEND:20261103T160000Z\n\
RRULE:FREQ=MONTHLY;BYDAY=1TU\n\
SUMMARY:First Tuesday\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:daily\n\
DTSTART:20261102T120000Z\n\
DTEND:20261102T130000Z\n\
RRULE:FREQ=DAILY\n\
SUMMARY:Daily\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:daily\n\
RECURRENCE-ID:20261103T120000Z\n\
DTSTART:20261103T120000Z\n\
STATUS:CANCELLED\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(ics, None, &TimeZone::UTC);
        assert!(events.iter().any(|event| event.title == "First Tuesday"));
        let daily: Vec<i64> = events
            .iter()
            .filter(|event| event.title == "Daily")
            .map(|event| event.start_ms)
            .collect();
        assert!(daily.contains(&utc(2026, 11, 2, 12, 0, 0).as_millisecond()));
        assert!(daily.contains(&utc(2026, 11, 4, 12, 0, 0).as_millisecond()));
        assert!(!daily.contains(&utc(2026, 11, 3, 12, 0, 0).as_millisecond()));
    }

    #[test]
    fn cancelled_series_and_declined_attendees() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:gone\n\
DTSTART:20261103T150000Z\n\
DTEND:20261103T160000Z\n\
STATUS:CANCELLED\n\
SUMMARY:Cancelled\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:me\n\
DTSTART:20261103T151500Z\n\
DTEND:20261103T161500Z\n\
SUMMARY:Mine\n\
ATTENDEE;PARTSTAT=DECLINED:mailto:me@example.com\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:other\n\
DTSTART:20261103T170000Z\n\
DTEND:20261103T180000Z\n\
SUMMARY:Keep other\n\
ATTENDEE;PARTSTAT=DECLINED:mailto:other@example.com\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let with_owner = parse_at(ics, Some("me@example.com"), &TimeZone::UTC);
        assert_eq!(titles(&with_owner), ["Keep other"]);
        let without = parse_at(ics, None, &TimeZone::UTC);
        assert_eq!(titles(&without), ["Mine", "Keep other"]);
    }

    #[test]
    fn an_event_prefers_its_conference_property() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:meet\n\
DTSTART:20261103T150000Z\n\
DTEND:20261103T160000Z\n\
SUMMARY:Design review\n\
X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\n\
DESCRIPTION:backup https://zoom.us/j/1\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(ics, None, &TimeZone::UTC);
        assert_eq!(events[0].provider, "Google Meet");
        assert_eq!(events[0].url, "https://meet.google.com/abc-defg-hij");
    }

    #[test]
    fn events_outside_the_window_are_left_out() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:old\n\
DTSTART:20261101T150000Z\n\
DTEND:20261101T160000Z\n\
SUMMARY:Old\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:soon\n\
DTSTART:20261104T150000Z\n\
DTEND:20261104T160000Z\n\
SUMMARY:Soon\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:far\n\
DTSTART:20261106T150000Z\n\
DTEND:20261106T160000Z\n\
SUMMARY:Far\n\
END:VEVENT\n\
END:VCALENDAR\n";
        assert_eq!(titles(&parse_at(ics, None, &TimeZone::UTC)), ["Soon"]);
    }

    #[test]
    fn a_page_that_is_not_a_feed_is_an_error() {
        let err = parse_events(
            "<html>login</html>",
            None,
            utc(2026, 11, 3, 18, 0, 0),
            &TimeZone::UTC,
        );
        assert!(err.is_err());
    }

    #[test]
    fn nth_weekday_counts_from_either_end() {
        assert_eq!(
            nth_weekday(2026, 11, 1, Weekday::Tuesday),
            Some(date(2026, 11, 3))
        );
        assert_eq!(
            nth_weekday(2026, 11, -1, Weekday::Friday),
            Some(date(2026, 11, 27))
        );
    }

    fn zoned(
        zone: &TimeZone,
        year: i16,
        month: i8,
        day: i8,
        hour: i8,
        minute: i8,
        second: i8,
    ) -> Timestamp {
        earliest(zone, datetime(year, month, day, hour, minute, second, 0)).unwrap()
    }

    #[test]
    fn cjk_and_emoji_in_an_event_do_not_panic() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:bad\n\
DTSTART:参加参加参加\n\
SUMMARY:壊れ\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
UID:cjk\n\
DTSTART:20261103T150000Z\n\
DTEND:20261103T160000Z\n\
SUMMARY:参加 🎉\n\
LOCATION:参加：https://meet.google.com/abc-defg-hij\n\
DESCRIPTION:🎉🎉 bring notes\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(ics, None, &TimeZone::UTC);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "参加 🎉");
        assert_eq!(events[0].provider, "Google Meet");
        assert_eq!(events[0].url, "https://meet.google.com/abc-defg-hij");
    }

    #[test]
    fn a_missing_local_time_is_skipped_before_count() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:gap\n\
DTSTART;TZID=America/New_York:20260307T023000\n\
DTEND;TZID=America/New_York:20260307T033000\n\
RRULE:FREQ=DAILY;COUNT=3\n\
SUMMARY:Early\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_in(
            ics,
            None,
            utc(2026, 3, 8, 18, 0, 0),
            &tz("America/New_York"),
        );
        let starts: Vec<i64> = events.iter().map(|event| event.start_ms).collect();
        let zone = tz("America/New_York");
        assert_eq!(
            starts,
            vec![
                zoned(&zone, 2026, 3, 7, 2, 30, 0).as_millisecond(),
                zoned(&zone, 2026, 3, 9, 2, 30, 0).as_millisecond(),
                zoned(&zone, 2026, 3, 10, 2, 30, 0).as_millisecond(),
            ]
        );
    }

    #[test]
    fn an_ambiguous_time_uses_the_earlier_offset() {
        let zone = tz("America/New_York");
        let naive = datetime(2026, 11, 1, 1, 30, 0, 0);
        let AmbiguousOffset::Fold { before, after } = zone.to_ambiguous_timestamp(naive).offset()
        else {
            panic!("01:30 should happen twice");
        };
        let (early, late) = (
            before.to_timestamp(naive).unwrap(),
            after.to_timestamp(naive).unwrap(),
        );
        assert!(early < late);
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:fall\n\
DTSTART;TZID=America/New_York:20261101T013000\n\
DTEND;TZID=America/New_York:20261101T023000\n\
SUMMARY:Fallback\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_in(ics, None, utc(2026, 11, 1, 18, 0, 0), &zone);
        assert_eq!(events[0].start_ms, early.as_millisecond());
    }

    #[test]
    fn a_one_day_duration_ends_at_the_same_local_time() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:p1d\n\
DTSTART;TZID=America/Denver:20260307T090000\n\
DURATION:P1D\n\
SUMMARY:Day\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let zone = tz("America/Denver");
        let events = parse_in(ics, None, utc(2026, 3, 7, 18, 0, 0), &zone);
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].start_ms,
            zoned(&zone, 2026, 3, 7, 9, 0, 0).as_millisecond()
        );
        assert_eq!(
            events[0].end_ms,
            zoned(&zone, 2026, 3, 8, 9, 0, 0).as_millisecond()
        );
    }

    #[test]
    fn floating_times_use_the_offset_on_their_own_date() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:float\n\
DTSTART:20260307T090000\n\
DTEND:20260308T090000\n\
SUMMARY:Float\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let zone = tz("America/Denver");
        let events = parse_in(ics, None, utc(2026, 3, 7, 18, 0, 0), &zone);
        assert_eq!(
            events[0].start_ms,
            zoned(&zone, 2026, 3, 7, 9, 0, 0).as_millisecond()
        );
        assert_eq!(
            events[0].end_ms,
            zoned(&zone, 2026, 3, 8, 9, 0, 0).as_millisecond()
        );
    }

    #[test]
    fn selectors_limit_the_series() {
        let last = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:last\n\
DTSTART:20261102T150000Z\n\
DTEND:20261102T160000Z\n\
RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1\n\
SUMMARY:Last weekday\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_in(last, None, utc(2026, 11, 30, 18, 0, 0), &TimeZone::UTC);
        assert_eq!(
            events
                .iter()
                .map(|event| event.start_ms)
                .collect::<Vec<_>>(),
            vec![utc(2026, 11, 30, 15, 0, 0).as_millisecond()]
        );

        let firsts = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:firsts\n\
DTSTART:20261101T150000Z\n\
DTEND:20261101T160000Z\n\
RRULE:FREQ=DAILY;BYMONTHDAY=1\n\
SUMMARY:Month day\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_in(firsts, None, utc(2026, 11, 1, 18, 0, 0), &TimeZone::UTC);
        assert_eq!(
            events
                .iter()
                .map(|event| event.start_ms)
                .collect::<Vec<_>>(),
            vec![utc(2026, 11, 1, 15, 0, 0).as_millisecond()]
        );

        let both = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:both\n\
DTSTART:20261102T150000Z\n\
DTEND:20261102T160000Z\n\
RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYMONTHDAY=3\n\
SUMMARY:Third\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(both, None, &TimeZone::UTC);
        assert_eq!(
            events
                .iter()
                .map(|event| event.start_ms)
                .collect::<Vec<_>>(),
            vec![utc(2026, 11, 3, 15, 0, 0).as_millisecond()]
        );

        let hours = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:hour\n\
DTSTART:20261102T150000Z\n\
DTEND:20261102T160000Z\n\
RRULE:FREQ=DAILY;BYHOUR=9\n\
SUMMARY:Morning\n\
END:VEVENT\n\
END:VCALENDAR\n";
        assert!(parse_at(hours, None, &TimeZone::UTC).is_empty());

        assert_eq!(date(2026, 11, 3).day_of_year(), 307);
        let year_day = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:yday\n\
DTSTART:20261101T150000Z\n\
DTEND:20261101T160000Z\n\
RRULE:FREQ=DAILY;BYYEARDAY=307\n\
SUMMARY:Ordinal\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(year_day, None, &TimeZone::UTC);
        assert_eq!(
            events
                .iter()
                .map(|event| event.start_ms)
                .collect::<Vec<_>>(),
            vec![utc(2026, 11, 3, 15, 0, 0).as_millisecond()]
        );
    }

    #[test]
    fn an_unknown_recurrence_part_keeps_the_first_time_and_rdates() {
        let ics = "\
BEGIN:VCALENDAR\n\
BEGIN:VEVENT\n\
UID:part\n\
DTSTART:20261102T150000Z\n\
DTEND:20261102T160000Z\n\
RRULE:FREQ=DAILY;BYSECOND=0\n\
RDATE:20261104T150000Z\n\
SUMMARY:Limited\n\
END:VEVENT\n\
END:VCALENDAR\n";
        let events = parse_at(ics, None, &TimeZone::UTC);
        assert_eq!(
            events
                .iter()
                .map(|event| event.start_ms)
                .collect::<Vec<_>>(),
            vec![
                utc(2026, 11, 2, 15, 0, 0).as_millisecond(),
                utc(2026, 11, 4, 15, 0, 0).as_millisecond(),
            ]
        );
    }

    #[test]
    fn rdates_already_in_the_series_are_dropped() {
        let ics = feed(&[
            "UID:r\nDTSTART:20261102T150000Z\nDURATION:PT1H\nRRULE:FREQ=DAILY;COUNT=2\nRDATE:20261103T150000Z,20261104T150000Z,20261104T150000Z\nRDATE;VALUE=DATE:20261102,20261105\nSUMMARY:R\n",
        ]);
        let events = parse_at(&ics, None, &TimeZone::UTC);
        assert_eq!(
            events
                .iter()
                .map(|event| (event.start_ms, event.start_date.as_str()))
                .collect::<Vec<_>>(),
            [
                (utc(2026, 11, 2, 15, 0, 0).as_millisecond(), ""),
                (utc(2026, 11, 3, 15, 0, 0).as_millisecond(), ""),
                (utc(2026, 11, 4, 15, 0, 0).as_millisecond(), ""),
                (utc(2026, 11, 5, 0, 0, 0).as_millisecond(), "2026-11-05"),
            ]
        );
    }

    #[test]
    fn an_endless_minutely_series_fills_the_window() {
        // Zoned, so every minute since DTSTART is walked rather than jumped over.
        let ics = feed(&[
            "UID:m\nDTSTART;TZID=Europe/London:20260901T000000\nDURATION:PT1M\nRRULE:FREQ=MINUTELY\nSUMMARY:M\n",
        ]);
        let events = parse_at(&ics, None, &TimeZone::UTC);
        // From the minute that ends as the window opens to its last minute.
        assert_eq!(events.len(), 4 * 1440 + 1);
        assert_eq!(
            events[0].start_ms,
            utc(2026, 11, 1, 23, 59, 0).as_millisecond()
        );
        assert_eq!(
            events.last().unwrap().start_ms,
            utc(2026, 11, 5, 23, 59, 0).as_millisecond()
        );
    }

    #[test]
    fn an_interval_too_big_to_count_ends_the_series() {
        // 2^32 + 1: cut to 32 bits it would be every month, or every year.
        let ics = feed(&[
            "UID:m\nDTSTART:20260103T150000Z\nDURATION:PT1H\nRRULE:FREQ=MONTHLY;INTERVAL=4294967297\nSUMMARY:M\n",
            "UID:y\nDTSTART:20201103T150000Z\nDURATION:PT1H\nRRULE:FREQ=YEARLY;INTERVAL=4294967297\nSUMMARY:Y\n",
            "UID:d\nDTSTART:20261102T150000Z\nDURATION:PT1H\nRRULE:FREQ=MONTHLY;INTERVAL=9223372036854775807\nSUMMARY:D\n",
        ]);
        let events = parse_at(&ics, None, &TimeZone::UTC);
        assert_eq!(titles(&events), ["D"]);
    }

    fn feed(events: &[&str]) -> String {
        let mut ics = String::from("BEGIN:VCALENDAR\n");
        for event in events {
            ics.push_str("BEGIN:VEVENT\n");
            ics.push_str(event);
            ics.push_str("END:VEVENT\n");
        }
        ics.push_str("END:VCALENDAR\n");
        ics
    }

    fn starts(events: &[Event]) -> Vec<i64> {
        events.iter().map(|event| event.start_ms).collect()
    }

    #[test]
    fn ids_and_all_day_times_are_what_the_page_keys_on() {
        let ics = feed(&[
            "UID:timed\nDTSTART:20261103T150000Z\nDTEND:20261103T160000Z\nSUMMARY:A\n",
            "UID:day\nDTSTART;VALUE=DATE:20261104\nSUMMARY:B\n",
            "DTSTART:20261104T090000Z\nSUMMARY:C\n",
        ]);
        let events = parse_at(&ics, None, &tz("America/New_York"));
        let ids: Vec<&str> = events.iter().map(|event| event.id.as_str()).collect();
        assert_eq!(
            ids,
            ["timed@1793718000", "day@20261104", "event-1793782800"]
        );
        let day = &events[1];
        assert_eq!(
            (day.start_ms, day.end_ms),
            (1_793_750_400_000, 1_793_836_800_000)
        );
        assert_eq!(
            (day.start_date.as_str(), day.end_date.as_str()),
            ("2026-11-04", "2026-11-05")
        );
        let open = &events[2];
        assert_eq!(open.start_ms, open.end_ms);
    }

    #[test]
    fn a_start_in_a_dst_gap_moves_an_hour_later() {
        let ics = feed(&[
            "UID:gap\nDTSTART;TZID=America/New_York:20260308T023000\nDURATION:PT30M\nSUMMARY:Gap\n",
        ]);
        let events = parse_in(&ics, None, utc(2026, 3, 8, 12, 0, 0), &TimeZone::UTC);
        assert_eq!(
            (events[0].start_ms, events[0].end_ms),
            (
                utc(2026, 3, 8, 7, 30, 0).as_millisecond(),
                utc(2026, 3, 8, 8, 0, 0).as_millisecond()
            )
        );
    }

    #[test]
    fn a_duration_past_the_end_of_time_keeps_the_event() {
        let ics = feed(&[
            "UID:far\nDTSTART:20261103T150000Z\nDURATION:PT99999999999999999H\nSUMMARY:Far\n",
        ]);
        let events = parse_at(&ics, None, &TimeZone::UTC);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].end_ms, events[0].start_ms);
    }

    #[test]
    fn tzids_are_matched_exactly_or_by_their_last_two_parts() {
        let at = |tzid: &str| {
            let ics = feed(&[&format!(
                "UID:z\nDTSTART;TZID={tzid}:20261103T090000\nDURATION:PT1H\nSUMMARY:Z\n"
            )]);
            parse_at(&ics, None, &TimeZone::UTC)[0].start_ms
        };
        let new_york = utc(2026, 11, 3, 14, 0, 0).as_millisecond();
        let floating = utc(2026, 11, 3, 9, 0, 0).as_millisecond();
        assert_eq!(at("America/New_York"), new_york);
        assert_eq!(at("\"America/New_York\""), new_york);
        assert_eq!(at("/citadel.org/20070129_1/America/New_York"), new_york);
        assert_eq!(at("US/Eastern"), new_york);
        assert_eq!(at("Eastern Standard Time"), new_york);
        assert_eq!(
            at("Europe/Kiev"),
            utc(2026, 11, 3, 7, 0, 0).as_millisecond()
        );
        assert_eq!(
            at("FLE Standard Time"),
            utc(2026, 11, 3, 7, 0, 0).as_millisecond()
        );
        assert_eq!(at("gmt"), floating);
        assert_eq!(at("america/new_york"), floating);
        assert_eq!(at("AMERICA/NEW_YORK"), floating);
        assert_eq!(at("Mars/Olympus_Mons"), floating);
        assert_eq!(at("Factory"), floating);
    }

    #[test]
    fn a_zoned_series_keeps_its_local_time_across_dst() {
        let ics = feed(&[
            "UID:w\nDTSTART;TZID=America/New_York:20261026T090000\nDTEND;TZID=America/New_York:20261026T100000\nRRULE:FREQ=WEEKLY\nEXDATE;TZID=America/New_York:20261109T090000\nSUMMARY:W\n",
            "UID:w\nRECURRENCE-ID;TZID=America/New_York:20261102T090000\nDTSTART;TZID=America/New_York:20261102T110000\nDTEND;TZID=America/New_York:20261102T113000\nSUMMARY:Moved\n",
            "UID:r\nDTSTART;TZID=Europe/London:20261102T090000\nDURATION:PT1H\nRDATE;TZID=Europe/London:20261103T120000,20261104T120000\nSUMMARY:R\n",
        ]);
        let zone = tz("America/New_York");
        let events = parse_in(&ics, None, utc(2026, 11, 3, 18, 0, 0), &zone);
        assert_eq!(
            events
                .iter()
                .map(|event| (event.title.as_str(), event.start_ms, event.end_ms))
                .collect::<Vec<_>>(),
            [
                (
                    "R",
                    utc(2026, 11, 2, 9, 0, 0).as_millisecond(),
                    utc(2026, 11, 2, 10, 0, 0).as_millisecond()
                ),
                (
                    "Moved",
                    zoned(&zone, 2026, 11, 2, 11, 0, 0).as_millisecond(),
                    zoned(&zone, 2026, 11, 2, 11, 30, 0).as_millisecond()
                ),
                (
                    "R",
                    utc(2026, 11, 3, 12, 0, 0).as_millisecond(),
                    utc(2026, 11, 3, 13, 0, 0).as_millisecond()
                ),
                (
                    "R",
                    utc(2026, 11, 4, 12, 0, 0).as_millisecond(),
                    utc(2026, 11, 4, 13, 0, 0).as_millisecond()
                ),
            ]
        );
        let later = parse_in(&ics, None, utc(2026, 11, 10, 18, 0, 0), &zone);
        assert_eq!(starts(&later), Vec::<i64>::new());
        let week_after = parse_in(&ics, None, utc(2026, 11, 16, 18, 0, 0), &zone);
        assert_eq!(
            starts(&week_after),
            [zoned(&zone, 2026, 11, 16, 9, 0, 0).as_millisecond()]
        );
        assert_eq!(
            zoned(&zone, 2026, 11, 16, 9, 0, 0).duration_since(zoned(&zone, 2026, 10, 26, 9, 0, 0)),
            SignedDuration::from_hours(21 * 24 + 1)
        );
    }

    #[test]
    fn until_count_and_all_day_series() {
        let ics = feed(&[
            "UID:u\nDTSTART;TZID=Asia/Tokyo:20261101T090000\nDURATION:PT1H\nRRULE:FREQ=DAILY;UNTIL=20261103T000000Z\nSUMMARY:Until\n",
            "UID:d\nDTSTART;VALUE=DATE:20261101\nDTEND;VALUE=DATE:20261102\nRRULE:FREQ=DAILY;COUNT=4\nEXDATE;VALUE=DATE:20261103\nSUMMARY:Day\n",
            "UID:h\nDTSTART:20250101T000000Z\nDURATION:PT10M\nRRULE:FREQ=HOURLY;INTERVAL=7;COUNT=3000\nSUMMARY:Hourly\n",
            "UID:y\nDTSTART:20201101T150000Z\nDURATION:PT1H\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1TU\nSUMMARY:Yearly\n",
            "UID:n\nDTSTART:20260105T150000Z\nDURATION:PT1H\nRRULE:FREQ=YEARLY;BYWEEKNO=45;BYDAY=WE\nSUMMARY:Weekno\n",
            "UID:m\nDTSTART:20260131T150000Z\nDURATION:PT1H\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-28\nSUMMARY:Monthday\n",
        ]);
        let events = parse_at(&ics, None, &TimeZone::UTC);
        let mut seen: Vec<(String, i64, String)> = events
            .iter()
            .map(|event| {
                (
                    event.title.clone(),
                    event.start_ms,
                    event.start_date.clone(),
                )
            })
            .collect();
        seen.sort();
        let tokyo = tz("Asia/Tokyo");
        let hourly: Vec<i64> = seen
            .iter()
            .filter(|(title, _, _)| title == "Hourly")
            .map(|(_, start, _)| *start)
            .collect();
        assert_eq!(hourly.len(), 13);
        assert_eq!(hourly[0], utc(2026, 11, 2, 6, 0, 0).as_millisecond());
        let rest: Vec<(&str, i64, &str)> = seen
            .iter()
            .filter(|(title, _, _)| title != "Hourly")
            .map(|(title, start, date)| (title.as_str(), *start, date.as_str()))
            .collect();
        assert_eq!(
            rest,
            [
                ("Day", 1_793_577_600_000, "2026-11-02"),
                ("Day", 1_793_750_400_000, "2026-11-04"),
                ("Monthday", utc(2026, 11, 3, 15, 0, 0).as_millisecond(), ""),
                (
                    "Until",
                    zoned(&tokyo, 2026, 11, 2, 9, 0, 0).as_millisecond(),
                    ""
                ),
                (
                    "Until",
                    zoned(&tokyo, 2026, 11, 3, 9, 0, 0).as_millisecond(),
                    ""
                ),
                ("Weekno", utc(2026, 11, 4, 15, 0, 0).as_millisecond(), ""),
                ("Yearly", utc(2026, 11, 3, 15, 0, 0).as_millisecond(), ""),
            ]
        );
    }

    #[test]
    fn a_yearly_week_number_counts_the_years_own_weeks() {
        let starts = |ics: &str, now: Timestamp| -> Vec<i64> {
            parse_in(ics, None, now, &TimeZone::UTC)
                .iter()
                .map(|event| event.start_ms)
                .collect()
        };
        let may = feed(&[
            "UID:a\nDTSTART:20240101T090000Z\nDURATION:PT1H\nRRULE:FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO\nSUMMARY:A\n",
        ]);
        assert_eq!(
            starts(&may, utc(2026, 5, 11, 12, 0, 0)),
            [utc(2026, 5, 11, 9, 0, 0).as_millisecond()]
        );
        // 2026's first week starts in December 2025, and its last one is week 53.
        let edges = feed(&[
            "UID:b\nDTSTART:20250106T090000Z\nDURATION:PT1H\nRRULE:FREQ=YEARLY;BYWEEKNO=1,-1;BYDAY=MO\nSUMMARY:B\n",
        ]);
        assert_eq!(
            starts(&edges, utc(2025, 12, 29, 12, 0, 0)),
            [utc(2025, 12, 29, 9, 0, 0).as_millisecond()]
        );
        assert_eq!(
            starts(&edges, utc(2026, 12, 28, 12, 0, 0)),
            [utc(2026, 12, 28, 9, 0, 0).as_millisecond()]
        );
        // Weeks starting on Sunday: 2026's first is the one starting 4 January.
        let sunday = feed(&[
            "UID:c\nDTSTART:20240101T090000Z\nDURATION:PT1H\nRRULE:FREQ=YEARLY;BYWEEKNO=20;BYDAY=SA;WKST=SU\nSUMMARY:C\n",
        ]);
        assert_eq!(
            starts(&sunday, utc(2026, 5, 23, 12, 0, 0)),
            [utc(2026, 5, 23, 9, 0, 0).as_millisecond()]
        );
    }

    #[test]
    fn the_window_is_the_days_around_today_in_the_machine_zone() {
        let ics = feed(&[
            "UID:a\nDTSTART:20261102T140000Z\nDTEND:20261102T143000Z\nSUMMARY:Before\n",
            "UID:b\nDTSTART:20261102T160000Z\nDTEND:20261102T163000Z\nSUMMARY:First\n",
            "UID:c\nDTSTART:20261106T145959Z\nDTEND:20261106T150000Z\nSUMMARY:Last\n",
            "UID:d\nDTSTART:20261106T150000Z\nDTEND:20261106T153000Z\nSUMMARY:After\n",
            "UID:e\nDTSTART;VALUE=DATE:20261102\nSUMMARY:Day before\n",
            "UID:f\nDTSTART;VALUE=DATE:20261103\nSUMMARY:Day first\n",
            "UID:g\nDTSTART;VALUE=DATE:20261106\nSUMMARY:Day last\n",
            "UID:h\nDTSTART;VALUE=DATE:20261107\nSUMMARY:Day after\n",
            "UID:i\nDTSTART:20261104T090000\nDTEND:20261104T100000\nSUMMARY:Floating\n",
        ]);
        let tokyo = tz("Asia/Tokyo");
        let events = parse_at(&ics, None, &tokyo);
        assert_eq!(
            titles(&events),
            ["First", "Day first", "Floating", "Day last", "Last"]
        );
        let floating = events
            .iter()
            .find(|event| event.title == "Floating")
            .unwrap();
        assert_eq!(
            floating.start_ms,
            utc(2026, 11, 4, 0, 0, 0).as_millisecond()
        );
    }

    #[test]
    fn week_numbers_match_iso_when_weeks_start_on_monday() {
        for (year, month, day) in [(2023, 1, 1), (2025, 12, 29), (2026, 1, 1), (2026, 11, 3)] {
            let date = date(year, month, day);
            let iso = date.iso_week_date();
            assert_eq!(
                week_no(date, Weekday::Monday),
                Some((iso.year().into(), iso.week().into()))
            );
        }
    }
}
