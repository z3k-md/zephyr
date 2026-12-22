//! A clipboard and a clock that live in memory, for tests. What other apps copy is scripted,
//! what the history writes and the paste keys it sends are kept to look at, and time only
//! passes when a test moves it.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use super::{Capture, Clock, Content, PasteKeys, Platform};

#[derive(Default)]
struct Board {
    count: i64,
    content: Option<Content>,
    /// The app the next read is put down to: (name, bundle or process id).
    source: Option<(String, String)>,
    /// Marked private, the way a password manager marks what it copies.
    concealed: bool,
    paste_denied: bool,
    keys_blocked: bool,
    /// The next write panics, as a platform call that blows up partway.
    crash_next_write: bool,
    prompts: u32,
    /// The keys of each paste sent, with what the clipboard held at the time.
    pasted: Vec<(PasteKeys, Option<Content>)>,
    /// The text found in any image.
    recognized: Option<String>,
}

/// A clipboard with no OS behind it.
#[derive(Default)]
pub struct MemoryClipboard {
    board: Mutex<Board>,
}

impl MemoryClipboard {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn board(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap()
    }

    /// Another app copies something.
    pub fn copy_from(&self, name: &str, id: &str, content: Content) {
        let mut board = self.board();
        board.count += 1;
        board.content = Some(content);
        board.source = Some((name.into(), id.into()));
        board.concealed = false;
    }

    /// Another app copies something it marks private.
    pub fn copy_concealed(&self, name: &str, id: &str, content: Content) {
        self.copy_from(name, id, content);
        self.board().concealed = true;
    }

    /// What the clipboard holds now.
    pub fn holds(&self) -> Option<Content> {
        self.board().content.clone()
    }

    /// The keys of each paste sent, in order, with what the clipboard held at the time.
    pub fn pasted(&self) -> Vec<(PasteKeys, Option<Content>)> {
        self.board().pasted.clone()
    }

    /// Takes away the permission to send keystrokes.
    pub fn deny_paste(&self) {
        self.board().paste_denied = true;
    }

    /// How many times the permission dialog was asked for.
    pub fn prompts(&self) -> u32 {
        self.board().prompts
    }

    /// Makes the paste key fail, as when the OS blocks injected input.
    pub fn block_keys(&self) {
        self.board().keys_blocked = true;
    }

    /// Makes the next write panic.
    pub fn crash_next_write(&self) {
        self.board().crash_next_write = true;
    }

    /// Sets the text recognition finds in any image.
    pub fn recognize(&self, text: &str) {
        self.board().recognized = Some(text.into());
    }
}

impl Platform for MemoryClipboard {
    fn change_count(&self) -> i64 {
        self.board().count
    }

    fn read(&self) -> Option<Capture> {
        let board = self.board();
        if board.concealed {
            return None;
        }
        Some(Capture {
            content: board.content.clone()?,
            source: board.source.clone(),
        })
    }

    fn write(&self, content: &Content, plain: bool) -> Result<(), String> {
        // Taken before panicking, so the board's own lock isn't poisoned with it.
        let crash = std::mem::take(&mut self.board().crash_next_write);
        assert!(!crash, "the clipboard blew up");
        let content = match content {
            Content::Image { .. } if plain => {
                return Err("Images can't be pasted as plain text".into());
            }
            Content::Files(files) if plain => Content::Text(files.join("\n")),
            other => other.clone(),
        };
        let mut board = self.board();
        board.count += 1;
        board.content = Some(content);
        board.concealed = false;
        Ok(())
    }

    fn can_paste(&self, prompt: bool) -> bool {
        let mut board = self.board();
        if prompt {
            board.prompts += 1;
        }
        !board.paste_denied
    }

    fn send_paste(&self, keys: PasteKeys) -> Result<(), String> {
        let mut board = self.board();
        if board.keys_blocked {
            return Err("The paste keystroke was blocked".into());
        }
        let content = board.content.clone();
        board.pasted.push((keys, content));
        Ok(())
    }

    fn recognize_text(&self, _png: &[u8]) -> Option<String> {
        self.board().recognized.clone()
    }
}

struct Later {
    due_ms: u64,
    work: Box<dyn FnOnce() + Send>,
}

#[derive(Default)]
struct Script {
    now_ms: u64,
    /// Work not yet due, in the order it was asked for.
    waiting: Vec<Later>,
}

/// A clock that stands still until a test moves it. Delayed work runs on the test's own
/// thread, when the time it was put off to arrives.
#[derive(Default)]
pub struct ScriptedClock {
    script: Mutex<Script>,
}

impl ScriptedClock {
    /// A clock stopped at `secs` seconds since the Unix epoch.
    pub fn at(secs: u64) -> Arc<Self> {
        let clock = Self::default();
        clock.script.lock().unwrap().now_ms = secs * 1000;
        Arc::new(clock)
    }

    /// Moves time on by `by`, running whatever comes due on the way, earliest first. Work
    /// that puts off more work has that run too, if it falls inside the same stretch.
    pub fn advance(&self, by: Duration) {
        let until = self.script.lock().unwrap().now_ms + by.as_millis() as u64;
        loop {
            let next = {
                let mut script = self.script.lock().unwrap();
                let due = script
                    .waiting
                    .iter()
                    .enumerate()
                    .filter(|(_, later)| later.due_ms <= until)
                    .min_by_key(|(_, later)| later.due_ms)
                    .map(|(at, _)| at);
                let Some(at) = due else {
                    script.now_ms = until;
                    return;
                };
                let later = script.waiting.remove(at);
                script.now_ms = later.due_ms;
                later
            };
            (next.work)();
        }
    }

    /// How much work is still waiting for its time.
    pub fn waiting(&self) -> usize {
        self.script.lock().unwrap().waiting.len()
    }
}

impl Clock for ScriptedClock {
    fn now(&self) -> i64 {
        (self.script.lock().unwrap().now_ms / 1000) as i64
    }

    fn after(&self, delay: Duration, work: Box<dyn FnOnce() + Send>) {
        let mut script = self.script.lock().unwrap();
        let due_ms = script.now_ms + delay.as_millis() as u64;
        script.waiting.push(Later { due_ms, work });
    }
}
