//! Clipboard history's commands. Each one that reads or changes the history runs on a
//! blocking thread, never the main one: see the note on threads in `crate::clipboard`.

use tauri::AppHandle;

use super::{blocking, on_main, publish};
use crate::clipboard;
use crate::shortcut;
use crate::state::Persisted;
use crate::window;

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
        // Its shortcut can only be checked by registering it, so `shortcut::apply` does that
        // before it saves. History and the cycler then follow what was saved.
        let snapshot =
            shortcut::apply(&app, |persisted| persisted.set_clipboard(settings.clone()))?;
        clipboard::apply_settings(snapshot.clipboard.clone());
        crate::clip_cycle::apply(&app, &snapshot);
        publish(&app)
    })
    .await
}
