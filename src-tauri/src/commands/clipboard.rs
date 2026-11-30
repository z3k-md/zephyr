//! Clipboard history's commands. Each one that reads or changes the history runs on a
//! blocking thread, never the main one: see the note on threads in `crate::clipboard`.

use std::time::Duration;

use tauri::AppHandle;

use super::{blocking, publish};
use crate::clipboard;
use crate::shortcut;
use crate::state::Persisted;
use crate::window;

/// Runs `work` on the main thread, where the bar is shown and hidden, and waits for it.
fn on_main(app: &AppHandle, work: fn(&AppHandle)) {
    let (done, finished) = std::sync::mpsc::channel();
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        work(&handle);
        let _ = done.send(());
    });
    if queued.is_ok() {
        let _ = finished.recv_timeout(Duration::from_secs(1));
    }
}

#[tauri::command]
pub async fn clip_list(query: String, filter: String) -> clipboard::ClipList {
    tauri::async_runtime::spawn_blocking(move || clipboard::list(&query, &filter, 300))
        .await
        .unwrap_or_else(|_| clipboard::list("", "", 0))
}

#[tauri::command]
pub async fn clip_detail(id: u64) -> Result<clipboard::ClipDetail, String> {
    tauri::async_runtime::spawn_blocking(move || clipboard::detail(id))
        .await
        .map_err(|err| err.to_string())?
}

/// Pastes into the app in front. Without Accessibility permission it copies instead and
/// says so.
#[tauri::command]
pub async fn clip_paste(app: AppHandle, id: u64, plain: bool) -> Result<String, String> {
    blocking(move || {
        // The bar is hidden before the paste starts counting, so the app behind it gets the
        // whole wait to take focus back.
        match clipboard::paste(id, plain, || on_main(&app, window::hide_bar))? {
            clipboard::PasteOutcome::Pasted => Ok("pasted".into()),
            clipboard::PasteOutcome::NeedsPermission => Ok("needsPermission".into()),
        }
    })
    .await
}

#[tauri::command]
pub async fn clip_copy(app: AppHandle, id: u64) -> Result<(), String> {
    blocking(move || {
        clipboard::copy(id, false)?;
        on_main(&app, window::dismiss_bar);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn clip_pin(id: u64, pinned: bool) -> Result<(), String> {
    blocking(move || clipboard::set_pinned(id, pinned)).await
}

#[tauri::command]
pub async fn clip_delete(id: u64) -> Result<(), String> {
    blocking(move || clipboard::delete(id)).await
}

#[tauri::command]
pub async fn clip_clear(pinned_too: bool) -> Result<usize, String> {
    blocking(move || clipboard::clear(pinned_too)).await
}

#[tauri::command]
pub fn clip_can_paste() -> bool {
    clipboard::can_paste()
}

#[tauri::command]
pub fn clip_request_paste_permission() -> bool {
    clipboard::request_paste_permission()
}

#[tauri::command]
pub async fn clip_stats() -> std::collections::HashMap<&'static str, usize> {
    tauri::async_runtime::spawn_blocking(clipboard::stats)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn save_clipboard_settings(
    app: AppHandle,
    settings: clipboard::ClipboardSettings,
) -> Result<Persisted, String> {
    blocking(move || {
        let snapshot =
            shortcut::apply(&app, |persisted| persisted.set_clipboard(settings.clone()))?;
        clipboard::apply_settings(snapshot.clipboard.clone());
        crate::clip_cycle::set_enabled(
            &app,
            snapshot.clipboard.enabled && snapshot.clipboard.cycle_keys,
        );
        publish(&app, snapshot)
    })
    .await
}
