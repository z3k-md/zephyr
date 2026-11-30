//! Clipboard history: everything copied, searchable, pinnable, and pasteable back into the
//! app in front. Capture and paste are per-platform behind [`Platform`]; history, search and
//! storage are shared. History is encrypted at rest (see [`crypto`]).
//!
//! A [`History`] is built with the platform it watches and a [`Clock`]. The app keeps one,
//! made on first use, and the functions at the end of this file call into it. Tests build
//! their own around a clipboard and a clock that live in memory.
//!
//! Threads: every function here that reads or changes the history waits on its one lock,
//! and recording a copy can hold that for a moment (a large image is encrypted and written
//! to disk under it). So they are for any thread but the main one; a command runs them on
//! a blocking thread. `start` is the exception: it runs at startup, before anything else
//! can hold the lock. `can_paste`, `request_paste_permission`, `copy_png` and
//! `set_owner_window` take no lock and can be called anywhere.

pub mod crypto;
mod history;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(test)]
mod memory;
mod store;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crypto::Cipher;
use history::History;

use crate::util::now_secs;

/// How long the watcher waits between looks at the clipboard.
const POLL: Duration = Duration::from_millis(400);

// Settings

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClipboardSettings {
    pub enabled: bool,
    /// Ctrl+C, then Up, steps through history. A missing field stays on: a bare
    /// `bool` would read as off, and this ships on.
    #[serde(default = "default_cycle_keys")]
    pub cycle_keys: bool,
    /// Global shortcut that opens clipboard history; empty for none.
    pub shortcut: String,
    /// Days unpinned items are kept; 0 keeps them until the item limit.
    pub retention_days: u32,
    /// Apps whose copies are never recorded, by name or bundle id.
    pub ignored_apps: Vec<String>,
    /// Recognize text in copied images so they can be searched.
    pub recognize_text: bool,
}

#[cfg(target_os = "macos")]
pub const DEFAULT_SHORTCUT: &str = "command+shift+v";
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_SHORTCUT: &str = "alt+shift+v";

impl Default for ClipboardSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            cycle_keys: true,
            shortcut: DEFAULT_SHORTCUT.into(),
            retention_days: 90,
            ignored_apps: [
                "1Password",
                "Bitwarden",
                "Dashlane",
                "Enpass",
                "KeePass",
                "KeePassXC",
                "keeperpasswordmanager",
                "Keychain Access",
                "LastPass",
                "NordPass",
                "Passwords",
                "Proton Pass",
            ]
            .map(String::from)
            .to_vec(),
            recognize_text: true,
        }
    }
}

impl ClipboardSettings {
    pub fn normalized(mut self) -> Result<Self, String> {
        self.shortcut = self.shortcut.trim().to_string();
        if !self.shortcut.is_empty() {
            self.shortcut = crate::shortcut::canonical_shortcut(&self.shortcut)?;
        }
        let mut seen = Vec::<String>::new();
        self.ignored_apps.retain(|app| {
            let app = app.trim();
            let fresh = !app.is_empty() && !seen.iter().any(|seen| seen.eq_ignore_ascii_case(app));
            if fresh {
                seen.push(app.to_string());
            }
            fresh
        });
        self.ignored_apps = seen;
        Ok(self)
    }
}

fn default_cycle_keys() -> bool {
    true
}

// Items

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    Link,
    Color,
    Image,
    Files,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipItem {
    pub id: u64,
    pub kind: Kind,
    /// The text, link or color; for files, their paths one per line.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub image: Option<ImageInfo>,
    /// Text recognized in an image.
    #[serde(default)]
    pub ocr: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    pub first_copied: i64,
    pub last_copied: i64,
    pub copies: u32,
    pub pinned: bool,
    hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageInfo {
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

/// What the platform read off the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Files(Vec<String>),
    Image {
        png: Vec<u8>,
        width: u32,
        height: u32,
    },
}

#[derive(Debug, Clone)]
pub struct Capture {
    pub content: Content,
    /// The app in front when it was copied: (name, bundle or process id).
    pub source: Option<(String, String)>,
}

/// Which keys a paste sends to the app in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteKeys {
    /// The whole shortcut: Ctrl+V, or ⌘V on macOS.
    Shortcut,
    /// V alone, for when the user is already holding Ctrl down: the app in front reads it as
    /// a paste, and their hold on Ctrl is left as it is.
    #[cfg(any(windows, test))]
    VAlone,
}

/// Capture and paste for one OS.
pub trait Platform: Send + Sync {
    /// Changes whenever anything is copied.
    fn change_count(&self) -> i64;
    /// The clipboard's contents, or nothing when it is empty or marked concealed or transient
    /// (how password managers flag what they copy).
    fn read(&self) -> Option<Capture>;
    fn write(&self, content: &Content, plain: bool) -> Result<(), String>;
    /// Whether the app may send keystrokes; `prompt` asks the OS to show its permission dialog.
    fn can_paste(&self, prompt: bool) -> bool;
    /// Sends the paste keystroke to the app in front.
    fn send_paste(&self, keys: PasteKeys) -> Result<(), String>;
    fn recognize_text(&self, png: &[u8]) -> Option<String>;
}

/// For platforms whose capture isn't built yet: history stays empty.
#[cfg(not(any(target_os = "macos", windows)))]
struct Unsupported;

#[cfg(not(any(target_os = "macos", windows)))]
impl Platform for Unsupported {
    fn change_count(&self) -> i64 {
        0
    }
    fn read(&self) -> Option<Capture> {
        None
    }
    fn write(&self, _content: &Content, _plain: bool) -> Result<(), String> {
        Err("Clipboard history isn't available on this system yet".into())
    }
    fn can_paste(&self, _prompt: bool) -> bool {
        false
    }
    fn send_paste(&self, _keys: PasteKeys) -> Result<(), String> {
        Err("Pasting isn't available on this system yet".into())
    }
    fn recognize_text(&self, _png: &[u8]) -> Option<String> {
        None
    }
}

/// The time, and a way to do something a little later. The app uses [`SystemClock`]; tests
/// script their own, so the waits around a paste take no time.
pub trait Clock: Send + Sync {
    /// Seconds since the Unix epoch.
    fn now(&self) -> i64;
    /// Runs `work` on another thread once `delay` has passed.
    fn after(&self, delay: Duration, work: Box<dyn FnOnce() + Send>);
}

/// The machine's clock. Each piece of delayed work waits on a thread of its own.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        now_secs()
    }

    fn after(&self, delay: Duration, work: Box<dyn FnOnce() + Send>) {
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            work();
        });
    }
}

/// Where a history's key comes from: the OS keychain in the app, which can stop to ask the
/// user for access.
pub type Keychain = Box<dyn Fn() -> Result<Cipher, String> + Send + Sync>;

// What a history answers with

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSummary {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    pub source: Option<String>,
    pub last_copied: i64,
    pub copies: u32,
    pub pinned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipList {
    pub items: Vec<ClipSummary>,
    /// Why history is empty or off, when it is.
    pub problem: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipDetail {
    pub id: u64,
    pub kind: Kind,
    pub text: String,
    pub files: Vec<String>,
    /// A `data:image/png;base64,...` URL for images.
    pub image_url: Option<String>,
    pub image: Option<ImageInfo>,
    pub ocr: Option<String>,
    pub source: Option<String>,
    pub first_copied: i64,
    pub last_copied: i64,
    pub copies: u32,
    pub pinned: bool,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteOutcome {
    Pasted,
    /// Copied, but keystrokes can't be sent yet.
    NeedsPermission,
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa` as a CSS color, or an `rgb()`/`hsl()` function.
pub fn color_hex(text: &str) -> Option<String> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix('#')
        && matches!(hex.len(), 3 | 6 | 8)
        && hex.chars().all(|ch| ch.is_ascii_hexdigit())
    {
        return Some(format!("#{}", hex.to_ascii_lowercase()));
    }
    let lower = text.to_ascii_lowercase();
    let function = ["rgb(", "rgba(", "hsl(", "hsla("]
        .iter()
        .any(|prefix| lower.starts_with(prefix));
    (function && lower.ends_with(')') && lower.len() <= 40).then_some(lower)
}

// The app's history

/// The history of the real clipboard, made the first time something asks for it.
fn history() -> &'static Arc<History> {
    static HISTORY: OnceLock<Arc<History>> = OnceLock::new();
    HISTORY.get_or_init(|| {
        History::new(
            system(),
            Arc::new(SystemClock),
            Box::new(Cipher::from_keychain),
        )
    })
}

/// This OS's clipboard.
fn system() -> Arc<dyn Platform> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(macos::MacClipboard)
    }
    #[cfg(windows)]
    {
        Arc::new(self::windows::WinClipboard)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Arc::new(Unsupported)
    }
}

/// Pid of the app in front on macOS, Zephyr included. Nothing only when no app is in front.
#[cfg(target_os = "macos")]
pub(crate) fn frontmost_pid() -> Option<i32> {
    macos::frontmost_pid()
}

/// Windows needs a window to own what is written to the clipboard; the bar's will do.
#[cfg(windows)]
pub fn set_owner_window(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        self::windows::set_owner(hwnd);
    }
}

/// Loads saved history and starts watching the clipboard.
pub fn start(dir: PathBuf, settings: ClipboardSettings) {
    let history = history();
    history.open(dir, settings);
    // The keychain read and the history's decryption happen on the watcher's own thread, so
    // startup doesn't wait on them; nothing is recorded until the key is there anyway.
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            history.start_watching();
            loop {
                std::thread::sleep(POLL);
                // macOS: each check's pasteboard objects are let go before the next, rather
                // than piling up for the life of the thread.
                #[cfg(target_os = "macos")]
                objc2::rc::autoreleasepool(|_| history.poll());
                #[cfg(not(target_os = "macos"))]
                history.poll();
            }
        })
        .map_err(|err| log::error!("couldn't start clipboard history: {err}"))
        .ok();
}

/// On quit: lets a save still being written finish, so the last copy isn't lost.
pub fn flush() {
    history().flush(Duration::from_secs(2));
}

// Each function from here on is the `History` method of the same name, called on the app's
// history.

pub fn apply_settings(settings: ClipboardSettings) {
    history().apply_settings(settings);
}

#[cfg(windows)]
pub fn refresh_now() {
    history().refresh_now();
}

pub fn list(query: &str, filter: &str, limit: usize) -> ClipList {
    history().list(query, filter, limit)
}

#[cfg(windows)]
pub fn recent(limit: usize) -> Vec<ClipSummary> {
    history().recent(limit)
}

pub fn detail(id: u64) -> Result<ClipDetail, String> {
    history().detail(id)
}

pub fn drag_files(id: u64, dir: &Path) -> Result<Vec<String>, String> {
    history().drag_files(id, dir)
}

pub fn copy(id: u64, plain: bool) -> Result<(), String> {
    history().copy(id, plain)
}

pub fn paste(id: u64, plain: bool, hide: impl FnOnce()) -> Result<PasteOutcome, String> {
    history().paste(id, plain, hide)
}

pub fn copy_text(text: &str) -> Result<(), String> {
    history().copy_text(text)
}

pub fn paste_dictation(text: &str) -> Result<PasteOutcome, String> {
    history().paste_dictation(text)
}

#[cfg(windows)]
pub fn paste_with_ctrl_held(id: u64) -> Result<PasteOutcome, String> {
    history().paste_with_ctrl_held(id)
}

pub fn paste_text(text: &str, hide: impl FnOnce()) -> Result<PasteOutcome, String> {
    history().paste_text(text, hide)
}

pub fn can_paste() -> bool {
    history().can_paste()
}

pub fn request_paste_permission() -> bool {
    history().request_paste_permission()
}

pub fn copy_png(png: Vec<u8>) -> Result<(), String> {
    history().copy_png(png)
}

pub fn set_pinned(id: u64, pinned: bool) -> Result<(), String> {
    history().set_pinned(id, pinned)
}

pub fn delete(id: u64) -> Result<(), String> {
    history().delete(id)
}

pub fn clear(pinned_too: bool) -> Result<usize, String> {
    history().clear(pinned_too)
}

pub fn stats() -> HashMap<&'static str, usize> {
    history().stats()
}
