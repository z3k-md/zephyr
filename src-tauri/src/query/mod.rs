use serde::Serialize;

use crate::answer::{self, Answer};
use crate::apps::{self, App, Strength};
use crate::bookmarks::{self, Bookmark};
use crate::files::{self, Hit};
use crate::net::{ip, ports};
use crate::settings::{self, Match, Setting, Target};

mod catalog;

#[cfg(test)]
pub use catalog::NO_BOOKMARKS;
pub use catalog::{Bookmarks, Catalog};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub query: String,
    /// The bang that narrows the text to one kind of result (`!app`, `!f`, `!set`…), if any.
    pub scope: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// A web search for the text.
    Search {
        query: String,
    },
    /// A link typed out, opened as it is.
    Link {
        url: String,
    },
    Launch {
        app_id: String,
    },
    OpenSetting {
        setting_id: String,
    },
    OpenFile {
        path: String,
    },
    /// A bookmark's page, opened the way its row opens it.
    OpenBookmark {
        url: String,
    },
    /// An answer or an address, copied the way its row copies it.
    Copy {
        text: String,
    },
    Empty,
    Rejected {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum DispatchOutcome {
    Opened,
    Launched { app_id: String },
    SettingOpened { setting_id: String },
    FileOpened { path: String },
    Empty,
}

/// Bang words that narrow the bar to one kind of result rather than being part of the text.
pub fn is_scope(word: &str) -> bool {
    apps::is_scope(word)
        || settings::is_scope(word)
        || files::is_scope(word)
        || crate::notes::is_scope(word)
        || bookmarks::is_scope(word)
        || word == "type"
        || word == "emoji"
}

pub fn parse_input(input: &str) -> Parsed {
    let mut scopes = Vec::new();
    let mut words = Vec::new();
    for token in input.split_whitespace() {
        if let Some(body) = token.strip_prefix('!')
            && is_scope(&body.to_lowercase())
        {
            scopes.push(body.to_lowercase());
            continue;
        }
        words.push(token);
    }
    Parsed {
        query: words.join(" "),
        scope: scopes.pop(),
    }
}

/// How the bar reads typed text: the one ranking of what Enter does with it before the
/// user moves the selection. `suggest::gather` lists a reading's rows and `decide` acts on
/// it, so the row shown selected and plain Enter come from the same place.
pub struct Reading<'a> {
    /// The text without its scope bang.
    pub text: String,
    pub kind: Kind<'a>,
}

/// What the text is read as: its scope when it has one, or else the first of the rest that
/// fits, in this order.
pub enum Kind<'a> {
    /// Nothing typed.
    Blank,
    /// `!app`: the apps matching the text, best first; the most used before any is typed.
    Apps(Vec<&'a App>),
    /// `!set`: the matching settings pages; the usual ones before any text.
    Settings(Vec<&'a Setting>),
    /// `!f`: the matching files; the ones opened lately before any text.
    Files(Vec<Hit>),
    /// `!bm`: the matching bookmarks; the first ones before any text.
    Bookmarks(Vec<Bookmark>),
    /// `!note`: the bar lists the notes and opens or starts one from its rows.
    Notes,
    /// `!type`: the bar opens the typing test itself.
    Typing,
    /// `!emoji`: the emoji grid takes Enter.
    Emoji,
    /// A link, which names where the text goes, so apps stay out of the way.
    Link,
    /// "port 3000", or every listening port ("ports") with none named.
    Ports(Option<u16>),
    /// "my ip": this computer's addresses, the one it reaches the internet through first.
    Addresses(Vec<ip::Address>),
    /// A bare "settings": the system's settings app, then the app's own Settings and the
    /// usual pages.
    SettingsWord {
        app: Option<&'a App>,
        pages: Vec<&'a Setting>,
    },
    /// Any other text.
    Free(Free<'a>),
}

/// Free text: what leads its rows, and the apps it matches.
pub struct Free<'a> {
    pub lead: Lead<'a>,
    /// Apps matching the text, best first: ranked once, for the lead and the rows under it.
    pub apps: Vec<(&'a App, Strength)>,
}

/// What leads free text's rows and takes Enter: the first of these that fits.
pub enum Lead<'a> {
    /// "wifi settings", "settings dark": the pages asked for, best first. An app named
    /// exactly this text still wins, and so does the web once the text was sent there.
    Pages(Vec<Match<'a>>),
    /// An app the text names well enough to launch.
    App(&'a App),
    /// A bookmark titled exactly the text ("music"), opened like an app name.
    Bookmark(Bookmark),
    /// A calculation or time question, answered in the top row.
    Answer(Answer),
    /// None of them: the text goes to the web.
    Search,
}

/// Reads `input` the way the bar does.
pub fn read<'a>(input: &str, catalog: &Catalog<'a>) -> Reading<'a> {
    let Parsed { query: text, scope } = parse_input(input);
    let kind = match scope.as_deref() {
        Some(scope) => scoped(scope, &text, catalog),
        None if text.is_empty() => Kind::Blank,
        None => unscoped(&text, catalog),
    };
    Reading { text, kind }
}

fn scoped<'a>(scope: &str, text: &str, catalog: &Catalog<'a>) -> Kind<'a> {
    let idle = text.is_empty();
    if apps::is_scope(scope) {
        Kind::Apps(if idle {
            catalog.recent(8)
        } else {
            let ranked = catalog.ranked(text, 8);
            ranked.into_iter().map(|(app, _)| app).collect()
        })
    } else if settings::is_scope(scope) {
        Kind::Settings(if idle {
            starters(catalog.settings, 8)
        } else {
            settings::ranked(catalog.settings, text, 8)
        })
    } else if files::is_scope(scope) {
        Kind::Files(if idle {
            files::recent(catalog.file_opens, catalog.now, 8)
        } else {
            catalog.files(text, 8)
        })
    } else if bookmarks::is_scope(scope) {
        Kind::Bookmarks(catalog.bookmarks.matching(text, 8))
    } else if crate::notes::is_scope(scope) {
        Kind::Notes
    } else if scope == "type" {
        Kind::Typing
    } else {
        Kind::Emoji
    }
}

/// What an empty `!set` lists: the app's own Settings window, then the most-used OS pages.
fn starters(all: &[Setting], limit: usize) -> Vec<&Setting> {
    let own = all.iter().find(|setting| setting.id == "zephyr.settings");
    let system = all
        .iter()
        .filter(|setting| !matches!(setting.target, Target::Zephyr(_)));
    own.into_iter().chain(system).take(limit).collect()
}

fn unscoped<'a>(text: &str, catalog: &Catalog<'a>) -> Kind<'a> {
    if looks_like_url(text) {
        return Kind::Link;
    }
    if let Some(port) = ports::asked_port(text) {
        return Kind::Ports(Some(port));
    }
    if ports::asks_for_list(text) {
        return Kind::Ports(None);
    }
    if ip::is_query(text) {
        return Kind::Addresses((catalog.addresses)());
    }
    if settings::is_bare(text) {
        let own = catalog
            .settings
            .iter()
            .find(|setting| setting.id == "zephyr.settings");
        let usual = settings::favorites(catalog.settings, catalog.setting_opens, catalog.now, 4);
        return Kind::SettingsWord {
            app: catalog.system_settings_app(),
            pages: own.into_iter().chain(usual).collect(),
        };
    }
    Kind::Free(free(text, catalog))
}

fn free<'a>(text: &str, catalog: &Catalog<'a>) -> Free<'a> {
    let apps = catalog.ranked(text, 4);
    let pages = catalog.setting_intent(text);
    let lead = if !pages.is_empty() {
        Lead::Pages(pages)
    } else if let Some(app) = apps::preferred_of(&apps, catalog.overrides, text) {
        Lead::App(app)
    } else if let Some(bookmark) = catalog.bookmarks.named(text) {
        Lead::Bookmark(bookmark)
    } else if let Some(answer) = answer::inline(text, catalog.clock()) {
        Lead::Answer(answer)
    } else {
        Lead::Search
    };
    Free { lead, apps }
}

impl Reading<'_> {
    /// A scope's first row, which Enter takes once something is typed.
    fn first<'r, T>(&self, rows: &'r [T]) -> Option<&'r T> {
        if self.text.is_empty() {
            None
        } else {
            rows.first()
        }
    }

    /// Whether Enter acts on the first row listed for this reading. A port's and a note's
    /// rows are found by `suggest::gather`, which says for those.
    pub fn first_row_takes_enter(&self) -> bool {
        match &self.kind {
            Kind::Apps(apps) => self.first(apps).is_some(),
            Kind::Settings(pages) => self.first(pages).is_some(),
            Kind::Files(hits) => self.first(hits).is_some(),
            Kind::Bookmarks(found) => self.first(found).is_some(),
            Kind::Addresses(local) => !local.is_empty(),
            Kind::SettingsWord { app, pages } => app.is_some() || !pages.is_empty(),
            Kind::Free(free) => !matches!(free.lead, Lead::Search),
            Kind::Blank
            | Kind::Notes
            | Kind::Typing
            | Kind::Emoji
            | Kind::Link
            | Kind::Ports(_) => false,
        }
    }

    /// What Enter does with no row selected.
    pub fn decision(&self) -> Decision {
        let launch = |app: &App| Decision::Launch {
            app_id: app.id.clone(),
        };
        let open = |setting: &Setting| Decision::OpenSetting {
            setting_id: setting.id.to_string(),
        };
        match &self.kind {
            Kind::Blank => Decision::Empty,
            Kind::Apps(apps) => self.scope_enter("app", self.first(apps).map(|app| launch(app))),
            Kind::Settings(pages) => {
                self.scope_enter("setting", self.first(pages).map(|page| open(page)))
            }
            Kind::Files(hits) => self.scope_enter(
                "file",
                self.first(hits).map(|hit| Decision::OpenFile {
                    path: hit.path.clone(),
                }),
            ),
            // Bookmarks, notes and the typing test open from their rows and the emoji grid
            // takes its own Enter; plain Enter has nothing else to do.
            Kind::Bookmarks(_) | Kind::Notes | Kind::Typing | Kind::Emoji => Decision::Empty,
            Kind::Link => web(&self.text),
            // A port's rows are the bar's own, to show the process or quit it. With none of
            // them selected the text is searched, like the web row the bar shows when
            // nothing is using the port.
            Kind::Ports(_) => web(&self.text),
            // The address card copies the first address; with no network there is no card
            // and the text is searched.
            Kind::Addresses(local) => match local.first() {
                Some(address) => Decision::Copy {
                    text: address.value.clone(),
                },
                None => web(&self.text),
            },
            Kind::SettingsWord { app, pages } => match (app, pages.first()) {
                (Some(app), _) => launch(app),
                (None, Some(page)) => open(page),
                (None, None) => web(&self.text),
            },
            Kind::Free(free) => match &free.lead {
                Lead::Pages(pages) => open(pages[0].setting),
                Lead::App(app) => launch(app),
                Lead::Bookmark(bookmark) => Decision::OpenBookmark {
                    url: bookmark.url.clone(),
                },
                Lead::Answer(answer) => Decision::Copy {
                    text: answer.value.clone(),
                },
                Lead::Search => web(&self.text),
            },
        }
    }

    /// A scope's Enter: its first row, word that nothing matches, or nothing before any
    /// text is typed.
    fn scope_enter(&self, kind: &str, first: Option<Decision>) -> Decision {
        match first {
            Some(decision) => decision,
            None if self.text.is_empty() => Decision::Empty,
            None => Decision::Rejected {
                message: no_match(kind, &self.text),
            },
        }
    }
}

/// What a scope says when nothing in it matches the text.
pub fn no_match(kind: &str, text: &str) -> String {
    format!("No {kind} matches {text}")
}

/// What Enter does with `input`. `interpret` is off for a picked suggestion or recent
/// search, whose text goes to the web as it is rather than to an app it happens to name.
pub fn decide(input: &str, interpret: bool, catalog: Catalog<'_>) -> Decision {
    if interpret {
        return read(input, &catalog).decision();
    }
    let text = parse_input(input).query;
    if text.is_empty() {
        Decision::Empty
    } else {
        web(&text)
    }
}

/// Whether a web search of `input` goes against what plain Enter does with it: launching an
/// app or opening a settings page. Such a search is remembered, and Enter searches the
/// text from then on.
pub fn search_overrides_enter(input: &str, catalog: Catalog<'_>) -> bool {
    let unlearned = Catalog {
        overrides: &[],
        ..catalog
    };
    matches!(
        read(input, &unlearned).kind,
        Kind::Free(Free {
            lead: Lead::Pages(_) | Lead::App(_),
            ..
        })
    )
}

/// A link opens as typed; anything else is searched.
pub fn web(query: &str) -> Decision {
    if looks_like_url(query) {
        Decision::Link {
            url: ensure_scheme(query),
        }
    } else {
        Decision::Search {
            query: query.to_string(),
        }
    }
}

pub fn looks_like_url(input: &str) -> bool {
    let value = input.trim();
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        return false;
    }
    if value.starts_with("http://") || value.starts_with("https://") {
        return true;
    }

    let host = value.split(['/', '?', '#']).next().unwrap_or(value);
    let host_only = match host.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()) => {
            host
        }
        _ => host,
    };

    if host_only.eq_ignore_ascii_case("localhost") {
        return true;
    }

    host_only.contains('.')
        && !host_only.starts_with('.')
        && !host_only.ends_with('.')
        && host_only.chars().any(|ch| ch.is_ascii_alphabetic())
        && !host_only.contains('\\')
}

fn ensure_scheme(url: &str) -> String {
    let url = url.trim();
    if url.starts_with("http://") || url.starts_with("https://") {
        url.to_string()
    } else {
        format!("https://{url}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::LaunchEntry;
    use crate::files::FileIndex;

    const SETTINGS: &[Setting] = &[
        Setting {
            id: "zephyr.settings",
            title: "Zephyr Settings",
            keywords: &["preferences"],
            target: Target::Zephyr("general"),
        },
        Setting {
            id: "win.display",
            title: "Display",
            keywords: &["screen", "resolution"],
            target: Target::Uri("ms-settings:display"),
        },
        Setting {
            id: "win.colors",
            title: "Colors",
            keywords: &["dark mode"],
            target: Target::Uri("ms-settings:colors"),
        },
    ];

    /// What one fixture has installed, saved and learned.
    #[derive(Default)]
    struct World {
        apps: Vec<App>,
        bookmarks: Vec<Bookmark>,
        files: FileIndex,
        file_opens: Vec<LaunchEntry>,
        overrides: Vec<String>,
        /// Whether the computer is on a network, at `ADDRESS`.
        online: bool,
    }

    const ADDRESS: &str = "192.168.1.20";

    fn on_wifi() -> Vec<ip::Address> {
        vec![ip::Address {
            value: ADDRESS.into(),
            detail: "Wi-Fi · IPv4".into(),
            link: ip::Link::Wifi,
        }]
    }

    impl World {
        fn catalog(&self) -> Catalog<'_> {
            Catalog {
                apps: &self.apps,
                settings: SETTINGS,
                files: &self.files,
                bookmarks: &self.bookmarks,
                addresses: if self.online { on_wifi } else { Vec::new },
                launches: &[],
                file_opens: &self.file_opens,
                overrides: &self.overrides,
                setting_opens: &[],
                now: 0,
            }
        }

        fn sent_to_the_web(mut self, text: &str) -> Self {
            self.overrides.push(text.into());
            self
        }
    }

    /// A world with these apps, each one's id its name in lower case.
    fn apps(names: &[&str]) -> World {
        World {
            apps: names
                .iter()
                .map(|name| App {
                    id: name.to_lowercase(),
                    name: (*name).into(),
                })
                .collect(),
            ..World::default()
        }
    }

    const MUSIC: &str = "https://music.example/";

    fn bookmarked(mut world: World, titles: &[&str]) -> World {
        world.bookmarks = titles
            .iter()
            .map(|title| Bookmark {
                title: (*title).into(),
                url: format!(
                    "https://{}.example/",
                    title.to_lowercase().replace(' ', "-")
                ),
                folder: String::new(),
                source: String::new(),
            })
            .collect();
        world
    }

    /// The system's own settings app, as this platform names it.
    const SYSTEM_SETTINGS: &str = if cfg!(windows) {
        "Settings"
    } else {
        "System Settings"
    };

    /// What Enter comes to, whether a row was picked or `decide` was asked.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Enter {
        Search(String),
        Link(String),
        Launch(String),
        Setting(String),
        File(String),
        Bookmark(String),
        Copy(String),
        NewNote(String),
        Nothing,
    }

    fn search(text: &str) -> Enter {
        Enter::Search(text.into())
    }

    fn link(url: &str) -> Enter {
        Enter::Link(url.into())
    }

    fn launch(app_id: &str) -> Enter {
        Enter::Launch(app_id.into())
    }

    fn setting(setting_id: &str) -> Enter {
        Enter::Setting(setting_id.into())
    }

    fn enter_of(decision: Decision) -> Enter {
        match decision {
            Decision::Search { query } => Enter::Search(query),
            Decision::Link { url } => Enter::Link(url),
            Decision::Launch { app_id } => Enter::Launch(app_id),
            Decision::OpenSetting { setting_id } => Enter::Setting(setting_id),
            Decision::OpenFile { path } => Enter::File(path),
            Decision::OpenBookmark { url } => Enter::Bookmark(url),
            Decision::Copy { text } => Enter::Copy(text),
            Decision::Empty | Decision::Rejected { .. } => Enter::Nothing,
        }
    }

    fn rows(text: &str, world: &World) -> crate::suggest::SuggestResponse {
        tauri::async_runtime::block_on(crate::suggest::gather(text, &[], world.catalog(), false))
    }

    /// Plain Enter: what `decide` does with no row selected.
    fn plain_enter(text: &str, world: &World) -> Enter {
        enter_of(decide(text, true, world.catalog()))
    }

    /// Enter on the row the bar selects for `text` before the user moves: the one `gather`
    /// preselects, or the web row the bar puts on top of free text when it preselects none.
    fn enter_on_the_selected_row(text: &str, world: &World) -> Enter {
        let response = rows(text, world);
        let row = response
            .preselect
            .and_then(|index| response.items.get(index));
        match row {
            Some(row) => match row.kind.as_str() {
                "app" => Enter::Launch(row.app_id.clone().unwrap()),
                "setting" => Enter::Setting(row.setting_id.clone().unwrap()),
                "file" => Enter::File(row.path.clone().unwrap()),
                "bookmark" => Enter::Bookmark(row.query.clone()),
                "answer" | "netCard" => Enter::Copy(row.label.clone()),
                "noteNew" => Enter::NewNote(row.query.clone()),
                other => panic!("{text}: no Enter known for a {other} row"),
            },
            None if response.target.is_some() && !response.text.is_empty() => {
                enter_of(web(&response.text))
            }
            None => Enter::Nothing,
        }
    }

    /// Every fixture's text has one reading, so plain Enter and Enter on the selected row
    /// both come to what is listed here.
    #[test]
    fn enter_and_the_selected_row_follow_one_ranking() {
        let root = std::env::temp_dir().join(format!("zephyr-query-{}", std::process::id()));
        let documents = root.join("Documents");
        std::fs::create_dir_all(&documents).unwrap();
        let budget = documents.join("budget.xlsx");
        std::fs::write(&budget, b"").unwrap();
        let budget = budget.to_string_lossy().into_owned();
        let with_files = || World {
            files: FileIndex::with_paths(
                vec![root.clone()],
                &[(
                    &*format!("Documents{}budget.xlsx", std::path::MAIN_SEPARATOR),
                    false,
                )],
            ),
            ..World::default()
        };
        let file = || Enter::File(budget.clone());

        let fixtures: Vec<(World, Vec<(&str, Enter)>)> = vec![
            (
                World::default(),
                vec![
                    ("", Enter::Nothing),
                    ("   ", Enter::Nothing),
                    ("crispr", search("crispr")),
                    ("C++ templates", search("C++ templates")),
                    ("hello!world", search("hello!world")),
                    ("budget", search("budget")),
                    // An answer is copied, not searched.
                    ("12 * 7", Enter::Copy("84".into())),
                    ("5 km to miles", Enter::Copy("3.1069 miles".into())),
                    ("unix", Enter::Copy("0".into())),
                    // Only scope words are bangs; the rest stay in the text.
                    ("crispr !pm", search("crispr !pm")),
                    ("cats !w", search("cats !w")),
                    ("!", search("!")),
                    ("example.com", link("https://example.com")),
                    ("example.com/docs", link("https://example.com/docs")),
                    ("https://example.com", link("https://example.com")),
                    ("localhost:1420", link("https://localhost:1420")),
                    // A settings word at either end asks for the page.
                    ("display settings", setting("win.display")),
                    ("settings display", setting("win.display")),
                    ("displays prefs", setting("win.display")),
                    (
                        "iphone display settings not working",
                        search("iphone display settings not working"),
                    ),
                    // A page named exactly, without a settings word, still searches.
                    ("display", search("display")),
                    ("dark mode", search("dark mode")),
                    // With no system settings app, a bare "settings" opens the app's own.
                    ("settings", setting("zephyr.settings")),
                    ("!set dark mode", setting("win.colors")),
                    ("!set dark", setting("win.colors")),
                    ("display !settings", setting("win.display")),
                    ("!set wallpaper", Enter::Nothing),
                    ("!set", Enter::Nothing),
                    ("!app", Enter::Nothing),
                    ("!f", Enter::Nothing),
                    ("!bm", Enter::Nothing),
                    ("!bm music", Enter::Nothing),
                    ("!note", Enter::Nothing),
                    ("!type", Enter::Nothing),
                    ("!emoji", Enter::Nothing),
                    ("wave !emoji", Enter::Nothing),
                ],
            ),
            (
                apps(&["Excel"]),
                vec![
                    ("exc", launch("excel")),
                    ("excel pivot tables", search("excel pivot tables")),
                    ("cel !app", launch("excel")),
                    ("!app xl", Enter::Nothing),
                    ("!app", Enter::Nothing),
                ],
            ),
            // Text sent to the web on purpose stays there.
            (
                apps(&["Excel"]).sent_to_the_web("excel"),
                vec![("excel", search("excel")), ("exc", launch("excel"))],
            ),
            (
                World::default().sent_to_the_web("display settings"),
                vec![("display settings", search("display settings"))],
            ),
            // An app named exactly the text wins over the page it asks for.
            (
                apps(&["Display Settings"]),
                vec![("display settings", launch("display settings"))],
            ),
            (
                apps(&[SYSTEM_SETTINGS]),
                vec![("settings", launch(&SYSTEM_SETTINGS.to_lowercase()))],
            ),
            (
                apps(&["Visual Studio Code", "VSCodium"]),
                vec![
                    ("vs", launch("vscodium")),
                    ("vsc", launch("vscodium")),
                    ("!app code", launch("visual studio code")),
                    ("!app zzz", Enter::Nothing),
                ],
            ),
            (
                apps(&["DisplayFusion"]),
                vec![("display", launch("displayfusion"))],
            ),
            // A link stays a link whatever is installed.
            (
                apps(&["example.com"]),
                vec![("example.com", link("https://example.com"))],
            ),
            // The address card copies the address, even with an app named like the question.
            (
                World {
                    online: true,
                    ..apps(&["IP Scanner"])
                },
                vec![
                    ("ip", Enter::Copy(ADDRESS.into())),
                    ("my ip", Enter::Copy(ADDRESS.into())),
                    ("ip sc", launch("ip scanner")),
                ],
            ),
            // With no network there is no card, and the question is searched.
            (
                apps(&["IP Scanner"]),
                vec![
                    ("ip", search("ip")),
                    ("what's my ip?", search("what's my ip?")),
                ],
            ),
            (
                with_files(),
                vec![
                    ("!f budget", file()),
                    ("budg !files", file()),
                    ("!f taxes", Enter::Nothing),
                    ("!f", Enter::Nothing),
                    ("budget", search("budget")),
                ],
            ),
            // A file opened before shows under free text and in the empty scope, and takes
            // Enter in neither.
            (
                World {
                    file_opens: vec![LaunchEntry {
                        app_id: budget.clone(),
                        uses: 1,
                        last_used: 0,
                    }],
                    ..with_files()
                },
                vec![("budget", search("budget")), ("!f", Enter::Nothing)],
            ),
            (
                bookmarked(World::default(), &["Music", "Mail"]),
                vec![
                    // Only an exact title leads; other matches never take Enter.
                    ("music", Enter::Bookmark(MUSIC.into())),
                    ("mus", search("mus")),
                    ("!bm", Enter::Nothing),
                    ("!bm zzz", Enter::Nothing),
                ],
            ),
            // An app and a settings page both come before a bookmark of the same name.
            (
                bookmarked(apps(&["Music"]), &["Music"]),
                vec![("music", launch("music"))],
            ),
            (
                bookmarked(World::default(), &["Display Settings"]),
                vec![("display settings", setting("win.display"))],
            ),
        ];

        for (world, texts) in &fixtures {
            for (text, expected) in texts {
                assert_eq!(&plain_enter(text, world), expected, "plain Enter: {text}");
                assert_eq!(
                    &enter_on_the_selected_row(text, world),
                    expected,
                    "the selected row: {text}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// The readings whose selected row does something plain Enter doesn't: the text, the
    /// row's Enter, then plain Enter.
    #[test]
    fn plain_enter_leaves_these_rows_to_the_bar() {
        let saved = bookmarked(World::default(), &["Music", "Mail"]);
        let apart = [
            // The bookmark and note scopes open from their rows only.
            (
                &saved,
                "!bm mus",
                Enter::Bookmark(MUSIC.into()),
                Enter::Nothing,
            ),
            (
                &World::default(),
                "!note shopping",
                Enter::NewNote("shopping".into()),
                Enter::Nothing,
            ),
        ];
        for (world, text, on_row, plain) in apart {
            assert_eq!(enter_on_the_selected_row(text, world), on_row, "{text}");
            assert_eq!(plain_enter(text, world), plain, "{text}");
        }
    }

    /// Port rows are read from this computer's sockets, so only plain Enter is checked.
    #[test]
    fn a_port_question_never_launches_an_app() {
        let world = apps(&["Ports Monitor"]);
        assert_eq!(plain_enter("ports mon", &world), launch("ports monitor"));
        for text in ["ports", "port 3000", ":3000"] {
            assert_eq!(plain_enter(text, &world), search(text), "{text}");
        }
    }

    #[test]
    fn a_scope_with_no_match_says_so_in_the_list_and_on_enter() {
        let world = apps(&["Excel"]);
        for (text, message) in [
            ("!app xl", "No app matches xl"),
            ("!set wallpaper", "No setting matches wallpaper"),
            ("!f taxes", "No file matches taxes"),
        ] {
            assert_eq!(
                decide(text, true, world.catalog()),
                Decision::Rejected {
                    message: message.into()
                }
            );
            assert_eq!(rows(text, &world).notice.as_deref(), Some(message));
        }
    }

    #[test]
    fn a_picked_suggestion_searches_even_when_it_names_an_app() {
        let world = apps(&["Excel"]);
        let picked = |text: &str| decide(text, false, world.catalog());
        assert_eq!(
            picked("excel"),
            Decision::Search {
                query: "excel".into()
            }
        );
        assert_eq!(
            picked("example.com"),
            Decision::Link {
                url: "https://example.com".into()
            }
        );
        assert_eq!(picked("!app"), Decision::Empty);
    }

    #[test]
    fn a_search_overrides_enter_when_enter_would_launch_or_open_a_page() {
        let world = apps(&["Excel", "IP Scanner"]);
        let overrides = |text: &str| search_overrides_enter(text, world.catalog());
        assert!(overrides("excel"));
        assert!(overrides("display settings"));
        assert!(!overrides("excel pivot tables"));
        assert!(!overrides("example.com"));
        assert!(!overrides("settings"));
        assert!(!overrides("ip"));
        assert!(!overrides("!app excel"));
        // Text already learned still counts, so searching it again keeps it learned.
        let learned = apps(&["Excel"]).sent_to_the_web("excel");
        assert!(search_overrides_enter("excel", learned.catalog()));
    }

    #[test]
    fn only_scope_words_are_bangs() {
        assert!(is_scope("emoji"));
        assert!(!is_scope("emojis"));
        assert_eq!(
            parse_input("fire !emoji"),
            Parsed {
                query: "fire".into(),
                scope: Some("emoji".into()),
            }
        );
        assert_eq!(
            parse_input("!emoji arrow"),
            Parsed {
                query: "arrow".into(),
                scope: Some("emoji".into()),
            }
        );
        assert_eq!(
            parse_input("crispr !pm"),
            Parsed {
                query: "crispr !pm".into(),
                scope: None,
            }
        );
    }

    #[test]
    fn numbers_and_punctuation_are_not_links() {
        assert!(!looks_like_url("3.14"));
        assert!(!looks_like_url("hello!world"));
    }

    #[test]
    fn outcome_json_is_camel_case() {
        let json = serde_json::to_value(DispatchOutcome::SettingOpened {
            setting_id: "win.colors".into(),
        })
        .unwrap();
        assert_eq!(json["kind"], "settingOpened");
        assert_eq!(json["settingId"], "win.colors");
        let opened = serde_json::to_value(DispatchOutcome::Opened).unwrap();
        assert_eq!(opened["kind"], "opened");
    }
}
