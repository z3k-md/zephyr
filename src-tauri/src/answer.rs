//! Inline answers: math, unit conversions and time zones, worked out on the keystroke and
//! shown as the top row. Enter copies the answer.

use std::time::{Duration, Instant};

use jiff::civil::Time;
use jiff::tz::{Offset, TimeZone};
use jiff::{Timestamp, ZonedDateTime};

use crate::zones;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub value: String,
    pub hint: &'static str,
}

/// Answers `input` if it is clearly a calculation or a time question. Plain searches,
/// including ones that happen to contain numbers, get nothing.
pub fn inline(input: &str, now: Timestamp) -> Option<Answer> {
    let input = input.trim();
    if input.is_empty() || input.len() > 200 {
        return None;
    }
    let local = TimeZone::system().to_offset(now);
    clock_answer(input, now, local)
        .or_else(|| time_answer(input, now))
        .or_else(|| calculate(input))
}

// Timestamps, week numbers and the like

/// `unix`, `1760000000 unix`, `epoch 1760000000123`, `2026-10-13 to unix`, `week`,
/// `day of year`, `now iso`, `timestamp filename`. `local` is this computer's UTC offset.
fn clock_answer(input: &str, now: Timestamp, local: Offset) -> Option<Answer> {
    let lower = input.to_lowercase();
    let lower = lower.trim();
    let here = now.to_zoned_datetime(TimeZone::fixed(local));
    let answer = |value: String| {
        Some(Answer {
            value,
            hint: "Time",
        })
    };
    match lower {
        "unix" | "epoch" | "timestamp" | "unix time" | "epoch time" | "unix timestamp" => {
            return answer(now.as_second().to_string());
        }
        "week" | "week number" | "what week" | "what week is it" => {
            let week = here.iso_week_date();
            return answer(format!("Week {}, {}", week.week(), week.year()));
        }
        "day of year" | "day number" => {
            let days = if here.in_leap_year() { 366 } else { 365 };
            return answer(format!("Day {} of {days}", here.day_of_year()));
        }
        "now iso" | "iso now" | "iso time" | "iso 8601" => {
            return answer(here.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string());
        }
        "timestamp filename" | "filename timestamp" => {
            return answer(here.strftime("%Y-%m-%d_%H-%M-%S").to_string());
        }
        _ => {}
    }

    // A number read as a Unix time, only when it says so: a bare 10-digit number is as
    // likely a phone number.
    let number = lower
        .strip_suffix(" unix")
        .or_else(|| lower.strip_suffix(" epoch"))
        .or_else(|| lower.strip_prefix("epoch "))
        .or_else(|| lower.strip_prefix("unix "))
        .map(str::trim);
    if let Some(number) = number
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
    {
        let seconds: i64 = match number.len() {
            10 => number.parse().ok()?,
            13 => number.parse::<i64>().ok()? / 1000,
            _ => return None,
        };
        let at = Timestamp::from_second(seconds).ok()?;
        return answer(format!(
            "{} ({})",
            local.to_datetime(at).strftime("%a %b %-d %Y, %-I:%M:%S %p"),
            Offset::UTC.to_datetime(at).strftime("%Y-%m-%dT%H:%M:%SZ")
        ));
    }

    // A date (or date and time, in this computer's time zone) as Unix seconds.
    let date = lower
        .strip_suffix(" to unix")
        .or_else(|| lower.strip_suffix(" to epoch"))
        .or_else(|| lower.strip_suffix(" in unix"))?
        .trim();
    answer(unix_seconds(date, local)?.to_string())
}

/// `2026-10-05`, `2026-10-05 20:00` or `2026-10-05t20:00:30`, at `offset`, as Unix seconds.
/// A field may drop its leading zeros or follow spaces, a year may carry a sign and run past
/// 9999, and a second of 60 is a leap second, counted as :59.
fn unix_seconds(text: &str, offset: Offset) -> Option<i64> {
    let mut rest = text;
    let year = signed_year(&mut rest)?;
    let month = field(&mut rest, "-")?;
    let day = field(&mut rest, "-")?;
    let (hour, minute, second) = if rest.is_empty() {
        (0, 0, 0)
    } else {
        rest = rest.strip_prefix('t').unwrap_or_else(|| rest.trim_start());
        let hour = field(&mut rest, "")?;
        let minute = field(&mut rest, ":")?;
        let second = if rest.is_empty() {
            0
        } else {
            field(&mut rest, ":")?
        };
        (hour, minute, second)
    };
    let leap_year = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = match month {
        2 if leap_year => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let valid = rest.is_empty()
        && (-262_143..=262_142).contains(&year)
        && (1..=12).contains(&month)
        && (1..=month_days).contains(&day)
        && hour < 24
        && minute < 60
        && second <= 60;
    if !valid {
        return None;
    }
    let clock = hour * 3600 + minute * 60 + second.min(59);
    let utc = days_from_civil(year, month, day) * 86_400 + clock - i64::from(offset.seconds());
    let first = days_from_civil(-262_143, 1, 1) * 86_400;
    let last = days_from_civil(262_142, 12, 31) * 86_400 + 86_399;
    (first..=last).contains(&utc).then_some(utc)
}

/// Up to four digits, or any number of them after a sign.
fn signed_year(rest: &mut &str) -> Option<i64> {
    *rest = rest.trim_start();
    let (sign, max) = match rest.as_bytes().first() {
        Some(b'-') => (-1, usize::MAX),
        Some(b'+') => (1, usize::MAX),
        _ => return digits(rest, 4),
    };
    *rest = &rest[1..];
    Some(sign * digits(rest, max)?)
}

/// `separator`, then a number of one or two digits.
fn field(rest: &mut &str, separator: &str) -> Option<i64> {
    *rest = rest.strip_prefix(separator)?.trim_start();
    digits(rest, 2)
}

fn digits(rest: &mut &str, max: usize) -> Option<i64> {
    let len = rest
        .bytes()
        .take(max)
        .take_while(u8::is_ascii_digit)
        .count();
    if len == 0 {
        return None;
    }
    let (number, tail) = rest.split_at(len);
    *rest = tail;
    number.parse().ok()
}

/// Days from 1970-01-01 to this date on the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

// Calculator

struct Deadline(Instant);

impl fend_core::Interrupt for Deadline {
    fn should_interrupt(&self) -> bool {
        Instant::now() >= self.0
    }
}

fn calculate(input: &str) -> Option<Answer> {
    // A CSS color is the color card's. fend would otherwise turn `hsl(0 100% 50%)` into
    // a junk number.
    if looks_like_css_color(input) || !looks_like_math(input) {
        return None;
    }
    let context = fend_core::Context::new();
    let deadline = Deadline(Instant::now() + Duration::from_millis(40));
    let result = fend_core::evaluate_preview_with_interrupt(input, &context, &deadline);
    if result.output_is_empty() {
        return None;
    }
    let value = tidy(result.get_main_result());
    let echoed =
        value.eq_ignore_ascii_case(input) || value.replace(' ', "") == input.replace(' ', "");
    if value.is_empty() || echoed || value.contains('\n') {
        return None;
    }
    let hint = if is_conversion(input) {
        "Conversion"
    } else {
        "Calculator"
    };
    Some(Answer { value, hint })
}

/// Drops fend's "approx." and rounds long decimals so the answer reads like one.
fn tidy(raw: &str) -> String {
    let raw = raw.trim();
    let raw = raw.strip_prefix("approx. ").unwrap_or(raw);
    let (number, rest) = raw.split_once(' ').unwrap_or((raw, ""));
    let long_decimal = number.split_once('.').is_some_and(|(_, decimals)| {
        decimals.len() > 4 && decimals.chars().all(|ch| ch.is_ascii_digit())
    });
    let number = match number.parse::<f64>() {
        Ok(parsed) if long_decimal => {
            let rounded = format!("{parsed:.4}");
            rounded
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        }
        _ => number.to_string(),
    };
    if rest.is_empty() {
        number
    } else {
        format!("{number} {rest}")
    }
}

/// A digit plus an operator, function or conversion. Phone numbers, years, version strings
/// and part numbers are left for the search they were typed for.
fn looks_like_math(input: &str) -> bool {
    if !input.chars().any(|ch| ch.is_ascii_digit()) {
        return false;
    }
    let lower = input.to_lowercase();
    if is_conversion(&lower) {
        return true;
    }
    if input
        .chars()
        .all(|ch| ch.is_ascii_digit() || matches!(ch, '-' | ' ' | '(' | ')' | '.' | '+'))
        && input.matches('-').count() >= 2
    {
        return false; // 1-800-555-0100, 2026-10-05
    }
    if input.chars().filter(|ch| *ch == '.').count() >= 2 {
        return false; // 1.2.3, 192.168.0.1
    }
    let operator = input
        .chars()
        .any(|ch| matches!(ch, '+' | '*' | '/' | '^' | '%' | '×' | '÷'))
        || input.contains(" - ")
        || input.char_indices().any(|(at, ch)| {
            ch == '-' && at > 0 && input[..at].ends_with(|c: char| c.is_ascii_digit() || c == ')')
        });
    let function = ["sqrt", "sin", "cos", "tan", "log", "ln", "abs", "pi"]
        .iter()
        .any(|name| lower.contains(name));
    operator || function
}

/// `#rgb` and the CSS color functions. Named colors are only recognized with the word
/// "color" around them, which has no digits, so they never reach here.
fn looks_like_css_color(input: &str) -> bool {
    let lower = input.trim().to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix('#')
        && matches!(hex.len(), 3 | 4 | 6 | 8)
        && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return true;
    }
    const FUNCS: &[&str] = &["rgb(", "rgba(", "hsl(", "hsla(", "hwb(", "oklch(", "oklab("];
    FUNCS.iter().any(|func| lower.starts_with(func)) && lower.ends_with(')')
}

fn is_conversion(lower: &str) -> bool {
    lower.contains(" to ") || lower.contains(" in ") || lower.contains(" as ")
}

// Time zones

/// `time in tokyo`, `tokyo time`, `3pm pst to cet`, `15:30 london in new york`.
fn time_answer(input: &str, now: Timestamp) -> Option<Answer> {
    let lower = input.to_lowercase();
    let place = lower
        .strip_prefix("time in ")
        .or_else(|| lower.strip_prefix("now in "))
        .or_else(|| lower.strip_suffix(" time"));
    if let Some(place) = place {
        let zone = zone(place.trim())?;
        let local = now.to_zoned_datetime(zone);
        return Some(Answer {
            value: format!(
                "{} {}",
                local.strftime("%-I:%M %p, %a %b %-d"),
                abbreviation(&local)
            ),
            hint: "Time",
        });
    }

    let (from, to) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" in "))?;
    let (clock, from_zone) = split_clock(from.trim())?;
    let from_zone = zone(from_zone)?;
    let to_zone = zone(to.trim())?;
    let today = now.to_zoned_datetime(from_zone.clone()).date();
    let start = zones::earliest(&from_zone, today.to_datetime(clock))?;
    let converted = start.to_zoned_datetime(to_zone);
    let day = if converted.date() == today {
        String::new()
    } else {
        format!(", {}", converted.strftime("%a"))
    };
    Some(Answer {
        value: format!(
            "{}{day} {}",
            converted.strftime("%-I:%M %p"),
            abbreviation(&converted)
        ),
        hint: "Time",
    })
}

/// The zone's own abbreviation, as written: Guam is `ChST`.
fn abbreviation(at: &ZonedDateTime) -> String {
    at.time_zone()
        .to_offset_info(at.timestamp())
        .abbreviation()
        .to_string()
}

/// Splits `3pm pst` or `15:30 london` into the time and the place.
fn split_clock(text: &str) -> Option<(Time, &str)> {
    let (first, rest) = text.split_once(' ')?;
    let (clock, rest) = match rest.split_once(' ') {
        Some((meridiem @ ("am" | "pm"), place)) => (format!("{first}{meridiem}"), place),
        _ => (first.to_string(), rest),
    };
    Some((parse_clock(&clock)?, rest.trim()))
}

fn parse_clock(clock: &str) -> Option<Time> {
    let (digits, offset) = if let Some(digits) = clock.strip_suffix("pm") {
        (digits, 12)
    } else if let Some(digits) = clock.strip_suffix("am") {
        (digits, 0)
    } else {
        (clock, -1)
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) => (hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?),
        None => (digits.parse::<u32>().ok()?, 0),
    };
    let hour = match offset {
        -1 if hour < 24 => hour,
        12 if (1..=12).contains(&hour) => hour % 12 + 12,
        0 if (1..=12).contains(&hour) => hour % 12,
        _ => return None,
    };
    Time::new(hour.try_into().ok()?, minute.try_into().ok()?, 0, 0).ok()
}

const ABBREVIATIONS: &[(&str, &str)] = &[
    ("utc", "UTC"),
    ("gmt", "Etc/GMT"),
    ("pst", "America/Los_Angeles"),
    ("pdt", "America/Los_Angeles"),
    ("pt", "America/Los_Angeles"),
    ("mst", "America/Denver"),
    ("mdt", "America/Denver"),
    ("mt", "America/Denver"),
    ("cst", "America/Chicago"),
    ("cdt", "America/Chicago"),
    ("ct", "America/Chicago"),
    ("est", "America/New_York"),
    ("edt", "America/New_York"),
    ("et", "America/New_York"),
    ("bst", "Europe/London"),
    ("cet", "Europe/Paris"),
    ("cest", "Europe/Paris"),
    ("eet", "Europe/Athens"),
    ("ist", "Asia/Kolkata"),
    ("jst", "Asia/Tokyo"),
    ("kst", "Asia/Seoul"),
    ("aest", "Australia/Sydney"),
    ("sf", "America/Los_Angeles"),
    ("nyc", "America/New_York"),
    ("san francisco", "America/Los_Angeles"),
    ("seattle", "America/Los_Angeles"),
    ("boston", "America/New_York"),
    ("washington", "America/New_York"),
    ("dc", "America/New_York"),
    ("miami", "America/New_York"),
    ("atlanta", "America/New_York"),
    ("dallas", "America/Chicago"),
    ("houston", "America/Chicago"),
    ("austin", "America/Chicago"),
    ("salt lake city", "America/Denver"),
    ("beijing", "Asia/Shanghai"),
    ("mumbai", "Asia/Kolkata"),
    ("delhi", "Asia/Kolkata"),
    ("bangalore", "Asia/Kolkata"),
];

/// An abbreviation, a well-known city, or the city part of any IANA zone name.
fn zone(place: &str) -> Option<TimeZone> {
    let place = place.trim().trim_end_matches('?');
    if place.is_empty() {
        return None;
    }
    if let Some((_, name)) = ABBREVIATIONS.iter().find(|(name, _)| *name == place) {
        return zones::named(name);
    }
    let name = zones::names().iter().find(|name| {
        name.eq_ignore_ascii_case(place)
            || name
                .rsplit('/')
                .next()
                .is_some_and(|city| city.replace('_', " ").eq_ignore_ascii_case(place))
    })?;
    zones::named(name)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn utc(year: i16, month: i8, day: i8, hour: i8) -> Timestamp {
        date(year, month, day)
            .at(hour, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
            .timestamp()
    }

    fn now() -> Timestamp {
        utc(2026, 10, 6, 3)
    }

    fn value(input: &str) -> Option<String> {
        inline(input, now()).map(|answer| answer.value)
    }

    #[test]
    fn calculates() {
        assert_eq!(value("2+2").as_deref(), Some("4"));
        assert_eq!(value("12 * (3 + 4)").as_deref(), Some("84"));
        assert_eq!(value("sqrt 16").as_deref(), Some("4"));
    }

    #[test]
    fn converts_units() {
        assert_eq!(value("5 km to miles").as_deref(), Some("3.1069 miles"));
        assert_eq!(value("1 / 3").as_deref(), Some("0.3333"));
    }

    #[test]
    fn leaves_colors_for_the_color_card() {
        for color in [
            "#fff",
            "#ff00aa80",
            "hsl(120 100% 50%)",
            "rgb(255 0 0 / 0.5)",
            "hwb(200 10% 20%)",
            "oklch(0.7 0.1 30)",
            "oklab(0.7 0.1 -0.1)",
        ] {
            assert_eq!(value(color), None, "{color}");
        }
    }

    #[test]
    fn leaves_searches_alone() {
        for search in [
            "iphone 15",
            "covid-19",
            "2026",
            "1-800-555-0100",
            "2026-10-05",
            "192.168.0.1",
            "python 3.12",
            "hello world",
            "rust to go",
            "100 usd to eur",
        ] {
            assert_eq!(value(search), None, "{search}");
        }
    }

    #[test]
    fn tells_the_time_elsewhere() {
        assert_eq!(
            value("time in tokyo").as_deref(),
            Some("12:00 PM, Tue Oct 6 JST")
        );
        assert_eq!(
            value("london time").as_deref(),
            Some("4:00 AM, Tue Oct 6 BST")
        );
        assert_eq!(
            value("3pm pst to cet").as_deref(),
            Some("12:00 AM, Tue CEST")
        );
        assert_eq!(
            value("9:30 am new york in london").as_deref(),
            Some("2:30 PM BST")
        );
        assert_eq!(value("time in narnia"), None);
        assert_eq!(value("time in factory"), None);
    }

    #[test]
    fn finds_zones_by_city_name_and_abbreviation() {
        for (input, answer) in [
            ("time in los angeles", "8:00 PM, Mon Oct 5 PDT"),
            ("kolkata time", "8:30 AM, Tue Oct 6 IST"),
            ("time in america/denver", "9:00 PM, Mon Oct 5 MDT"),
            ("time in buenos aires", "12:00 AM, Tue Oct 6 -03"),
            ("time in sydney", "2:00 PM, Tue Oct 6 AEDT"),
            ("time in indianapolis", "11:00 PM, Mon Oct 5 EDT"),
            ("time in eastern", "11:00 PM, Mon Oct 5 EDT"),
            ("time in gmt+5", "10:00 PM, Mon Oct 5 -05"),
            ("time in utc", "3:00 AM, Tue Oct 6 UTC"),
            ("gmt time", "3:00 AM, Tue Oct 6 GMT"),
            ("now in tokyo?", "12:00 PM, Tue Oct 6 JST"),
            ("time in guam", "1:00 PM, Tue Oct 6 ChST"),
        ] {
            assert_eq!(value(input).as_deref(), Some(answer), "{input}");
        }
    }

    #[test]
    fn converts_a_clock_time_across_the_date_line() {
        assert_eq!(
            value("11pm utc to tokyo").as_deref(),
            Some("8:00 AM, Wed JST")
        );
        assert_eq!(
            value("1am tokyo to utc").as_deref(),
            Some("4:00 PM, Mon UTC")
        );
        assert_eq!(
            value("15:30 london in new york").as_deref(),
            Some("10:30 AM EDT")
        );
        assert_eq!(
            value("12 am nyc to sf").as_deref(),
            Some("9:00 PM, Sun PDT")
        );
    }

    #[test]
    fn a_clock_time_dst_skips_has_no_answer_and_a_repeated_one_takes_the_first() {
        let spring = utc(2026, 3, 8, 12);
        assert_eq!(time_answer("2:30am et to utc", spring), None);
        let fall = utc(2026, 11, 1, 12);
        assert_eq!(
            time_answer("1:30am et to utc", fall).map(|answer| answer.value),
            Some("5:30 AM UTC".into())
        );
    }

    #[test]
    fn reads_dates_in_each_written_form_as_unix_times() {
        for input in [
            "2026-10-05t20:00 to unix",
            "2026-10-05T20:00:00 to epoch",
            "2026-10-05 20:00:00 in unix",
        ] {
            assert_eq!(clock(input).as_deref(), Some("1791255600"), "{input}");
        }
        assert_eq!(
            clock("2026-10-05 8:00 to unix").as_deref(),
            Some("1791212400")
        );
        assert_eq!(clock("2026-02-30 to unix"), None);
        assert_eq!(clock("tomorrow to unix"), None);
        // Digits may be dropped, spaces doubled and a sign given; a leap second reads as :59.
        for (input, answer) in [
            ("2026-1-5 to unix", Some("1767596400")),
            ("2026-10-5 20:00 to unix", Some("1791255600")),
            ("2026-10-05 20:0 to unix", Some("1791255600")),
            ("2026-10-05 20:00:60 to unix", Some("1791255659")),
            ("2026-10-05  20:00 to unix", Some("1791255600")),
            ("2026-10-0520:00 to unix", Some("1791255600")),
            ("2026- 10-05 to unix", Some("1791183600")),
            ("+2026-10-05 to unix", Some("1791183600")),
            ("26-10-05 to unix", Some("-61322720400")),
            ("-1-01-01 to unix", Some("-62198730000")),
            ("+20000-01-01 to unix", Some("568971846000")),
            ("02026-10-05 to unix", None),
            ("2026-10-05 20:00:00.5 to unix", None),
            ("2026-10-05t20 to unix", None),
            ("2026-10-05 24:00 to unix", None),
            ("2026-10-05 20:00:61 to unix", None),
            ("2026-13-05 to unix", None),
            ("2026-02-29 to unix", None),
            ("2028-02-29 to unix", Some("1835420400")),
            ("+300000-01-01 to unix", None),
        ] {
            assert_eq!(clock(input).as_deref(), answer, "{input}");
        }
    }

    #[test]
    fn week_and_day_numbers_at_the_edges_of_a_year() {
        let at = |y, m, d| utc(y, m, d, 12);
        let answer =
            |input: &str, now| clock_answer(input, now, Offset::UTC).map(|answer| answer.value);
        assert_eq!(
            answer("week", at(2027, 1, 1)).as_deref(),
            Some("Week 53, 2026")
        );
        assert_eq!(
            answer("week", at(2025, 12, 29)).as_deref(),
            Some("Week 1, 2026")
        );
        assert_eq!(
            answer("day of year", at(2028, 12, 31)).as_deref(),
            Some("Day 366 of 366")
        );
        let india = Offset::from_seconds(19_800).unwrap();
        assert_eq!(
            clock_answer("iso now", now(), india).map(|answer| answer.value),
            Some("2026-10-06T08:30:00+05:30".into())
        );
    }

    /// Clock answers as seen from a computer seven hours behind UTC (Denver in summer).
    fn clock(input: &str) -> Option<String> {
        let denver = Offset::from_hours(-7).unwrap();
        clock_answer(input, now(), denver).map(|answer| answer.value)
    }

    #[test]
    fn gives_unix_times_both_ways() {
        assert_eq!(clock("unix").as_deref(), Some("1791255600"));
        assert_eq!(clock("Epoch").as_deref(), Some("1791255600"));
        assert_eq!(
            clock("1791255600 unix").as_deref(),
            Some("Mon Oct 5 2026, 8:00:00 PM (2026-10-06T03:00:00Z)")
        );
        assert_eq!(
            clock("epoch 1791255600123").as_deref(),
            Some("Mon Oct 5 2026, 8:00:00 PM (2026-10-06T03:00:00Z)")
        );
        assert_eq!(
            clock("2026-10-05 20:00 to unix").as_deref(),
            Some("1791255600")
        );
        assert_eq!(clock("2026-10-06 to unix").as_deref(), Some("1791270000"));
    }

    #[test]
    fn a_bare_long_number_is_not_a_unix_time() {
        for search in [
            "1791255600",
            "8015550100",
            "unix 123",
            "epoch 12345678901",
            "18005550100 unix",
        ] {
            assert_eq!(clock(search), None, "{search}");
        }
        // Nor does any other answer claim a phone number.
        assert_eq!(value("8015550100").as_deref(), None);
    }

    #[test]
    fn tells_the_week_day_and_iso_time() {
        assert_eq!(clock("week").as_deref(), Some("Week 41, 2026"));
        assert_eq!(clock("day of year").as_deref(), Some("Day 278 of 365"));
        assert_eq!(
            clock("now iso").as_deref(),
            Some("2026-10-05T20:00:00-07:00")
        );
        assert_eq!(
            clock("timestamp filename").as_deref(),
            Some("2026-10-05_20-00-00")
        );
    }
}
