//! The feed list as Settings stores it, and the secret link: names, colors, order, and
//! whose calendar a link is.

use super::{Feed, strip_prefix_ignore_ascii};

/// The keychain service. The account is the feed's id.
pub const SECRET_SERVICE: &str = "com.zephyr.app.calendar";

const COLORS: &[&str] = &[
    "#5b8def", "#3cba8b", "#e0a045", "#d46a6a", "#9b7ed9", "#4aa8b5",
];

/// The next palette color that no feed is using.
pub fn next_color(feeds: &[Feed]) -> String {
    COLORS
        .iter()
        .copied()
        .find(|color| feeds.iter().all(|feed| feed.color != *color))
        .unwrap_or(COLORS[feeds.len() % COLORS.len()])
        .to_string()
}

/// A name and an http(s) link, trimmed. `webcal://` and `webcals://` are stored as `https://`.
/// The link is a secret and is not kept in settings.
pub fn validate_link(name: &str, url: &str) -> Result<(String, String), String> {
    let name = validate_name(name)?;
    let url = url.trim();
    if url.chars().count() > 2000 {
        return Err("That link is too long".into());
    }
    if url.chars().any(char::is_whitespace) {
        return Err("That link has a space in it".into());
    }
    let url = normalize_feed_url(url).ok_or("The link has to start with https://")?;
    Ok((name, url))
}

/// `webcal://` and `webcals://` become `https://`. Any other non-http scheme is refused.
pub(super) fn normalize_feed_url(url: &str) -> Option<String> {
    if let Some(rest) = strip_prefix_ignore_ascii(url, "webcal://")
        .or_else(|| strip_prefix_ignore_ascii(url, "webcals://"))
    {
        return Some(format!("https://{rest}"));
    }
    if strip_prefix_ignore_ascii(url, "https://").is_some()
        || strip_prefix_ignore_ascii(url, "http://").is_some()
    {
        return Some(url.to_string());
    }
    None
}

pub fn validate_name(name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("Name the calendar".into());
    }
    if name.chars().count() > 80 {
        return Err("That name is too long".into());
    }
    Ok(name)
}

/// Swaps a feed with the one above or below it. The ends stay put.
pub fn move_feed(feeds: &mut [Feed], id: &str, up: bool) -> Result<(), String> {
    let mut order: Vec<usize> = (0..feeds.len()).collect();
    order.sort_by_key(|index| (feeds[*index].order, *index));
    let place = order
        .iter()
        .position(|index| feeds[*index].id == id)
        .ok_or("That calendar is gone")?;
    let Some(other) = (if up {
        place.checked_sub(1)
    } else {
        place.checked_add(1).filter(|index| *index < order.len())
    }) else {
        return Ok(());
    };
    let a = order[place];
    let b = order[other];
    let left = feeds[a].order;
    let right = feeds[b].order;
    if left == right {
        feeds[a].order = if up {
            right.saturating_sub(1)
        } else {
            right.saturating_add(1)
        };
    } else {
        feeds[a].order = right;
        feeds[b].order = left;
    }
    Ok(())
}

pub(super) fn owner_email(url: &str) -> Option<String> {
    let decoded = urlencoding::decode(url)
        .map(|text| text.into_owned())
        .unwrap_or_else(|_| url.to_string());
    find_email(&decoded)
}

fn find_email(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'@' {
            let mut start = index;
            while start > 0 && is_email_local(bytes[start - 1]) {
                start -= 1;
            }
            let mut end = index + 1;
            while end < bytes.len() && is_email_domain(bytes[end]) {
                end += 1;
            }
            let Some(local) = text.get(start..index) else {
                index += 1;
                continue;
            };
            let Some(domain) = text.get(index + 1..end) else {
                index += 1;
                continue;
            };
            if !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && let Some(address) = text.get(start..end)
            {
                return Some(address.to_ascii_lowercase());
            }
        }
        index += 1;
    }
    None
}

fn is_email_local(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_helpers() {
        let name = validate_name("  Work   calendar ").unwrap();
        assert_eq!(name, "Work calendar");
        assert!(validate_link("Work", "not a link").is_err());
        assert!(validate_link("Work", "ftp://example.com/cal.ics").is_err());
        assert_eq!(
            validate_link("Work", "https://example.com/cal.ics")
                .unwrap()
                .1,
            "https://example.com/cal.ics"
        );
        assert_eq!(
            validate_link("Work", "webcal://example.com/cal.ics")
                .unwrap()
                .1,
            "https://example.com/cal.ics"
        );
        assert_eq!(
            validate_link("Work", "webcals://example.com/secret.ics")
                .unwrap()
                .1,
            "https://example.com/secret.ics"
        );
        let mut feeds = vec![
            Feed {
                id: "a".into(),
                name: "A".into(),
                color: "#5b8def".into(),
                order: 0,
            },
            Feed {
                id: "b".into(),
                name: "B".into(),
                color: "#3cba8b".into(),
                order: 1,
            },
        ];
        assert_eq!(next_color(&feeds), "#e0a045");
        move_feed(&mut feeds, "b", true).unwrap();
        assert!(
            feeds.iter().find(|feed| feed.id == "b").unwrap().order
                < feeds.iter().find(|feed| feed.id == "a").unwrap().order
        );
    }

    #[test]
    fn the_owner_is_read_from_a_google_link() {
        assert_eq!(
            owner_email(
                "https://calendar.google.com/calendar/ical/me%40example.com/private-abc/basic.ics"
            )
            .as_deref(),
            Some("me@example.com")
        );
    }
}
