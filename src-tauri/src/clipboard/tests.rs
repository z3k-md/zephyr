//! The history through its own interface, against a clipboard and a clock that live in memory.

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::crypto::Cipher;
use super::history::History;
use super::memory::{MemoryClipboard, ScriptedClock};
use super::{
    ClipSummary, ClipboardSettings, Content, Keychain, Kind, PasteKeys, PasteOutcome, color_hex,
};

const KEY: [u8; 32] = [3; 32];
/// When each test's clock starts, in seconds since the Unix epoch.
const START: i64 = 1_800_000_000;
const NOTES: (&str, &str) = ("Notes", "com.apple.Notes");

/// The keychain's stand-in: it hands out one fixed key, or refuses with a scripted reason.
#[derive(Default)]
struct Keys {
    refusal: Mutex<Option<String>>,
    asked: AtomicU32,
}

impl Keys {
    fn refuse(&self, why: &str) {
        *self.refusal.lock().unwrap() = Some(why.into());
    }

    fn allow(&self) {
        *self.refusal.lock().unwrap() = None;
    }

    fn asked(&self) -> u32 {
        self.asked.load(Ordering::SeqCst)
    }

    fn keychain(self: &Arc<Self>) -> Keychain {
        let keys = Arc::clone(self);
        Box::new(move || {
            keys.asked.fetch_add(1, Ordering::SeqCst);
            match keys.refusal.lock().unwrap().clone() {
                Some(why) => Err(why),
                None => Cipher::from_key(&KEY),
            }
        })
    }
}

/// A history over an in-memory clipboard, a stopped clock and a folder of its own.
struct Fixture {
    clipboard: Arc<MemoryClipboard>,
    clock: Arc<ScriptedClock>,
    keys: Arc<Keys>,
    history: Arc<History>,
    dir: PathBuf,
}

impl Fixture {
    /// History is on, unlocked and watching an empty clipboard.
    fn new() -> Self {
        Self::build(ClipboardSettings::default(), None)
    }

    fn with(settings: ClipboardSettings) -> Self {
        Self::build(settings, None)
    }

    /// The keychain refuses, giving `why`.
    fn locked(why: &str) -> Self {
        Self::build(ClipboardSettings::default(), Some(why))
    }

    fn build(settings: ClipboardSettings, refusal: Option<&str>) -> Self {
        let dir =
            std::env::temp_dir().join(format!("zephyr-clip-test-{}", getrandom::u64().unwrap()));
        let clipboard = MemoryClipboard::new();
        let clock = ScriptedClock::at(START as u64);
        let keys = Arc::new(Keys::default());
        if let Some(why) = refusal {
            keys.refuse(why);
        }
        let history = History::new(clipboard.clone(), clock.clone(), keys.keychain());
        history.open(dir.clone(), settings);
        history.start_watching();
        Self {
            clipboard,
            clock,
            keys,
            history,
            dir,
        }
    }

    /// A second history over the same folder, read with `keychain`, as after a restart.
    fn reopened_with(&self, keychain: Keychain) -> Arc<History> {
        self.history.flush(Duration::from_secs(10));
        let history = History::new(self.clipboard.clone(), self.clock.clone(), keychain);
        history.open(self.dir.clone(), ClipboardSettings::default());
        history.start_watching();
        history
    }

    fn reopened(&self) -> Arc<History> {
        self.reopened_with(self.keys.keychain())
    }

    /// Another app copies something and the watcher looks.
    fn copy_from(&self, (name, id): (&str, &str), content: Content) {
        self.clipboard.copy_from(name, id, content);
        self.history.poll();
    }

    /// Notes copies `text` and the watcher looks.
    fn copy(&self, text: &str) {
        self.copy_from(NOTES, text_of(text));
    }

    fn wait(&self, millis: u64) {
        self.clock.advance(Duration::from_millis(millis));
    }

    fn titles(&self) -> Vec<String> {
        titles(&self.history, "", "")
    }

    fn item(&self, title: &str) -> ClipSummary {
        item(&self.history, title)
    }

    fn holds(&self) -> Option<Content> {
        self.clipboard.holds()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.history.flush(Duration::from_secs(10));
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn titles(history: &History, query: &str, filter: &str) -> Vec<String> {
    history
        .list(query, filter, usize::MAX)
        .items
        .into_iter()
        .map(|item| item.title)
        .collect()
}

fn item(history: &History, title: &str) -> ClipSummary {
    history
        .list("", "", usize::MAX)
        .items
        .into_iter()
        .find(|item| item.title == title)
        .unwrap_or_else(|| panic!("nothing titled {title:?} in the history"))
}

fn text_of(text: &str) -> Content {
    Content::Text(text.into())
}

/// One paste sent as the whole shortcut while the clipboard held `text`.
fn shortcut(text: &str) -> (PasteKeys, Option<Content>) {
    (PasteKeys::Shortcut, Some(text_of(text)))
}

/// Enough of a PNG for its size to be read: the signature, then the header chunk.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(b"the pixels");
    png
}

fn image() -> Content {
    Content::Image {
        png: png(3, 2),
        width: 3,
        height: 2,
    }
}

// Recording

#[test]
fn a_copy_is_listed_with_the_app_it_came_from() {
    let f = Fixture::new();
    f.copy("hello world");
    let list = f.history.list("", "", 10);
    assert!(list.enabled);
    assert_eq!(list.problem, None);
    assert_eq!(list.items.len(), 1);
    let item = &list.items[0];
    assert_eq!(item.title, "hello world");
    assert_eq!(item.kind, Kind::Text);
    assert_eq!(item.source.as_deref(), Some("Notes"));
    assert_eq!(
        (item.copies, item.last_copied, item.pinned),
        (1, START, false)
    );
}

#[test]
fn a_panic_partway_through_a_copy_leaves_history_working() {
    let f = Fixture::new();
    f.copy("before");
    f.clipboard.crash_next_write();
    let history = Arc::clone(&f.history);
    let crashed = std::thread::spawn(move || history.copy_text("boom")).join();
    assert!(crashed.is_err());
    assert_eq!(f.history.list("", "all", 10).problem, None);
    f.copy("after");
    assert_eq!(f.titles(), ["after", "before"]);
    assert_eq!(f.history.copy_text("again"), Ok(()));
}

#[test]
fn links_and_colors_get_their_own_kinds() {
    let f = Fixture::new();
    for text in [
        "https://zephyr.dev/x",
        "#FF8800",
        "rgb(1, 2, 3)",
        "rgb(1,2,3)",
        "hello world",
    ] {
        f.copy(text);
    }
    assert_eq!(f.item("https://zephyr.dev/x").kind, Kind::Link);
    assert_eq!(f.item("#FF8800").kind, Kind::Color);
    assert_eq!(f.item("rgb(1, 2, 3)").kind, Kind::Text); // has spaces
    assert_eq!(f.item("rgb(1,2,3)").kind, Kind::Color);
    assert_eq!(f.item("hello world").kind, Kind::Text);
    assert_eq!(f.item("#FF8800").color.as_deref(), Some("#ff8800"));
    assert_eq!(f.item("hello world").color, None);
    assert_eq!(color_hex("#ABC").as_deref(), Some("#abc"));
    assert_eq!(color_hex("#ABCD"), None);
}

#[test]
fn copying_the_same_thing_again_moves_it_up_instead_of_duplicating() {
    let f = Fixture::new();
    f.copy("one");
    f.wait(100_000);
    f.copy("two");
    f.wait(100_000);
    f.copy("one");
    assert_eq!(f.titles(), ["one", "two"]);
    let one = f.history.detail(f.item("one").id).unwrap();
    assert_eq!(
        (one.copies, one.first_copied, one.last_copied),
        (2, START, START + 200)
    );
}

#[test]
fn old_unpinned_items_are_dropped_but_pins_stay() {
    let f = Fixture::with(ClipboardSettings {
        retention_days: 1,
        ..Default::default()
    });
    f.copy("old");
    f.copy("pinned");
    f.history.set_pinned(f.item("pinned").id, true).unwrap();
    f.wait(2 * 86_400_000);
    f.copy("new");
    assert_eq!(f.titles(), ["pinned", "new"]);
}

#[test]
fn a_shorter_retention_drops_old_items_as_soon_as_it_is_set() {
    let f = Fixture::new();
    f.copy("old");
    f.wait(2 * 86_400_000);
    f.copy("new");
    f.history.apply_settings(ClipboardSettings {
        retention_days: 1,
        ..Default::default()
    });
    assert_eq!(f.titles(), ["new"]);
}

#[test]
fn past_the_item_limit_the_oldest_unpinned_items_go() {
    let f = Fixture::new();
    f.copy("the first");
    f.copy("the pinned");
    f.history.set_pinned(f.item("the pinned").id, true).unwrap();
    for n in 0..2000 {
        f.wait(1000);
        f.copy(&format!("note {n}"));
    }
    let titles = f.titles();
    // The pin is kept on top of the 2000 newest others.
    assert_eq!(titles.len(), 2001);
    assert_eq!(titles[0], "the pinned");
    assert_eq!(titles[1], "note 1999");
    assert_eq!(titles[2000], "note 0");
}

#[test]
fn copies_from_ignored_apps_are_not_recorded() {
    let f = Fixture::new();
    f.copy_from(
        ("1Password", "com.1password.1password"),
        text_of("by its name"),
    );
    // Windows sources are (exe stem, exe name).
    f.copy_from(("KeePass", "KeePass.exe"), text_of("by its exe"));
    f.copy("kept");
    assert_eq!(f.titles(), ["kept"]);

    f.history.apply_settings(ClipboardSettings {
        ignored_apps: vec!["Notepad.exe".into(), "com.apple.notes".into()],
        ..Default::default()
    });
    f.copy_from(("notepad", "notepad.exe"), text_of("by its exe, any case"));
    f.copy("by its id");
    f.copy_from(
        ("1Password", "com.1password.1password"),
        text_of("no longer ignored"),
    );
    assert_eq!(f.titles(), ["no longer ignored", "kept"]);
}

#[test]
fn private_blank_and_oversized_copies_are_not_recorded() {
    let f = Fixture::new();
    f.clipboard
        .copy_concealed(NOTES.0, NOTES.1, text_of("hunter2"));
    f.history.poll();
    f.copy("   ");
    f.copy(&"x".repeat((1 << 20) + 1));
    f.copy_from(NOTES, Content::Files(Vec::new()));
    assert!(f.titles().is_empty());
}

#[test]
fn history_that_is_off_records_nothing_until_it_is_turned_on() {
    let f = Fixture::with(ClipboardSettings {
        enabled: false,
        ..Default::default()
    });
    // Off, so the keychain is left alone.
    assert_eq!(f.keys.asked(), 0);
    f.copy("while off");
    let list = f.history.list("", "", 10);
    assert!(!list.enabled);
    assert!(list.items.is_empty());

    f.history.apply_settings(ClipboardSettings::default());
    assert_eq!(f.keys.asked(), 1);
    f.copy("while on");
    assert_eq!(f.titles(), ["while on"]);
    assert!(f.history.list("", "", 10).enabled);
}

#[test]
fn a_copy_can_be_recorded_before_the_watcher_next_looks() {
    let f = Fixture::new();
    f.clipboard
        .copy_from(NOTES.0, NOTES.1, text_of("just copied"));
    assert!(f.history.recent(10).is_empty());
    f.history.refresh_now();
    assert_eq!(f.history.recent(10)[0].title, "just copied");
    // The watcher's own look then finds nothing new.
    f.history.poll();
    assert_eq!(f.item("just copied").copies, 1);
}

// Saving

#[test]
fn history_is_saved_encrypted_and_read_back() {
    let f = Fixture::new();
    f.copy("secret note");
    f.history.flush(Duration::from_secs(10));
    let raw = fs::read(f.dir.join("history.bin")).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("secret note"));
    assert_eq!(titles(&f.reopened(), "", ""), ["secret note"]);
}

#[test]
fn the_saved_file_keeps_its_shape() {
    let f = Fixture::new();
    f.copy("#FF8800");
    f.history.flush(Duration::from_secs(10));
    let sealed = fs::read(f.dir.join("history.bin")).unwrap();
    let plain = Cipher::from_key(&KEY).unwrap().open(&sealed).unwrap();
    let mut saved: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    let hash = saved["items"][0]["hash"].take();
    assert_eq!(hash.as_str().map(str::len), Some(64));
    assert_eq!(
        saved,
        serde_json::json!({
            "next_id": 2,
            "items": [{
                "id": 1,
                "kind": "color",
                "text": "#FF8800",
                "files": [],
                "image": null,
                "ocr": null,
                "source": "Notes",
                "firstCopied": START,
                "lastCopied": START,
                "copies": 1,
                "pinned": false,
                "hash": null,
            }],
        })
    );
}

#[test]
fn rapid_copies_end_with_the_latest_state_saved() {
    let f = Fixture::new();
    for n in 0..50 {
        f.copy(&format!("note {n}"));
    }
    let again = f.reopened();
    assert_eq!(again.list("", "", 100).items.len(), 50);
    // Ids carry on from where the saved history stopped.
    f.clipboard.copy_from(NOTES.0, NOTES.1, text_of("one more"));
    again.poll();
    assert_eq!(item(&again, "one more").id, 51);
    again.flush(Duration::from_secs(10));
}

#[test]
fn a_history_the_key_cannot_read_is_set_aside_not_overwritten() {
    let f = Fixture::new();
    f.copy("under the old key");
    // A different key, as after the keychain was reset.
    let again = f.reopened_with(Box::new(|| Cipher::from_key(&[9; 32])));
    assert!(again.list("", "", 10).items.is_empty());
    assert!(f.dir.join("history.unreadable.bin").exists());
    assert!(!f.dir.join("history.bin").exists());
}

// A locked history

#[test]
fn a_locked_history_records_nothing_and_says_why() {
    let f = Fixture::locked("The keychain said no");
    f.copy("not kept");
    let list = f.history.list("", "", 10);
    assert!(list.items.is_empty());
    assert!(list.enabled);
    assert_eq!(list.problem.as_deref(), Some("The keychain said no"));
    assert!(f.history.recent(10).is_empty());

    // Copying from Zephyr still reaches the clipboard; it just isn't kept.
    f.history.copy_text("still copied").unwrap();
    assert_eq!(f.holds(), Some(text_of("still copied")));
    assert!(f.titles().is_empty());
    f.history.flush(Duration::from_secs(10));
    assert!(!f.dir.join("history.bin").exists());
}

#[test]
fn a_keychain_that_could_not_ask_is_tried_again_every_75_looks() {
    let f = Fixture::locked("Couldn't read the clipboard key: In dark wake, no UI possible");
    assert_eq!(f.keys.asked(), 1);
    f.keys.allow();
    for _ in 0..74 {
        f.history.poll();
    }
    assert_eq!(f.keys.asked(), 1);
    f.history.poll();
    assert_eq!(f.keys.asked(), 2);
    assert_eq!(f.history.list("", "", 10).problem, None);
    f.copy("kept now");
    assert_eq!(f.titles(), ["kept now"]);

    // Unlocked: the keychain is left alone from here on.
    for _ in 0..150 {
        f.history.poll();
    }
    assert_eq!(f.keys.asked(), 2);
}

#[test]
fn a_keychain_the_user_declined_is_not_asked_again() {
    let f = Fixture::locked("The user said no");
    f.keys.allow();
    for _ in 0..150 {
        f.history.poll();
        f.history.refresh_now();
    }
    assert_eq!(f.keys.asked(), 1);
    assert!(f.history.list("", "", 10).problem.is_some());
}

// Searching and listing

#[test]
fn search_matches_text_recognized_text_and_the_source() {
    let f = Fixture::new();
    f.copy("alpha beta");
    f.clipboard.recognize("invoice total");
    f.copy_from(("Preview", "com.apple.Preview"), image());
    // Recognition fills in after the image is listed.
    assert_eq!(f.titles(), ["Image (3×2)", "alpha beta"]);
    assert!(titles(&f.history, "invoice", "").is_empty());
    f.wait(0);
    assert_eq!(titles(&f.history, "invoice", ""), ["Image (3×2)"]);
    assert_eq!(
        f.history.detail(f.item("Image (3×2)").id).unwrap().ocr,
        Some("invoice total".into())
    );
    // Every word has to match, in any case and any order.
    assert_eq!(titles(&f.history, "BETA alpha", ""), ["alpha beta"]);
    assert!(titles(&f.history, "alpha gamma", "").is_empty());
    assert_eq!(titles(&f.history, "preview", ""), ["Image (3×2)"]);
}

#[test]
fn images_are_not_read_for_text_when_that_is_turned_off() {
    let f = Fixture::with(ClipboardSettings {
        recognize_text: false,
        ..Default::default()
    });
    f.clipboard.recognize("invoice total");
    f.copy_from(NOTES, image());
    f.wait(1000);
    assert_eq!(f.titles(), ["Image (3×2)"]);
    assert!(titles(&f.history, "invoice", "").is_empty());
}

#[test]
fn the_list_puts_pins_first_then_the_newest_and_filters_by_kind() {
    let f = Fixture::new();
    f.copy("old text");
    f.wait(10_000);
    f.copy("https://a.example");
    f.wait(10_000);
    f.copy("#abcdef");
    f.wait(10_000);
    f.copy_from(
        NOTES,
        Content::Files(vec![r"C:\docs\a.txt".into(), "/tmp/b.png".into()]),
    );
    f.wait(10_000);
    f.copy_from(NOTES, image());
    f.wait(10_000);
    // Copied in the same second: the later one comes first.
    f.copy("tie one");
    f.copy("tie two");
    f.history.set_pinned(f.item("old text").id, true).unwrap();

    assert_eq!(
        f.titles(),
        [
            "old text",
            "tie two",
            "tie one",
            "Image (3×2)",
            "a.txt, b.png",
            "#abcdef",
            "https://a.example",
        ]
    );
    let only = |filter: &str| titles(&f.history, "", filter);
    assert_eq!(only("pinned"), ["old text"]);
    assert_eq!(only("text"), ["old text", "tie two", "tie one"]);
    assert_eq!(only("link"), ["https://a.example"]);
    assert_eq!(only("color"), ["#abcdef"]);
    assert_eq!(only("image"), ["Image (3×2)"]);
    assert_eq!(only("files"), ["a.txt, b.png"]);
    assert_eq!(only("anything else").len(), 7);
    // A filter and a search narrow together, and the limit cuts from the top.
    assert_eq!(titles(&f.history, "tie", "text"), ["tie two", "tie one"]);
    assert!(titles(&f.history, "tie", "link").is_empty());
    let top: Vec<String> = f
        .history
        .list("", "", 2)
        .items
        .into_iter()
        .map(|item| item.title)
        .collect();
    assert_eq!(top, ["old text", "tie two"]);
}

#[test]
fn recent_lists_unpinned_newest_first() {
    let f = Fixture::new();
    f.copy("old");
    f.wait(10_000);
    f.copy("mid");
    f.copy("tie");
    f.wait(10_000);
    f.copy("new");
    f.wait(10_000);
    // The pin is the newest copy and must still be left out. `tie` and `mid` share a
    // time, so the later one comes first.
    f.copy("pin");
    f.history.set_pinned(f.item("pin").id, true).unwrap();
    let recent = |limit| -> Vec<String> {
        f.history
            .recent(limit)
            .into_iter()
            .map(|item| item.title)
            .collect()
    };
    assert_eq!(recent(10), ["new", "tie", "mid", "old"]);
    assert_eq!(recent(1), ["new"]);

    f.history.apply_settings(ClipboardSettings {
        enabled: false,
        ..Default::default()
    });
    assert!(recent(10).is_empty());
}

// Pins, deleting and clearing

#[test]
fn clearing_keeps_pins_unless_asked_to_take_them_too() {
    let f = Fixture::new();
    f.copy("a");
    f.copy("b");
    f.copy("c");
    f.history.set_pinned(f.item("b").id, true).unwrap();
    let stats = f.history.stats();
    assert_eq!((stats["total"], stats["pinned"]), (3, 1));

    assert_eq!(f.history.clear(false), Ok(2));
    assert_eq!(f.titles(), ["b"]);
    assert_eq!(f.history.clear(true), Ok(1));
    assert!(f.titles().is_empty());
    assert!(f.reopened().list("", "", 10).items.is_empty());
}

#[test]
fn a_deleted_item_is_gone_along_with_its_image() {
    let f = Fixture::new();
    f.copy("stays");
    f.copy_from(NOTES, image());
    let id = f.item("Image (3×2)").id;
    let file = f.dir.join("images").join(format!("{id}.bin"));
    assert!(file.exists());

    f.history.delete(id).unwrap();
    assert_eq!(f.titles(), ["stays"]);
    assert!(!file.exists());
    let gone = Err("That item is no longer in your history".to_string());
    assert_eq!(f.history.detail(id).map(|detail| detail.id), gone);
    assert_eq!(f.history.set_pinned(id, true), gone.clone().map(drop));
    assert_eq!(f.history.copy(id, false), gone.map(drop));
    assert_eq!(titles(&f.reopened(), "", ""), ["stays"]);
}

// Images and files

#[test]
fn a_copied_image_is_kept_encrypted_and_comes_back_whole() {
    let f = Fixture::new();
    f.copy_from(NOTES, image());
    let id = f.item("Image (3×2)").id;
    let sealed = fs::read(f.dir.join("images").join(format!("{id}.bin"))).unwrap();
    assert!(!sealed.windows(10).any(|bytes| bytes == b"the pixels"));

    let detail = f.history.detail(id).unwrap();
    let info = detail.image.unwrap();
    assert_eq!(
        (info.width, info.height, info.bytes),
        (3, 2, png(3, 2).len() as u64)
    );
    let url = detail.image_url.unwrap();
    assert!(url.starts_with("data:image/png;base64,iVBORw0KGgo"));

    f.copy("something else");
    f.history.copy(id, false).unwrap();
    assert_eq!(f.holds(), Some(image()));
}

#[test]
fn a_files_item_copies_as_files_or_as_its_paths_when_plain() {
    let f = Fixture::new();
    let files = vec![r"C:\docs\a.txt".to_string(), "/tmp/b.png".to_string()];
    f.copy_from(NOTES, Content::Files(files.clone()));
    let id = f.item("a.txt, b.png").id;
    f.history.copy(id, false).unwrap();
    assert_eq!(f.holds(), Some(Content::Files(files)));
    f.history.copy(id, true).unwrap();
    assert_eq!(f.holds(), Some(text_of("C:\\docs\\a.txt\n/tmp/b.png")));
}

#[test]
fn items_drag_out_as_files() {
    let f = Fixture::new();
    let out = f.dir.join("drag");
    let files = vec![r"C:\docs\a.txt".to_string()];
    f.copy_from(NOTES, Content::Files(files.clone()));
    f.copy("some text");
    f.copy_from(NOTES, image());

    // A files item is its own paths; nothing is written for it.
    let dragged = f.history.drag_files(f.item("a.txt").id, &out);
    assert_eq!(dragged, Ok(files));
    assert!(!out.exists());

    let id = f.item("some text").id;
    let dragged = f.history.drag_files(id, &out).unwrap();
    assert_eq!(
        dragged,
        [out.join(format!("Clipboard text {id}.txt"))
            .to_string_lossy()
            .into_owned()]
    );
    assert_eq!(fs::read_to_string(&dragged[0]).unwrap(), "some text");

    let id = f.item("Image (3×2)").id;
    let dragged = f.history.drag_files(id, &out).unwrap();
    assert!(dragged[0].ends_with(&format!("Clipboard image {id}.png")));
    assert_eq!(fs::read(&dragged[0]).unwrap(), png(3, 2));
}

#[test]
fn a_snapshot_png_goes_on_the_clipboard_and_is_recorded_like_any_copy() {
    let f = Fixture::new();
    f.history.copy_png(png(640, 480)).unwrap();
    assert_eq!(
        f.holds(),
        Some(Content::Image {
            png: png(640, 480),
            width: 640,
            height: 480
        })
    );
    f.history.poll();
    assert_eq!(f.titles(), ["Image (640×480)"]);
    assert_eq!(
        f.history.copy_png(b"not one".to_vec()),
        Err("That isn't a PNG".into())
    );
}

// Copying from Zephyr

#[test]
fn copying_an_item_back_is_not_recorded_as_a_new_copy() {
    let f = Fixture::new();
    f.copy("one");
    f.wait(10_000);
    f.copy("two");
    f.wait(10_000);
    f.history.copy(f.item("one").id, false).unwrap();
    assert_eq!(f.holds(), Some(text_of("one")));
    f.history.poll();
    // Moved to the top, and still copied only once.
    assert_eq!(f.titles(), ["one", "two"]);
    let one = f.item("one");
    assert_eq!((one.copies, one.last_copied), (1, START + 20));

    // What another app copies next is recorded as usual.
    f.copy("three");
    assert_eq!(f.titles(), ["three", "one", "two"]);
}

#[test]
fn a_copy_another_app_makes_right_after_ours_is_still_recorded() {
    let f = Fixture::new();
    f.copy("one");
    f.history.copy(f.item("one").id, false).unwrap();
    f.copy("theirs");
    assert_eq!(f.titles(), ["theirs", "one"]);
}

#[test]
fn text_copied_from_zephyr_is_recorded_once_as_zephyrs() {
    let f = Fixture::new();
    f.history.copy_text("from the picker").unwrap();
    assert_eq!(f.holds(), Some(text_of("from the picker")));
    f.history.poll();
    let item = f.item("from the picker");
    assert_eq!((item.source.as_deref(), item.copies), (Some("Zephyr"), 1));
}

#[test]
fn text_copied_from_zephyr_is_not_recorded_when_zephyr_is_ignored() {
    let f = Fixture::with(ClipboardSettings {
        ignored_apps: vec!["zephyr".into()],
        ..Default::default()
    });
    f.history.copy_text("from the picker").unwrap();
    assert_eq!(f.holds(), Some(text_of("from the picker")));
    f.history.poll();
    assert!(f.titles().is_empty());
}

#[test]
fn blank_text_is_not_copied_but_a_line_break_is() {
    let f = Fixture::new();
    let nothing = Err("Nothing to copy".to_string());
    assert_eq!(f.history.copy_text("   "), nothing);
    assert_eq!(f.history.copy_text(&"x".repeat((1 << 20) + 1)), nothing);
    assert_eq!(f.holds(), None);
    // Dictating "new line" pastes one.
    f.history.copy_text("\n").unwrap();
    assert_eq!(f.holds(), Some(text_of("\n")));
    assert!(f.titles().is_empty());
}

// Pasting

#[test]
fn a_paste_from_the_bar_hides_it_then_sends_the_key_120_ms_later() {
    let f = Fixture::new();
    f.copy("one");
    f.copy("two");
    let hidden = Cell::new(false);
    let outcome = f
        .history
        .paste(f.item("one").id, false, || hidden.set(true));
    assert_eq!(outcome, Ok(PasteOutcome::Pasted));
    assert!(hidden.get());
    assert_eq!(f.holds(), Some(text_of("one")));
    f.wait(119);
    assert!(f.clipboard.pasted().is_empty());
    f.wait(1);
    assert_eq!(f.clipboard.pasted(), [shortcut("one")]);

    // Nothing is put back afterwards, and the paste isn't a new copy.
    f.wait(5000);
    f.history.poll();
    assert_eq!(f.holds(), Some(text_of("one")));
    assert_eq!(f.clock.waiting(), 0);
    assert_eq!(f.item("one").copies, 1);
}

#[test]
fn text_pasted_from_the_bar_is_recorded_and_sent_120_ms_later() {
    let f = Fixture::new();
    let hidden = Cell::new(false);
    let outcome = f.history.paste_text("🙂", || hidden.set(true));
    assert_eq!(outcome, Ok(PasteOutcome::Pasted));
    assert!(hidden.get());
    f.wait(119);
    assert!(f.clipboard.pasted().is_empty());
    f.wait(1);
    assert_eq!(f.clipboard.pasted(), [shortcut("🙂")]);
    f.wait(5000);
    f.history.poll();
    assert_eq!(f.holds(), Some(text_of("🙂")));
    let item = f.item("🙂");
    assert_eq!((item.source.as_deref(), item.copies), (Some("Zephyr"), 1));
}

#[test]
fn without_permission_a_paste_only_copies_and_asks_for_it_once() {
    let f = Fixture::new();
    f.copy("one");
    f.clipboard.deny_paste();
    assert!(!f.history.can_paste());
    let hidden = Cell::new(false);

    let outcome = f
        .history
        .paste(f.item("one").id, false, || hidden.set(true));
    assert_eq!(outcome, Ok(PasteOutcome::NeedsPermission));
    assert_eq!(f.clipboard.prompts(), 1);
    assert_eq!(f.holds(), Some(text_of("one")));

    let outcome = f.history.paste_text("two", || hidden.set(true));
    assert_eq!(outcome, Ok(PasteOutcome::NeedsPermission));
    assert_eq!(f.clipboard.prompts(), 2);
    assert_eq!(f.holds(), Some(text_of("two")));

    // The bar stays up to say so, and no key is ever sent.
    f.wait(5000);
    assert!(!hidden.get());
    assert!(f.clipboard.pasted().is_empty());

    assert!(!f.history.request_paste_permission());
    assert_eq!(f.clipboard.prompts(), 3);
}

#[test]
fn a_paste_that_cannot_be_copied_leaves_the_bar_up_and_sends_nothing() {
    let f = Fixture::new();
    f.copy("on the clipboard");
    f.copy_from(NOTES, image());
    f.copy("on the clipboard");
    let hidden = Cell::new(false);

    let missing = f.history.paste(999, false, || hidden.set(true));
    assert_eq!(
        missing,
        Err("That item is no longer in your history".into())
    );
    // The in-memory clipboard takes no image as plain text, so this write fails.
    let unwritable = f
        .history
        .paste(f.item("Image (3×2)").id, true, || hidden.set(true));
    assert!(unwritable.is_err());
    let blank = f.history.paste_text(" ", || hidden.set(true));
    assert_eq!(blank, Err("Nothing to copy".into()));

    f.wait(5000);
    assert!(!hidden.get());
    assert!(f.clipboard.pasted().is_empty());
    assert_eq!(f.holds(), Some(text_of("on the clipboard")));
}

// The cycler

#[test]
fn a_paste_from_the_cycler_sends_v_alone_before_it_returns() {
    let f = Fixture::new();
    f.copy("one");
    f.wait(10_000);
    f.copy("two");
    f.wait(10_000);
    let outcome = f.history.paste_with_ctrl_held(f.item("one").id);
    assert_eq!(outcome, Ok(PasteOutcome::Pasted));
    // Ctrl is still down, so there is no wait: the key is out already.
    assert_eq!(
        f.clipboard.pasted(),
        [(PasteKeys::VAlone, Some(text_of("one")))]
    );
    assert_eq!(f.clock.waiting(), 0);

    // Nothing is put back, and the paste isn't a new copy.
    f.wait(5000);
    f.history.poll();
    assert_eq!(f.holds(), Some(text_of("one")));
    assert_eq!(f.titles(), ["one", "two"]);
    assert_eq!(f.item("one").copies, 1);
}

#[test]
fn a_cycler_paste_of_an_item_that_is_gone_sends_nothing() {
    let f = Fixture::new();
    f.copy("one");
    let outcome = f.history.paste_with_ctrl_held(999);
    assert_eq!(
        outcome,
        Err("That item is no longer in your history".into())
    );
    assert!(f.clipboard.pasted().is_empty());
    assert_eq!(f.holds(), Some(text_of("one")));
}

// Dictation

#[test]
fn a_dictation_paste_puts_back_what_the_clipboard_held() {
    let f = Fixture::new();
    f.copy("copied earlier");
    f.wait(10_000);
    let outcome = f.history.paste_dictation("hello there");
    assert_eq!(outcome, Ok(PasteOutcome::Pasted));
    assert_eq!(f.holds(), Some(text_of("hello there")));
    f.wait(29);
    assert!(f.clipboard.pasted().is_empty());
    f.wait(1);
    assert_eq!(f.clipboard.pasted(), [shortcut("hello there")]);
    f.history.poll();
    f.wait(499);
    assert_eq!(f.holds(), Some(text_of("hello there")));
    f.wait(1);
    assert_eq!(f.holds(), Some(text_of("copied earlier")));
    f.history.poll();

    // The dictation is in history once; putting the old contents back isn't a new copy.
    assert_eq!(f.titles(), ["hello there", "copied earlier"]);
    assert_eq!(f.item("hello there").copies, 1);
    let earlier = f.item("copied earlier");
    assert_eq!((earlier.copies, earlier.last_copied), (1, START));
}

#[test]
fn putting_the_clipboard_back_is_not_recorded_even_if_the_watcher_was_slow() {
    let f = Fixture::new();
    f.copy("copied earlier");
    f.history.paste_dictation("hello there").unwrap();
    // No look between the dictation's write and the restore.
    f.wait(530);
    f.history.poll();
    assert_eq!(f.holds(), Some(text_of("copied earlier")));
    assert_eq!(f.item("copied earlier").copies, 1);
    assert_eq!(f.item("hello there").copies, 1);
}

#[test]
fn a_copy_made_after_a_dictation_paste_is_not_overwritten() {
    let f = Fixture::new();
    f.copy("copied earlier");
    f.history.paste_dictation("hello there").unwrap();
    f.wait(30);
    f.copy("copied meanwhile");
    f.wait(5000);
    assert_eq!(f.holds(), Some(text_of("copied meanwhile")));
    assert_eq!(f.clipboard.pasted(), [shortcut("hello there")]);
    assert_eq!(
        f.titles(),
        ["copied meanwhile", "hello there", "copied earlier"]
    );
}

#[test]
fn a_dictation_paste_with_nothing_to_put_back_leaves_the_dictation() {
    let f = Fixture::new();
    f.history.paste_dictation("hello there").unwrap();
    f.wait(5000);
    assert_eq!(f.clipboard.pasted(), [shortcut("hello there")]);
    assert_eq!(f.holds(), Some(text_of("hello there")));
}

#[test]
fn a_dictation_paste_without_permission_leaves_the_text_on_the_clipboard() {
    let f = Fixture::new();
    f.copy("copied earlier");
    f.clipboard.deny_paste();
    let outcome = f.history.paste_dictation("hello there");
    assert_eq!(outcome, Ok(PasteOutcome::NeedsPermission));
    assert_eq!(f.clipboard.prompts(), 1);
    f.wait(5000);
    assert!(f.clipboard.pasted().is_empty());
    assert_eq!(f.holds(), Some(text_of("hello there")));
}

#[test]
fn a_dictation_whose_paste_key_fails_puts_nothing_back() {
    let f = Fixture::new();
    f.copy("copied earlier");
    f.clipboard.block_keys();
    let outcome = f.history.paste_dictation("hello there");
    assert_eq!(outcome, Ok(PasteOutcome::Pasted));
    f.wait(5000);
    // Still there to paste by hand.
    assert_eq!(f.holds(), Some(text_of("hello there")));
}

// Settings

#[test]
fn an_old_settings_file_keeps_cycling_on() {
    let settings: ClipboardSettings = serde_json::from_str(
        r#"{"enabled":true,"shortcut":"alt+shift+v","retentionDays":90,"ignoredApps":[],"recognizeText":true}"#,
    )
    .unwrap();
    assert!(settings.cycle_keys);
    assert!(ClipboardSettings::default().cycle_keys);
}
