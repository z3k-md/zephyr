//! Browser bookmarks in the bar, read-only. Every profile of the Chromium-family browsers
//! installed (Chrome, Edge, Brave, Vivaldi, Arc, Chromium) keeps them as JSON: `Bookmarks`,
//! and `AccountBookmarks` for ones synced to the signed-in account. Files are re-read when
//! they change, and bookmarks are deduplicated by URL.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::apps::{self, Strength};

/// Bang words that scope the bar to bookmarks: `!bm music`.
pub const SCOPE_TRIGGERS: &[&str] = &["bm", "bookmark", "bookmarks"];

pub fn is_scope(trigger: &str) -> bool {
    SCOPE_TRIGGERS.contains(&trigger)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
    /// "Bookmarks bar › Work".
    pub folder: String,
    pub source: String,
}

#[derive(Clone)]
struct Profile {
    /// `chrome/Default`.
    id: String,
    files: Vec<PathBuf>,
}

/// Every profile's bookmarks, always: there's nothing to turn off.
#[derive(Default)]
struct Index {
    checked: Option<Instant>,
    /// Each browser's `Local State` and when it changed: profiles are listed again only
    /// when one does (a profile added or removed), not on every check.
    local_states: Vec<(PathBuf, Option<SystemTime>)>,
    profiles: Vec<Profile>,
    stamps: Vec<(PathBuf, Option<SystemTime>)>,
    bookmarks: Vec<Bookmark>,
    /// Each bookmark's folder, lowercased, and its site, worked out once per read.
    keys: Vec<(String, String)>,
}

fn index() -> &'static Mutex<Index> {
    static INDEX: OnceLock<Mutex<Index>> = OnceLock::new();
    INDEX.get_or_init(Default::default)
}

/// The browsers that keep Chromium-style profiles, and where.
fn browser_roots() -> Vec<(&'static str, &'static str, PathBuf)> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        for (id, name, path) in [
            ("chrome", "Chrome", "Google\\Chrome\\User Data"),
            (
                "chrome-beta",
                "Chrome Beta",
                "Google\\Chrome Beta\\User Data",
            ),
            ("edge", "Edge", "Microsoft\\Edge\\User Data"),
            ("brave", "Brave", "BraveSoftware\\Brave-Browser\\User Data"),
            ("vivaldi", "Vivaldi", "Vivaldi\\User Data"),
            ("chromium", "Chromium", "Chromium\\User Data"),
            (
                "arc",
                "Arc",
                "Packages\\TheBrowserCompany.Arc_ttt1ap7aakyb4\\LocalCache\\Local\\Arc\\User Data",
            ),
        ] {
            roots.push((id, name, local.join(path)));
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::home_dir() {
        let support = home.join("Library/Application Support");
        for (id, name, path) in [
            ("chrome", "Chrome", "Google/Chrome"),
            ("chrome-beta", "Chrome Beta", "Google/Chrome Beta"),
            ("edge", "Edge", "Microsoft Edge"),
            ("brave", "Brave", "BraveSoftware/Brave-Browser"),
            ("vivaldi", "Vivaldi", "Vivaldi"),
            ("chromium", "Chromium", "Chromium"),
            ("arc", "Arc", "Arc/User Data"),
        ] {
            roots.push((id, name, support.join(path)));
        }
    }
    roots
}

/// Every profile with a bookmarks file.
fn profiles() -> Vec<Profile> {
    let mut found = Vec::new();
    for (browser, _, root) in browser_roots() {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let files: Vec<PathBuf> = ["Bookmarks", "AccountBookmarks"]
                .iter()
                .map(|name| dir.join(name))
                .filter(|path| path.is_file())
                .collect();
            if files.is_empty() {
                continue;
            }
            let folder = dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            found.push(Profile {
                id: format!("{browser}/{folder}"),
                files,
            });
        }
    }
    found
}

/// The bookmarks in one Chromium `Bookmarks` file.
pub fn parse(text: &str, source: &str) -> Vec<Bookmark> {
    let Ok(document) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if let Some(roots) = document["roots"].as_object() {
        for root in roots.values() {
            walk(root, None, source, &mut found);
        }
    }
    found
}

fn walk(node: &Value, folder: Option<&str>, source: &str, found: &mut Vec<Bookmark>) {
    let name = node["name"].as_str().unwrap_or_default();
    match node["type"].as_str() {
        Some("url") => {
            let url = node["url"].as_str().unwrap_or_default();
            if url.starts_with("http://") || url.starts_with("https://") {
                found.push(Bookmark {
                    title: if name.trim().is_empty() {
                        url.to_string()
                    } else {
                        name.trim().to_string()
                    },
                    url: url.to_string(),
                    folder: folder.unwrap_or_default().to_string(),
                    source: source.to_string(),
                });
            }
        }
        Some("folder") => {
            let path = match folder {
                Some(parent) if !name.is_empty() => format!("{parent} › {name}"),
                Some(parent) => parent.to_string(),
                None => name.to_string(),
            };
            if let Some(children) = node["children"].as_array() {
                for child in children {
                    walk(child, Some(&path), source, found);
                }
            }
        }
        _ => {}
    }
}

/// Re-reads the files when one has changed, at most every few seconds.
fn refresh(index: &mut Index) {
    if index
        .checked
        .is_some_and(|checked| checked.elapsed() < Duration::from_secs(3))
    {
        return;
    }
    index.checked = Some(Instant::now());
    // Tests never read the real browsers' files.
    if cfg!(test) {
        return;
    }
    let local_states = stamped(
        browser_roots()
            .into_iter()
            .map(|(_, _, root)| root.join("Local State")),
    );
    if local_states != index.local_states {
        index.local_states = local_states;
        index.profiles = profiles();
    }
    let profiles = index.profiles.clone();
    let stamps: Vec<(PathBuf, Option<SystemTime>)> = profiles
        .iter()
        .flat_map(|profile| profile.files.iter())
        .map(|path| {
            (
                path.clone(),
                std::fs::metadata(path)
                    .and_then(|meta| meta.modified())
                    .ok(),
            )
        })
        .collect();
    if stamps == index.stamps {
        return;
    }
    index.stamps = stamps;
    let mut bookmarks = Vec::new();
    let mut seen = HashSet::new();
    for profile in profiles {
        for file in &profile.files {
            let Ok(text) = std::fs::read_to_string(file) else {
                continue;
            };
            for bookmark in parse(&text, &profile.id) {
                if seen.insert(bookmark.url.clone()) {
                    bookmarks.push(bookmark);
                }
            }
        }
    }
    index.keys = keys(&bookmarks);
    index.bookmarks = bookmarks;
}

fn stamped(paths: impl Iterator<Item = PathBuf>) -> Vec<(PathBuf, Option<SystemTime>)> {
    paths
        .map(|path| {
            let modified = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok();
            (path, modified)
        })
        .collect()
}

/// What a bookmark matches besides its title: its folder, lowercased, and its site.
fn keys(bookmarks: &[Bookmark]) -> Vec<(String, String)> {
    bookmarks
        .iter()
        .map(|bookmark| (bookmark.folder.to_lowercase(), host(&bookmark.url)))
        .collect()
}

/// The bookmark titled exactly `query` (any case), which Enter may open like an app.
pub fn exact(query: &str) -> Option<Bookmark> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    let mut index = index().lock().ok()?;
    refresh(&mut index);
    find_named(&index.bookmarks, query)
}

/// The bookmark among `bookmarks` titled exactly `query` (any case).
pub fn find_named(bookmarks: &[Bookmark], query: &str) -> Option<Bookmark> {
    let query = query.trim();
    bookmarks
        .iter()
        .find(|bookmark| !query.is_empty() && bookmark.title.eq_ignore_ascii_case(query))
        .cloned()
}

/// Bookmarks matching `query`, best first: by title, then by folder or site.
pub fn search(query: &str, limit: usize) -> Vec<Bookmark> {
    let Ok(mut index) = index().lock() else {
        return Vec::new();
    };
    refresh(&mut index);
    rank_by(&index.bookmarks, &index.keys, query, limit)
}

#[cfg(test)]
pub fn rank(bookmarks: &[Bookmark], query: &str, limit: usize) -> Vec<Bookmark> {
    rank_by(bookmarks, &keys(bookmarks), query, limit)
}

fn rank_by(
    bookmarks: &[Bookmark],
    keys: &[(String, String)],
    query: &str,
    limit: usize,
) -> Vec<Bookmark> {
    let query = query.trim();
    if query.is_empty() {
        return bookmarks.iter().take(limit).cloned().collect();
    }
    let lower = query.to_lowercase();
    let mut scored: Vec<(u8, &Bookmark)> = bookmarks
        .iter()
        .zip(keys)
        .filter_map(|(bookmark, (folder, site))| {
            let title = apps::strength(&bookmark.title, query).map(|found| match found {
                Strength::Exact => 6,
                Strength::Prefix => 5,
                Strength::WordPrefix => 4,
                Strength::Initials => 3,
                Strength::Substring => 2,
                Strength::Subsequence => 0,
            });
            let elsewhere = (folder.contains(&lower) || site.contains(&lower)).then_some(1);
            title
                .filter(|score| *score > 0)
                .or(elsewhere)
                .map(|score| (score, bookmark))
        })
        .collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, bookmark)| bookmark.clone())
        .collect()
}

pub fn host(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(|host| host.trim_start_matches("www.").to_string())
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{
        "roots": {
            "bookmark_bar": { "type": "folder", "name": "Bookmarks bar", "children": [
                { "type": "url", "name": "Music", "url": "https://music.youtube.com/" },
                { "type": "folder", "name": "Work", "children": [
                    { "type": "url", "name": "Jira board", "url": "https://acme.atlassian.net/jira" },
                    { "type": "url", "name": "", "url": "https://github.com/z3k-md" }
                ] },
                { "type": "url", "name": "Local", "url": "chrome://settings" }
            ] },
            "other": { "type": "folder", "name": "Other bookmarks", "children": [] }
        }
    }"#;

    #[test]
    fn reads_titles_urls_and_folder_paths() {
        let found = parse(FILE, "chrome/Default");
        assert_eq!(found.len(), 3, "browser pages are skipped");
        assert_eq!(found[0].title, "Music");
        assert_eq!(found[0].folder, "Bookmarks bar");
        assert_eq!(found[1].folder, "Bookmarks bar › Work");
        // A bookmark without a name shows its address.
        assert_eq!(found[2].title, "https://github.com/z3k-md");
        assert!(parse("not json", "x").is_empty());
    }

    #[test]
    fn ranks_by_title_then_folder_or_site() {
        let found = parse(FILE, "chrome/Default");
        assert_eq!(rank(&found, "music", 5)[0].title, "Music");
        assert_eq!(rank(&found, "jira", 5)[0].title, "Jira board");
        // "work" only matches the folder.
        assert_eq!(rank(&found, "work", 5)[0].title, "Jira board");
        // The site.
        assert_eq!(rank(&found, "atlassian", 5).len(), 1);
        assert!(rank(&found, "spotify", 5).is_empty());
    }

    #[test]
    fn hosts_drop_www() {
        assert_eq!(host("https://www.youtube.com/watch?v=1"), "youtube.com");
        assert_eq!(host("not a url"), "");
    }
}

#[cfg(test)]
mod machine {
    use super::*;

    /// Run by hand (`cargo test bookmarks -- --ignored --nocapture`) to see what this computer has.
    #[test]
    #[ignore]
    fn lists_this_computers_bookmarks() {
        for profile in profiles() {
            let count: usize = profile
                .files
                .iter()
                .filter_map(|file| std::fs::read_to_string(file).ok())
                .map(|text| parse(&text, &profile.id).len())
                .sum();
            println!("{}: {count}", profile.id);
        }
    }
}
