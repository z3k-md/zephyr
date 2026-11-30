//! The history itself: what was copied, held in memory behind one lock and saved encrypted.
//! It reaches the clipboard, the time and the keychain only through what it was built with.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

use super::crypto::Cipher;
use super::store::{Saved, Saver, Snapshot, read_saved};
use super::{
    Capture, ClipDetail, ClipItem, ClipList, ClipSummary, ClipboardSettings, Clock, Content,
    ImageInfo, Keychain, Kind, PasteKeys, PasteOutcome, Platform, color_hex,
};
use crate::util::{LogErr, write_atomic};

/// Most items kept, pinned ones aside; older ones go first.
const MAX_ITEMS: usize = 2000;
const MAX_TEXT_BYTES: usize = 1 << 20;

/// A clipboard history: the copies made on one clipboard, as that clipboard's platform reports
/// them. Shared between threads behind an [`Arc`].
pub struct History {
    platform: Arc<dyn Platform>,
    clock: Arc<dyn Clock>,
    keychain: Keychain,
    state: Mutex<State>,
    /// Shared by the watcher and [`History::refresh_now`], so both check the same count
    /// instead of racing into recording one copy twice.
    seen: Mutex<Seen>,
    /// Held for a whole unlock, so two callers never put up two keychain prompts.
    unlocking: Mutex<()>,
    saver: Saver,
}

struct State {
    items: Vec<ClipItem>,
    next_id: u64,
    dir: PathBuf,
    /// Shared with the saver thread, which encrypts outside the lock.
    cipher: Option<Arc<Cipher>>,
    settings: ClipboardSettings,
    /// The change count of the history's own last write, which is not a new copy.
    own_write: Option<i64>,
    problem: Option<String>,
}

/// The change count the watcher last saw, and how many times it has looked.
struct Seen {
    last: Option<i64>,
    ticks: u32,
}

/// Something to put on the clipboard: an item from the history, or text from elsewhere in
/// Zephyr.
enum Put<'a> {
    Item { id: u64, plain: bool },
    Text(&'a str),
}

/// How a paste follows what was put on the clipboard.
struct Paste {
    keys: PasteKeys,
    /// How long the app in front gets before the paste key goes out, from another thread.
    /// `None` sends the key at once, before the paste returns.
    after: Option<Duration>,
    /// Whether what the clipboard held before goes back once the paste has been read.
    restore: bool,
}

impl Paste {
    /// From the bar: the app behind it gets a moment to take focus back.
    const FROM_THE_BAR: Self = Self {
        keys: PasteKeys::Shortcut,
        after: Some(Duration::from_millis(120)),
        restore: false,
    };
    /// Dictation: the app in front never lost focus, and the clipboard is only borrowed.
    const DICTATION: Self = Self {
        keys: PasteKeys::Shortcut,
        after: Some(Duration::from_millis(30)),
        restore: true,
    };
    /// From the cycler: the app in front never lost focus and Ctrl is still down under the
    /// user's finger, so V alone pastes and there is nothing to wait for.
    #[cfg(any(windows, test))]
    const WITH_CTRL_HELD: Self = Self {
        keys: PasteKeys::VAlone,
        after: None,
        restore: false,
    };
}

/// How long the app in front gets to read a paste before the clipboard is put back.
const RESTORE_AFTER: Duration = Duration::from_millis(500);

impl History {
    /// An empty, locked history with the default settings and nowhere to save.
    /// [`History::open`] gives it both, and [`History::start_watching`] reads what was saved.
    pub fn new(
        platform: Arc<dyn Platform>,
        clock: Arc<dyn Clock>,
        keychain: Keychain,
    ) -> Arc<Self> {
        Arc::new(Self {
            platform,
            clock,
            keychain,
            state: Mutex::new(State {
                items: Vec::new(),
                next_id: 1,
                dir: PathBuf::new(),
                cipher: None,
                settings: ClipboardSettings::default(),
                own_write: None,
                problem: None,
            }),
            seen: Mutex::new(Seen {
                last: None,
                ticks: 0,
            }),
            unlocking: Mutex::new(()),
            saver: Saver::new(),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, String> {
        self.state
            .lock()
            .map_err(|_| "Clipboard history is unavailable".to_string())
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Sets where the history is saved and the settings it starts with. Nothing is read yet.
    pub fn open(&self, dir: PathBuf, settings: ClipboardSettings) {
        if let Ok(mut state) = self.lock() {
            state.dir = dir;
            state.settings = settings;
        }
    }

    /// Reads the key and the saved history when history is on, then counts copies from what
    /// the clipboard holds now. The keychain can stop to ask the user, so the app calls this
    /// on the watcher's thread rather than at startup.
    pub fn start_watching(&self) {
        if self.lock().is_ok_and(|state| state.settings.enabled) {
            self.unlock();
        }
        let mut seen = self.seen();
        if seen.last.is_none() {
            seen.last = Some(self.platform.change_count());
        }
    }

    pub fn apply_settings(&self, settings: ClipboardSettings) {
        let enabling = {
            let Ok(mut state) = self.lock() else {
                return;
            };
            let enabling = settings.enabled && !state.settings.enabled;
            state.settings = settings;
            enabling
        };
        if enabling {
            self.unlock();
        }
        if let Ok(mut state) = self.lock() {
            state.prune(self.clock.now());
            self.save(&state);
        }
    }

    /// Reads the key and the saved history. Until this succeeds nothing is recorded.
    ///
    /// The keychain can stop to ask the user for access, so the slow part runs without the
    /// history lock; only installing the result takes it.
    fn unlock(&self) {
        let Ok(_unlocking) = self.unlocking.lock() else {
            return;
        };
        let dir = match self.lock() {
            Ok(state) if state.cipher.is_none() => state.dir.clone(),
            _ => return,
        };
        // Nothing is recorded or saved while there's no key, so the file can't change under us.
        let result = (self.keychain)().map(|cipher| {
            let saved = read_saved(&dir, &cipher);
            (cipher, saved)
        });
        let Ok(mut state) = self.lock() else {
            return;
        };
        // Unlocked some other way meanwhile: keep that key and what it loaded.
        if state.cipher.is_some() {
            return;
        }
        match result {
            Ok((cipher, saved)) => {
                if let Some(saved) = saved {
                    state.items = saved.items;
                    state.next_id = saved.next_id.max(1);
                }
                state.cipher = Some(Arc::new(cipher));
                state.problem = None;
                state.prune(self.clock.now());
            }
            Err(err) => {
                log::error!("clipboard history is off: {err}");
                state.problem = Some(err);
            }
        }
    }

    /// Hands a copy of the history to the saver thread. Encrypting and writing all of it takes
    /// a while for a big history, too long to hold the lock the bar reads through.
    fn save(&self, state: &State) {
        let Some(cipher) = &state.cipher else {
            return;
        };
        self.saver.queue(Snapshot {
            path: state.dir.join("history.bin"),
            cipher: Arc::clone(cipher),
            saved: Saved {
                next_id: state.next_id,
                items: state.items.clone(),
            },
        });
    }

    /// Waits, up to `limit`, for a save still being written.
    pub fn flush(&self, limit: Duration) {
        self.saver.flush(limit);
    }

    // Watching

    /// One watcher tick: records what was copied since the last look.
    pub fn poll(self: &Arc<Self>) {
        let mut seen = self.seen();
        if seen.last.is_none() {
            return;
        }
        seen.ticks = seen.ticks.wrapping_add(1);
        let ticks = seen.ticks;
        if let Some(last) = seen.last.as_mut() {
            self.check(last, ticks);
        }
    }

    /// Records a copy that landed since the watcher's last look, right now.
    ///
    /// The watcher sleeps between checks, so Ctrl+C and an immediate Up can ask for
    /// history before that copy is in it. Safe from another thread: it takes the same
    /// lock as the watcher around the check.
    #[cfg(any(windows, test))]
    pub fn refresh_now(self: &Arc<Self>) {
        let mut seen = self.seen();
        let Some(last) = seen.last.as_mut() else {
            return;
        };
        // Not a watcher tick. Tick 0 would also retry a keychain prompt.
        self.check(last, 1);
    }

    /// One look at the clipboard: records what was copied since the last.
    fn check(self: &Arc<Self>, last: &mut i64, ticks: u32) {
        // The keychain refuses while the Mac is asleep or locked; try again every ~30 s, but
        // never re-ask after the user declined.
        if ticks.is_multiple_of(75)
            && self.lock().is_ok_and(|state| {
                state.settings.enabled
                    && state.cipher.is_none()
                    && state
                        .problem
                        .as_deref()
                        .is_some_and(|problem| problem.contains("UI"))
            })
        {
            self.unlock();
        }
        let current = self.platform.change_count();
        if current == *last {
            return;
        }
        *last = current;
        {
            let Ok(mut state) = self.lock() else {
                return;
            };
            if !state.settings.enabled || state.cipher.is_none() {
                return;
            }
            if state.own_write.take() == Some(current) {
                return;
            }
        }

        // Reading can be slow for big images, so it happens outside the lock.
        let Some(capture) = self.platform.read() else {
            return;
        };
        let Ok(mut state) = self.lock() else {
            return;
        };
        if state.ignores(capture.source.as_ref()) {
            return;
        }
        let image = match &capture.content {
            Content::Image { png, .. } if state.settings.recognize_text => Some(png.clone()),
            _ => None,
        };
        let added = state.record(capture, self.clock.now());
        self.save(&state);
        drop(state);

        if let (Some(id), Some(png)) = (added, image) {
            self.recognize_later(id, png);
        }
    }

    /// Text recognition takes a moment, so it fills in after the image is already listed.
    fn recognize_later(self: &Arc<Self>, id: u64, png: Vec<u8>) {
        let history = Arc::clone(self);
        self.clock.after(
            Duration::ZERO,
            Box::new(move || {
                let Some(text) = history.platform.recognize_text(&png) else {
                    return;
                };
                if let Ok(mut state) = history.lock()
                    && let Some(item) = state.items.iter_mut().find(|item| item.id == id)
                {
                    item.ocr = Some(text);
                    history.save(&state);
                }
            }),
        );
    }

    // Queries

    pub fn list(&self, query: &str, filter: &str, limit: usize) -> ClipList {
        let Ok(state) = self.lock() else {
            return ClipList {
                items: Vec::new(),
                problem: Some("Clipboard history is unavailable".into()),
                enabled: false,
            };
        };
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut matches: Vec<&ClipItem> = state
            .items
            .iter()
            .filter(|item| match filter {
                "pinned" => item.pinned,
                "text" => item.kind == Kind::Text,
                "link" => item.kind == Kind::Link,
                "color" => item.kind == Kind::Color,
                "image" => item.kind == Kind::Image,
                "files" => item.kind == Kind::Files,
                _ => true,
            })
            .filter(|item| words.is_empty() || matches_words(item, &words))
            .collect();
        matches.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.last_copied.cmp(&a.last_copied))
                .then(b.id.cmp(&a.id))
        });
        ClipList {
            items: matches.into_iter().take(limit).map(summary).collect(),
            problem: state.problem.clone(),
            enabled: state.settings.enabled,
        }
    }

    /// Unpinned history, newest first. Empty when history is off or still locked.
    #[cfg(any(windows, test))]
    pub fn recent(&self, limit: usize) -> Vec<ClipSummary> {
        let Ok(state) = self.lock() else {
            return Vec::new();
        };
        if !state.settings.enabled || state.cipher.is_none() {
            return Vec::new();
        }
        let mut items: Vec<&ClipItem> = state.items.iter().filter(|item| !item.pinned).collect();
        items.sort_by(|a, b| b.last_copied.cmp(&a.last_copied).then(b.id.cmp(&a.id)));
        items.into_iter().take(limit).map(summary).collect()
    }

    pub fn detail(&self, id: u64) -> Result<ClipDetail, String> {
        let state = self.lock()?;
        let item = state
            .items
            .iter()
            .find(|item| item.id == id)
            .ok_or("That item is no longer in your history")?;
        let image_url = (item.kind == Kind::Image)
            .then(|| state.image_png(id))
            .flatten()
            .map(|png| format!("data:image/png;base64,{}", STANDARD.encode(png)));
        Ok(ClipDetail {
            id: item.id,
            kind: item.kind,
            text: truncate(&item.text, 100_000),
            files: item.files.clone(),
            image_url,
            image: item.image,
            ocr: item.ocr.clone(),
            source: item.source.clone(),
            first_copied: item.first_copied,
            last_copied: item.last_copied,
            copies: item.copies,
            pinned: item.pinned,
            color: (item.kind == Kind::Color)
                .then(|| color_hex(&item.text))
                .flatten(),
        })
    }

    /// Files to drag a history item out as: a files item's own paths, an image as a PNG and text
    /// (or a link or color) as a .txt, both written into `dir`.
    pub fn drag_files(&self, id: u64, dir: &Path) -> Result<Vec<String>, String> {
        let state = self.lock()?;
        let item = state
            .items
            .iter()
            .find(|item| item.id == id)
            .ok_or("That item is no longer in your history")?;
        if item.kind == Kind::Files {
            return Ok(item.files.clone());
        }
        fs::create_dir_all(dir).map_err(|err| err.to_string())?;
        let (name, bytes) = if item.kind == Kind::Image {
            let png = state
                .image_png(id)
                .ok_or("That image is no longer in your history")?;
            (format!("Clipboard image {id}.png"), png)
        } else {
            (
                format!("Clipboard text {id}.txt"),
                item.text.clone().into_bytes(),
            )
        };
        let path = dir.join(name);
        fs::write(&path, bytes).map_err(|err| err.to_string())?;
        Ok(vec![path.to_string_lossy().into_owned()])
    }

    // Copying and pasting

    /// Puts an item back on the clipboard and moves it to the top of history.
    pub fn copy(&self, id: u64, plain: bool) -> Result<(), String> {
        self.put(Put::Item { id, plain }).map(drop)
    }

    /// Puts text on the clipboard the way a copy from Zephyr does: history records it once
    /// (unless Zephyr is an ignored app), and the watcher skips this write so it isn't recorded
    /// again. Nothing is put back afterwards.
    pub fn copy_text(&self, text: &str) -> Result<(), String> {
        self.put(Put::Text(text)).map(drop)
    }

    /// Copies an item, then pastes it into the app in front once the bar is out of the way.
    pub fn paste(
        self: &Arc<Self>,
        id: u64,
        plain: bool,
        hide: impl FnOnce(),
    ) -> Result<PasteOutcome, String> {
        self.put_and_paste(Put::Item { id, plain }, Paste::FROM_THE_BAR, hide)
    }

    /// Copies `text`, then pastes it into the app in front once the bar is out of the way.
    pub fn paste_text(
        self: &Arc<Self>,
        text: &str,
        hide: impl FnOnce(),
    ) -> Result<PasteOutcome, String> {
        self.put_and_paste(Put::Text(text), Paste::FROM_THE_BAR, hide)
    }

    /// Copies `text` the way [`History::copy_text`] does, then pastes it into the app that
    /// already has focus. About 30 ms later the paste key goes out; about 500 ms after that, if
    /// the clipboard still holds this write, the previous contents are put back and marked as
    /// the history's own write so the watcher does not record them again. Nothing to put back
    /// leaves the dictation there. No paste permission leaves the text on the clipboard and
    /// does not restore.
    pub fn paste_dictation(self: &Arc<Self>, text: &str) -> Result<PasteOutcome, String> {
        self.put_and_paste(Put::Text(text), Paste::DICTATION, || {})
    }

    /// Copies an item, then pastes it by sending V alone, at once. For the cycler: its user
    /// is still holding Ctrl, and the app they are pasting into never lost focus.
    #[cfg(any(windows, test))]
    pub fn paste_with_ctrl_held(self: &Arc<Self>, id: u64) -> Result<PasteOutcome, String> {
        self.put_and_paste(Put::Item { id, plain: false }, Paste::WITH_CTRL_HELD, || {})
    }

    /// Puts an item or some text on the clipboard: every copy Zephyr makes from its history or
    /// of text of its own. Returns the change count of the write.
    fn put(&self, what: Put<'_>) -> Result<i64, String> {
        match what {
            Put::Item { id, plain } => {
                let mut state = self.lock()?;
                let item = state
                    .items
                    .iter()
                    .find(|item| item.id == id)
                    .cloned()
                    .ok_or("That item is no longer in your history")?;
                let content = match item.kind {
                    Kind::Image => Content::Image {
                        png: state.image_png(id).ok_or("That image couldn't be read")?,
                        width: item.image.map_or(0, |image| image.width),
                        height: item.image.map_or(0, |image| image.height),
                    },
                    Kind::Files if !plain => Content::Files(item.files.clone()),
                    _ => Content::Text(item.text.clone()),
                };
                let written = self.write_own(&mut state, &content, plain)?;
                let now = self.clock.now();
                if let Some(entry) = state.items.iter_mut().find(|entry| entry.id == id) {
                    entry.last_copied = now;
                }
                self.save(&state);
                Ok(written)
            }
            Put::Text(text) => {
                // A line break alone is something to copy: dictating "new line" pastes one.
                let blank = text.trim().is_empty() && !text.contains('\n');
                if blank || text.len() > MAX_TEXT_BYTES {
                    return Err("Nothing to copy".into());
                }
                let mut state = self.lock()?;
                let written =
                    self.write_own(&mut state, &Content::Text(text.to_string()), false)?;
                let source = Some(("Zephyr".to_string(), "zephyr".to_string()));
                if state.settings.enabled
                    && state.cipher.is_some()
                    && !state.ignores(source.as_ref())
                {
                    let _ = state.record(
                        Capture {
                            content: Content::Text(text.to_string()),
                            source,
                        },
                        self.clock.now(),
                    );
                    self.save(&state);
                }
                Ok(written)
            }
        }
    }

    /// Writes to the clipboard and marks the write as the history's own, so the watcher
    /// doesn't record it as a new copy. `state` stays locked across both, so the watcher
    /// can't look in between. Returns the change count of the write.
    fn write_own(&self, state: &mut State, content: &Content, plain: bool) -> Result<i64, String> {
        self.platform.write(content, plain)?;
        let written = self.platform.change_count();
        state.own_write = Some(written);
        Ok(written)
    }

    /// Puts `what` on the clipboard, then pastes it into the app in front. Without permission
    /// to send keys it stops at the copy and has the OS ask for it. Otherwise `hide` runs, to
    /// get Zephyr's own window out of the way, and the paste key follows.
    fn put_and_paste(
        self: &Arc<Self>,
        what: Put<'_>,
        paste: Paste,
        hide: impl FnOnce(),
    ) -> Result<PasteOutcome, String> {
        // What goes back afterwards has to be read before the write replaces it.
        let previous = paste
            .restore
            .then(|| self.platform.read())
            .flatten()
            .map(|capture| capture.content);
        let written = self.put(what)?;
        if !self.platform.can_paste(false) {
            self.platform.can_paste(true);
            return Ok(PasteOutcome::NeedsPermission);
        }
        hide();
        let history = Arc::clone(self);
        let keys = paste.keys;
        let send = move || {
            if let Err(err) = history.platform.send_paste(keys) {
                log::error!("couldn't paste: {err}");
                return;
            }
            let Some(previous) = previous else {
                return;
            };
            let later = Arc::clone(&history);
            history.clock.after(
                RESTORE_AFTER,
                Box::new(move || later.restore(&previous, written)),
            );
        };
        match paste.after {
            Some(delay) => self.clock.after(delay, Box::new(send)),
            None => send(),
        }
        Ok(PasteOutcome::Pasted)
    }

    /// Puts back what the clipboard held before a paste, unless something was copied since.
    fn restore(&self, previous: &Content, written: i64) {
        // Held across the write so the watcher can't record the restore before it's marked ours.
        let Ok(mut state) = self.lock() else {
            return;
        };
        // Checked under the lock: a copy made while waiting for it stays.
        if self.platform.change_count() != written {
            return;
        }
        if let Err(err) = self.write_own(&mut state, previous, false) {
            log::error!("couldn't restore the clipboard: {err}");
        }
    }

    pub fn can_paste(&self) -> bool {
        self.platform.can_paste(false)
    }

    pub fn request_paste_permission(&self) -> bool {
        self.platform.can_paste(true)
    }

    /// Puts a PNG on the clipboard as an image, as a debug snapshot does. History records it
    /// like any other copy.
    pub fn copy_png(&self, png: Vec<u8>) -> Result<(), String> {
        // The size is in the PNG's header chunk, right after the signature.
        let size = |at: usize| {
            png.get(at..at + 4)
                .map(|bytes| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        };
        let (Some(width), Some(height)) = (size(16), size(20)) else {
            return Err("That isn't a PNG".into());
        };
        self.platform
            .write(&Content::Image { png, width, height }, false)
    }

    pub fn set_pinned(&self, id: u64, pinned: bool) -> Result<(), String> {
        let mut state = self.lock()?;
        let item = state
            .items
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or("That item is no longer in your history")?;
        item.pinned = pinned;
        self.save(&state);
        Ok(())
    }

    pub fn delete(&self, id: u64) -> Result<(), String> {
        let mut state = self.lock()?;
        let _ = fs::remove_file(state.image_path(id));
        state.items.retain(|item| item.id != id);
        self.save(&state);
        Ok(())
    }

    /// Clears history; pinned items stay unless `pinned_too`.
    pub fn clear(&self, pinned_too: bool) -> Result<usize, String> {
        let mut state = self.lock()?;
        let doomed: Vec<u64> = state
            .items
            .iter()
            .filter(|item| pinned_too || !item.pinned)
            .map(|item| item.id)
            .collect();
        for id in &doomed {
            let _ = fs::remove_file(state.image_path(*id));
        }
        state.items.retain(|item| !pinned_too && item.pinned);
        self.save(&state);
        Ok(doomed.len())
    }

    /// Counts by kind, for the settings page.
    pub fn stats(&self) -> HashMap<&'static str, usize> {
        let mut counts = HashMap::new();
        if let Ok(state) = self.lock() {
            counts.insert("total", state.items.len());
            counts.insert(
                "pinned",
                state.items.iter().filter(|item| item.pinned).count(),
            );
        }
        counts
    }
}

impl State {
    fn record(&mut self, capture: Capture, now: i64) -> Option<u64> {
        let source_name = capture.source.as_ref().map(|(name, _)| name.clone());
        let (kind, text, files, png) = match capture.content {
            Content::Text(text) => {
                if text.trim().is_empty() || text.len() > MAX_TEXT_BYTES {
                    return None;
                }
                (classify(&text), text, Vec::new(), None)
            }
            Content::Files(files) if !files.is_empty() => {
                (Kind::Files, files.join("\n"), files, None)
            }
            Content::Files(_) => return None,
            Content::Image { png, width, height } => (
                Kind::Image,
                String::new(),
                Vec::new(),
                Some((png, width, height)),
            ),
        };
        let hash = {
            let mut hasher = Sha256::new();
            hasher.update(format!("{kind:?}"));
            hasher.update(text.as_bytes());
            if let Some((png, _, _)) = &png {
                hasher.update(png);
            }
            hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };

        if let Some(existing) = self.items.iter_mut().find(|item| item.hash == hash) {
            existing.last_copied = now;
            existing.copies = existing.copies.saturating_add(1);
            if source_name.is_some() {
                existing.source = source_name;
            }
            return None;
        }

        let id = self.next_id;
        self.next_id += 1;
        let image = match png {
            Some((png, width, height)) => {
                let cipher = self.cipher.as_ref()?;
                let sealed = cipher.seal(&png).ok()?;
                write_atomic(&self.image_path(id), &sealed)
                    .log_err("couldn't save a copied image")?;
                Some(ImageInfo {
                    width,
                    height,
                    bytes: png.len() as u64,
                })
            }
            None => None,
        };
        self.items.push(ClipItem {
            id,
            kind,
            text,
            files,
            image,
            ocr: None,
            source: source_name,
            first_copied: now,
            last_copied: now,
            copies: 1,
            pinned: false,
            hash,
        });
        self.prune(now);
        Some(id)
    }

    fn image_path(&self, id: u64) -> PathBuf {
        self.dir.join("images").join(format!("{id}.bin"))
    }

    fn image_png(&self, id: u64) -> Option<Vec<u8>> {
        let sealed = fs::read(self.image_path(id)).ok()?;
        self.cipher.as_ref()?.open(&sealed).ok()
    }

    /// Drops unpinned items past the retention period or the item limit.
    fn prune(&mut self, now: i64) {
        let retention = i64::from(self.settings.retention_days) * 86_400;
        let mut unpinned: Vec<(i64, u64)> = self
            .items
            .iter()
            .filter(|item| !item.pinned)
            .map(|item| (item.last_copied, item.id))
            .collect();
        unpinned.sort_unstable_by(|a, b| b.cmp(a));
        let mut drop: Vec<u64> = unpinned
            .iter()
            .enumerate()
            .filter(|(index, (last, _))| {
                *index >= MAX_ITEMS || (retention > 0 && now - last > retention)
            })
            .map(|(_, (_, id))| *id)
            .collect();
        drop.sort_unstable();
        if drop.is_empty() {
            return;
        }
        for id in &drop {
            let _ = fs::remove_file(self.image_path(*id));
        }
        self.items
            .retain(|item| drop.binary_search(&item.id).is_err());
    }

    fn ignores(&self, source: Option<&(String, String)>) -> bool {
        let Some((name, id)) = source else {
            return false;
        };
        // "KeePass.exe" and "KeePass" name the same Windows app.
        let bare = |app: &str| {
            let app = app.trim();
            app.strip_suffix(".exe")
                .or_else(|| app.strip_suffix(".EXE"))
                .unwrap_or(app)
                .to_lowercase()
        };
        let (name, id) = (bare(name), bare(id));
        self.settings.ignored_apps.iter().any(|ignored| {
            let ignored = bare(ignored);
            ignored == name || ignored == id
        })
    }
}

/// Links and colors get their own kinds so they can be filtered and previewed.
fn classify(text: &str) -> Kind {
    let trimmed = text.trim();
    if trimmed.contains(char::is_whitespace) {
        return Kind::Text;
    }
    if color_hex(trimmed).is_some() {
        return Kind::Color;
    }
    let lower = trimmed.to_ascii_lowercase();
    if ["https://", "http://", "mailto:", "ftp://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return Kind::Link;
    }
    Kind::Text
}

fn matches_words(item: &ClipItem, words: &[String]) -> bool {
    let haystack = format!(
        "{}\n{}\n{}",
        item.text,
        item.ocr.as_deref().unwrap_or_default(),
        item.source.as_deref().unwrap_or_default()
    )
    .to_lowercase();
    words.iter().all(|word| haystack.contains(word.as_str()))
}

fn summary(item: &ClipItem) -> ClipSummary {
    let title = match item.kind {
        Kind::Image => match &item.image {
            Some(image) => format!("Image ({}×{})", image.width, image.height),
            None => "Image".into(),
        },
        Kind::Files => item
            .files
            .iter()
            .map(|path| file_name(path))
            .collect::<Vec<_>>()
            .join(", "),
        _ => item
            .text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_string(),
    };
    ClipSummary {
        id: item.id,
        kind: item.kind,
        title: truncate(&title, 160),
        source: item.source.clone(),
        last_copied: item.last_copied,
        copies: item.copies,
        pinned: item.pinned,
        color: (item.kind == Kind::Color)
            .then(|| color_hex(&item.text))
            .flatten(),
        image: item.image,
    }
}

fn file_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max).collect();
    cut.push('…');
    cut
}
