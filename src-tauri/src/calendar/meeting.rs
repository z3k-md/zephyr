//! The link that joins a meeting, found in an event's conference property, URL, location
//! or description.

use super::strip_prefix_ignore_ascii;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Meeting {
    pub(super) url: String,
    pub(super) provider: &'static str,
}

pub(super) fn meeting_link(
    conference: &str,
    url: &str,
    location: &str,
    description: &str,
) -> Option<Meeting> {
    for text in [conference, url, location, description] {
        if let Some(found) = first_meeting(text) {
            return Some(found);
        }
    }
    None
}

fn first_meeting(text: &str) -> Option<Meeting> {
    let mut from = 0;
    while from < text.len() {
        let Some(slice) = text.get(from..) else {
            break;
        };
        let Some(at) = next_marker(slice) else {
            break;
        };
        let at = from + at;
        let (url, next) = take_url(text, at);
        if let Some(meeting) = classify(&url) {
            return Some(meeting);
        }
        if next <= from {
            break;
        }
        from = next;
    }
    None
}

fn next_marker(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let mut best = None;
    for marker in [
        "https://",
        "http://",
        "meet.google.com",
        "teams.microsoft.com",
        "teams.live.com",
        "zoom.us",
        "webex.com",
    ] {
        if let Some(at) = lower.find(marker) {
            best = Some(best.map_or(at, |so_far: usize| so_far.min(at)));
        }
    }
    best
}

fn take_url(text: &str, marker_at: usize) -> (String, usize) {
    let bytes = text.as_bytes();
    let mut start = marker_at.min(bytes.len());
    while start > 0 && is_url_host(bytes[start - 1]) {
        start -= 1;
    }
    if ends_with_ignore_ascii(text, start, "https://") {
        start -= 8;
    } else if ends_with_ignore_ascii(text, start, "http://") {
        start -= 7;
    }
    let mut end = start;
    while end < bytes.len() && !is_url_end(bytes[end]) {
        end += 1;
    }
    while end > start && matches!(bytes[end - 1], b'.' | b',' | b';' | b')' | b']') {
        end -= 1;
    }
    let Some(raw) = text.get(start..end) else {
        return (String::new(), marker_at.saturating_add(1).min(text.len()));
    };
    let url = if strip_prefix_ignore_ascii(raw, "http://").is_some()
        || strip_prefix_ignore_ascii(raw, "https://").is_some()
    {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    (url, end.max(marker_at.saturating_add(1)))
}

fn ends_with_ignore_ascii(text: &str, end: usize, prefix: &str) -> bool {
    end >= prefix.len()
        && text
            .get(end - prefix.len()..end)
            .is_some_and(|slice| slice.eq_ignore_ascii_case(prefix))
}

fn is_url_host(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')
}

fn is_url_end(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'<' | b'>' | b'"' | b'\'' | b'|')
}

fn classify(url: &str) -> Option<Meeting> {
    let url = unwrap_redirects(url);
    let parsed = http_url(&url)?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let path = parsed.path().trim_start_matches('/').to_ascii_lowercase();
    let provider = if host == "meet.google.com" && !path.is_empty() {
        "Google Meet"
    } else if (host == "zoom.us" || host.ends_with(".zoom.us")) && zoom_path(&path) {
        "Zoom"
    } else if (host == "teams.microsoft.com" && teams_path(&path))
        || (host == "teams.live.com" && path_after(&path, "meet/"))
    {
        "Teams"
    } else if (host == "webex.com" || host.ends_with(".webex.com")) && !path.is_empty() {
        "Webex"
    } else {
        return None;
    };
    Some(Meeting { url, provider })
}

fn zoom_path(path: &str) -> bool {
    ["j/", "my/", "s/", "w/", "wc/"]
        .iter()
        .any(|prefix| path.starts_with(prefix))
}

fn teams_path(path: &str) -> bool {
    path_after(path, "l/meetup-join/") || path_after(path, "meet/")
}

fn path_after(path: &str, prefix: &str) -> bool {
    path.starts_with(prefix) && path.len() > prefix.len()
}

/// An http(s) URL with no userinfo and no backslash. A browser reads `\` as `/`, so a
/// backslash would name a different host than a textual split.
fn http_url(url: &str) -> Option<url::Url> {
    if url.contains('\\') || url.chars().any(char::is_whitespace) {
        return None;
    }
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    parsed.host_str()?;
    Some(parsed)
}

/// Outlook Safe Links and Google's `/url?q=` wrapper, a few layers deep.
fn unwrap_redirects(url: &str) -> String {
    let mut current = url.to_string();
    for _ in 0..3 {
        let Some(next) = redirect_target(&current) else {
            break;
        };
        if next == current || next.len() > 2000 {
            break;
        }
        current = next;
    }
    current
}

fn redirect_target(url: &str) -> Option<String> {
    let parsed = http_url(url)?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let key = if host == "www.google.com" && parsed.path() == "/url" {
        "q"
    } else if host == "safelinks.protection.outlook.com"
        || host.ends_with(".safelinks.protection.outlook.com")
    {
        "url"
    } else {
        return None;
    };
    parsed
        .query_pairs()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meeting_links_prefer_the_conference_property() {
        assert_eq!(
            meeting_link(
                "https://meet.google.com/abc-defg-hij",
                "",
                "https://zoom.us/j/111",
                "https://teams.microsoft.com/l/meetup-join/abc"
            ),
            Some(Meeting {
                url: "https://meet.google.com/abc-defg-hij".into(),
                provider: "Google Meet",
            })
        );
        assert_eq!(
            meeting_link("", "https://us02web.zoom.us/j/999?pwd=ab", "", "")
                .unwrap()
                .provider,
            "Zoom"
        );
        assert_eq!(
            meeting_link("", "", "https://teams.live.com/meet/abc", "")
                .unwrap()
                .provider,
            "Teams"
        );
        assert_eq!(
            meeting_link("", "", "", "Join https://acme.webex.com/meet/ada today.")
                .unwrap()
                .provider,
            "Webex"
        );
        assert_eq!(
            meeting_link("", "", "meet.google.com/abc-defg-hij", "")
                .unwrap()
                .url,
            "https://meet.google.com/abc-defg-hij"
        );
        assert!(meeting_link("", "", "Room 4", "bring notes").is_none());
    }

    #[test]
    fn cjk_and_emoji_around_a_link_do_not_panic() {
        assert_eq!(
            first_meeting("参加：https://meet.google.com/abc-defg-hij")
                .unwrap()
                .provider,
            "Google Meet"
        );
        assert_eq!(
            first_meeting("🎉🎉 https://meet.google.com/abc-defg-hij")
                .unwrap()
                .url,
            "https://meet.google.com/abc-defg-hij"
        );
    }

    #[test]
    fn meeting_links_follow_the_parsed_host() {
        assert!(meeting_link("", "", "https://evil.example\\@meet.google.com/abc", "").is_none());
        assert!(
            meeting_link(
                "",
                "",
                "https://evil.example@meet.google.com/abc-defg-hij",
                ""
            )
            .is_none()
        );
        assert!(classify("ftp://meet.google.com/abc-defg-hij").is_none());
        assert!(classify("javascript:alert(1)").is_none());
        assert_eq!(
            meeting_link("", "", "https://teams.microsoft.com/meet/abc?p=xyz", "")
                .unwrap()
                .provider,
            "Teams"
        );
        let safe = "https://nam10.safelinks.protection.outlook.com/?url=https%3A%2F%2Fmeet.google.com%2Fabc-defg-hij&data=05";
        let unwrapped = meeting_link("", "", safe, "").unwrap();
        assert_eq!(unwrapped.provider, "Google Meet");
        assert_eq!(unwrapped.url, "https://meet.google.com/abc-defg-hij");
        let google =
            "https://www.google.com/url?q=https%3A%2F%2Fteams.microsoft.com%2Fmeet%2Fabc%3Fp%3D1";
        let unwrapped = meeting_link("", "", google, "").unwrap();
        assert_eq!(unwrapped.provider, "Teams");
        assert_eq!(unwrapped.url, "https://teams.microsoft.com/meet/abc?p=1");
    }
}
