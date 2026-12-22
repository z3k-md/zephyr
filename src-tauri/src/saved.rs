//! Telling the windows what is saved. Every window holds a snapshot of the settings and
//! replaces it with whatever a `state-changed` event carries, so the events have to reach it
//! in the order the settings were written.
//!
//! A write and the event after it are two steps, and two writers can take the second in the
//! opposite order to the first. So an event never carries a writer's own copy: [`announce`]
//! sends the settings as they are saved at that moment, one caller at a time. What it sends
//! is never older than what it sent before, and the last thing sent is the last thing written.
//! Anything that writes settings a window shows tells the windows through here, or through
//! [`record`].

use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Emitter, Manager};

use crate::state::{AppState, Persisted};

/// Held from reading the saved settings until they have been sent.
static SENDING: Mutex<()> = Mutex::new(());

/// Sends every window the settings as they are saved now, and answers with them. For after a
/// write. What comes back is what the windows were sent: the caller's own write, or a later
/// one. A command answers its page with it, so the page never takes an older copy from the
/// reply than it got from the event.
pub fn announce(app: &AppHandle) -> Result<Persisted, String> {
    in_order(&SENDING, &app.state::<AppState>(), |latest| {
        let _ = app.emit("state-changed", latest);
    })
}

/// Saves a change and tells the windows, as for a note of something that already happened (a
/// launch, an open, a search). A failed write is only logged: what the user asked for has been
/// done. False when it wasn't saved, in which case the change was not kept.
pub fn record(app: &AppHandle, what: &str, change: impl FnOnce(&mut Persisted)) -> bool {
    let saved = app.state::<AppState>().update(|settings| {
        change(settings);
        Ok(())
    });
    match saved {
        Ok(_) => {
            let _ = announce(app);
            true
        }
        Err(err) => {
            log::error!("couldn't record {what}: {err}");
            false
        }
    }
}

/// Reads what is saved and sends it, with nothing else sending in between.
fn in_order(
    sending: &Mutex<()>,
    store: &AppState,
    send: impl FnOnce(&Persisted),
) -> Result<Persisted, String> {
    // It guards no data, so a panic in another send leaves nothing to distrust.
    let _sending = sending.lock().unwrap_or_else(PoisonError::into_inner);
    let latest = store.snapshot()?;
    send(&latest);
    Ok(Persisted::clone(&latest))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A settings file in a temp folder of its own, gone when the test ends.
    struct Saved {
        dir: PathBuf,
        store: AppState,
    }

    impl Saved {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("zephyr-saved-{name}-{}", std::process::id()));
            let store = AppState::load(dir.join("state.json"));
            Self { dir, store }
        }

        /// One more save; `resume_seconds` counts them.
        fn write(&self) -> Persisted {
            self.store
                .update(|settings| {
                    settings.resume_seconds += 1;
                    Ok(())
                })
                .unwrap()
        }
    }

    impl Drop for Saved {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn saves_announced_in_the_wrong_order_still_end_on_the_newest() {
        let saved = Saved::new("reversed");
        let sending = Mutex::new(());
        let sent = Mutex::new(Vec::new());
        let send = |latest: &Persisted| sent.lock().unwrap().push(latest.resume_seconds);

        let first = saved.write();
        let second = saved.write();
        assert!(first.resume_seconds < second.resume_seconds);
        // The second writer gets to announce before the first.
        let second_told = in_order(&sending, &saved.store, send).unwrap();
        let first_told = in_order(&sending, &saved.store, send).unwrap();

        let newest = second.resume_seconds;
        assert_eq!(*sent.lock().unwrap(), [newest, newest]);
        // Each writer answers its page with what the windows were sent, not its older copy.
        assert_eq!(second_told.resume_seconds, newest);
        assert_eq!(first_told.resume_seconds, newest);
    }

    #[test]
    fn racing_writers_never_send_older_settings_after_newer() {
        const WRITERS: u32 = 4;
        const WRITES: u32 = 8;
        let saved = Saved::new("racing");
        let before = saved.store.snapshot().unwrap().resume_seconds;
        let sending = Mutex::new(());
        let sent = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..WRITERS {
                scope.spawn(|| {
                    for _ in 0..WRITES {
                        saved.write();
                        in_order(&sending, &saved.store, |latest| {
                            sent.lock().unwrap().push(latest.resume_seconds);
                        })
                        .unwrap();
                    }
                });
            }
        });
        let sent = sent.into_inner().unwrap();
        assert_eq!(sent.len(), (WRITERS * WRITES) as usize);
        assert!(sent.is_sorted(), "{sent:?}");
        assert_eq!(sent.last(), Some(&(before + WRITERS * WRITES)));
    }
}
