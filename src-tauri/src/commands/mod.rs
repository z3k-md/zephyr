//! Everything the pages can invoke, grouped by what it's for. Command names are the API
//! `src/api.ts` calls, so they stay put when code moves between these files.
//!
//! A command that saves a setting something running goes by does three things in order: it
//! checks the change, saves it, and then has the feature make the running app match, with
//! the same call startup makes (`volume_keys::apply` and the like). If that last step fails,
//! the error is reported and the saved setting stands, since the next start applies it. The
//! exception is a setting that can only be checked by applying it, such as a shortcut the OS
//! has to grant: there the apply comes first and a failure saves nothing. A command that is
//! an exception says so.

use tauri::{AppHandle, Manager, State};

use crate::state::{AppState, Persisted};

pub mod apps;
pub mod bar;
pub mod calendar;
pub mod capture;
pub mod clipboard;
pub mod countdown;
pub mod diagnostics;
pub mod emoji;
pub mod files;
pub mod media;
pub mod net;
pub mod notes;
pub mod picker;
pub mod power;
pub mod resources;
pub mod search;
pub mod settings;
pub mod shell;
pub mod shortcuts;
pub mod sound;
pub mod stocks;
pub mod sync;
pub mod updates;
pub mod voice;
pub mod weather;

/// Runs blocking work (files, processes, the registry, the keychain) on a worker thread.
/// Sync commands run on the main thread, which every window's event loop shares, so a slow
/// one would freeze them all.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|err| err.to_string())?
}

/// Runs `work` on the main thread, where the bar is shown and hidden, and waits for it. For
/// a command on a blocking thread whose next step needs the bar to have gone.
fn on_main(app: &AppHandle, work: fn(&AppHandle)) {
    let (done, finished) = std::sync::mpsc::channel();
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        work(&handle);
        let _ = done.send(());
    });
    if queued.is_ok() {
        let _ = finished.recv_timeout(std::time::Duration::from_secs(1));
    }
}

/// Sends every window the saved settings, after a write, and answers with them for the
/// command to answer its page with. Windows hear of writes in the order they were made
/// (see `crate::saved`).
fn publish(app: &AppHandle) -> Result<Persisted, String> {
    crate::saved::announce(app)
}

/// Saves a note of something that already happened (a launch, an open, a search). A failed
/// write is only logged: what the user asked for has been done.
fn record(app: &AppHandle, state: &AppState, what: &str, change: impl FnOnce(&mut Persisted)) {
    match state.update(|persisted| {
        change(persisted);
        Ok(())
    }) {
        Ok(_) => {
            let _ = publish(app);
        }
        Err(err) => log::error!("couldn't record {what}: {err}"),
    }
}

#[tauri::command]
pub fn get_snapshot(state: State<'_, AppState>) -> Result<Persisted, String> {
    state.snapshot().map(|snapshot| Persisted::clone(&snapshot))
}

/// Saves a settings change and sends every window the new snapshot. The write is synced to
/// disk, so it runs on a worker thread, never the main one (see [`blocking`]).
async fn save(
    app: AppHandle,
    change: impl FnOnce(&mut Persisted) -> Result<(), String> + Send + 'static,
) -> Result<Persisted, String> {
    blocking(move || save_now(&app, change)).await
}

/// [`save`] for work already on a worker thread.
fn save_now(
    app: &AppHandle,
    change: impl FnOnce(&mut Persisted) -> Result<(), String>,
) -> Result<Persisted, String> {
    app.state::<AppState>().update(change)?;
    publish(app)
}
