//! The saved history: one encrypted file, written on a thread of its own.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::ClipItem;
use super::crypto::Cipher;
use crate::util::{LogErr, write_atomic};

#[derive(Serialize, Deserialize, Default)]
pub(super) struct Saved {
    pub(super) next_id: u64,
    pub(super) items: Vec<ClipItem>,
}

/// History as it stood when a save was asked for, waiting to be written.
pub(super) struct Snapshot {
    pub(super) path: PathBuf,
    pub(super) cipher: Arc<Cipher>,
    pub(super) saved: Saved,
}

impl Snapshot {
    fn write(&self) {
        let result = serde_json::to_vec(&self.saved)
            .map_err(|err| err.to_string())
            .and_then(|plain| self.cipher.seal(&plain))
            .and_then(|sealed| write_atomic(&self.path, &sealed).map_err(|err| err.to_string()));
        if let Err(err) = result {
            log::error!("couldn't save clipboard history: {err}");
        }
    }
}

#[derive(Default)]
struct Queue {
    /// The newest state not yet written.
    pending: Option<Snapshot>,
    writing: bool,
    /// The history is gone: what is waiting is written, then the thread ends.
    closed: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
}

/// Writes a history on one thread of its own, in the order saves were asked for, so an older
/// state never lands after a newer one. It writes as soon as asked, without waiting to batch,
/// so a save asked for just before quitting is on disk by the time the user gets there; quitting
/// mid-write leaves the previous file whole (`write_atomic`).
pub(super) struct Saver {
    shared: Arc<Shared>,
    /// False if the thread couldn't start; saves are then written by whoever asks.
    threaded: bool,
}

impl Saver {
    pub(super) fn new() -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            changed: Condvar::new(),
        });
        let writer = Arc::clone(&shared);
        let threaded = std::thread::Builder::new()
            .name("clipboard-save".into())
            .spawn(move || writer.run())
            .map_err(|err| log::error!("couldn't start saving clipboard history: {err}"))
            .is_ok();
        Self { shared, threaded }
    }

    /// Only the latest state needs writing, so a newer snapshot replaces an older one still
    /// waiting: a burst of copies costs one write, not one each.
    pub(super) fn queue(&self, snapshot: Snapshot) {
        if !self.threaded {
            snapshot.write();
            return;
        }
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.pending = Some(snapshot);
            self.shared.changed.notify_all();
        }
    }

    /// Waits, up to `limit`, until everything asked for so far is written.
    pub(super) fn flush(&self, limit: Duration) {
        if let Ok(queue) = self.shared.queue.lock() {
            let _ = self
                .shared
                .changed
                .wait_timeout_while(queue, limit, |queue| {
                    queue.pending.is_some() || queue.writing
                });
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.closed = true;
            self.shared.changed.notify_all();
        }
    }
}

impl Shared {
    fn run(&self) {
        loop {
            let snapshot = {
                let Ok(queue) = self.queue.lock() else {
                    return;
                };
                let Ok(mut queue) = self
                    .changed
                    .wait_while(queue, |queue| queue.pending.is_none() && !queue.closed)
                else {
                    return;
                };
                let Some(snapshot) = queue.pending.take() else {
                    return;
                };
                queue.writing = true;
                snapshot
            };
            snapshot.write();
            let Ok(mut queue) = self.queue.lock() else {
                return;
            };
            queue.writing = false;
            self.changed.notify_all();
        }
    }
}

pub(super) fn read_saved(dir: &Path, cipher: &Cipher) -> Option<Saved> {
    let sealed = fs::read(dir.join("history.bin")).ok()?;
    match cipher
        .open(&sealed)
        .and_then(|plain| serde_json::from_slice(&plain).map_err(|err| err.to_string()))
    {
        Ok(saved) => Some(saved),
        Err(err) => {
            // Set aside rather than overwritten by the next save, so a key that comes back
            // (a restored keychain) can still read it.
            let aside = dir.join("history.unreadable.bin");
            fs::rename(dir.join("history.bin"), &aside)
                .log_err("couldn't set the unreadable clipboard history aside");
            log::error!(
                "couldn't read clipboard history, starting over (kept it as {}): {err}",
                aside.display()
            );
            None
        }
    }
}
