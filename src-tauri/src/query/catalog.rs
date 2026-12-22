//! What local matching reads: the apps, settings pages, files, bookmarks and saved state a
//! query is matched against, borrowed for one read.

use crate::apps::{self, App, LaunchEntry, Strength};
use crate::bookmarks::Bookmark;

/// Browser bookmarks as local matching reads them: the browsers' own files in the app, a
/// fixed list in tests.
pub trait Bookmarks: Sync {
    /// The bookmark titled exactly `text` (any case).
    fn named(&self, text: &str) -> Option<Bookmark>;
    /// Bookmarks matching `text`, best first; with no text, the first ones.
    fn matching(&self, text: &str, limit: usize) -> Vec<Bookmark>;
}

#[cfg(test)]
impl Bookmarks for Vec<Bookmark> {
    fn named(&self, text: &str) -> Option<Bookmark> {
        let text = text.trim();
        self.iter()
            .find(|bookmark| !text.is_empty() && bookmark.title.eq_ignore_ascii_case(text))
            .cloned()
    }

    fn matching(&self, text: &str, limit: usize) -> Vec<Bookmark> {
        crate::bookmarks::rank(self, text, limit)
    }
}

/// A catalog's bookmarks for tests that have none.
#[cfg(test)]
pub static NO_BOOKMARKS: Vec<Bookmark> = Vec::new();

/// What local matching needs to know, borrowed from the app index, the settings catalog, the
/// file index, the browsers' bookmarks, the network and saved state.
#[derive(Clone, Copy)]
pub struct Catalog<'a> {
    pub apps: &'a [App],
    pub settings: &'a [crate::settings::Setting],
    pub files: &'a crate::files::FileIndex,
    pub bookmarks: &'a dyn Bookmarks,
    /// Reads this computer's addresses, the one it reaches the internet through first.
    pub addresses: fn() -> Vec<crate::net::ip::Address>,
    pub launches: &'a [LaunchEntry],
    /// Files opened from the bar, keyed by full path.
    pub file_opens: &'a [LaunchEntry],
    pub overrides: &'a [String],
    /// Settings pages opened from the bar, for ranking and the bare "settings" list.
    pub setting_opens: &'a [LaunchEntry],
    pub now: i64,
}

impl<'a> Catalog<'a> {
    pub fn ranked(&self, query: &str, limit: usize) -> Vec<(&'a App, Strength)> {
        apps::ranked(self.apps, self.launches, query, self.now, limit)
    }

    /// `now` as a moment, for answers about the time.
    pub fn clock(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(self.now, 0).unwrap_or_default()
    }

    /// Whether this text was sent to the web on purpose before.
    pub fn overridden(&self, query: &str) -> bool {
        let lowered = query.trim().to_lowercase();
        self.overrides.iter().any(|entry| entry == &lowered)
    }

    /// An app named exactly this text ("Terminal"), which wins over a settings page.
    pub fn named(&self, query: &str) -> Option<&'a App> {
        let query = query.trim();
        self.apps
            .iter()
            .find(|app| app.name.eq_ignore_ascii_case(query))
    }

    /// The system's own settings app: System Settings on a Mac, Settings on Windows.
    pub fn system_settings_app(&self) -> Option<&'a App> {
        let name = if cfg!(windows) {
            "Settings"
        } else {
            "System Settings"
        };
        self.apps.iter().find(|app| app.name == name)
    }

    /// The settings pages this text asks for ("wifi settings"), unless it went to the web
    /// before or an app is named exactly that.
    pub fn setting_intent(&self, query: &str) -> Vec<crate::settings::Match<'a>> {
        if self.overridden(query) || self.named(query).is_some() {
            return Vec::new();
        }
        crate::settings::intent(self.settings, query, self.setting_opens, self.now, 3)
    }

    pub fn recent(&self, limit: usize) -> Vec<&'a App> {
        apps::recent(self.apps, self.launches, self.now, limit)
    }

    pub fn files(&self, query: &str, limit: usize) -> Vec<crate::files::Hit> {
        self.files.search(query, self.file_opens, self.now, limit)
    }
}
