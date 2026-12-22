use tauri::{AppHandle, Emitter};

use super::blocking;
use crate::bar;
use crate::shortcut;
use crate::state::Persisted;
use crate::window;

/// While a shortcut is being recorded, Zephyr's own shortcuts are off, so pressing one of
/// them records it instead of opening the bar.
#[tauri::command]
pub fn pause_shortcuts(app: AppHandle, paused: bool) {
    shortcut::set_recording(&app, paused);
}

/// Saves a hotkey and alias for one command, app, bookmark, launch group or settings page
/// (both empty removes it), with the hotkeys registered to match.
#[tauri::command]
pub async fn save_binding(
    app: AppHandle,
    binding: crate::state::Binding,
) -> Result<Persisted, String> {
    blocking(move || save_binding_now(&app, binding)).await
}

fn save_binding_now(app: &AppHandle, binding: crate::state::Binding) -> Result<Persisted, String> {
    shortcut::apply(app, |persisted| {
        let taken = shortcut::taken(persisted);
        let updated = crate::bindings::upsert(&persisted.bindings, binding.clone(), &taken)?;
        persisted.bindings = updated;
        Ok(())
    })?;
    crate::saved::announce(app)
}

/// The targets whose hotkey couldn't be registered because another app holds it.
#[tauri::command]
pub fn binding_failures() -> Vec<String> {
    shortcut::failed_bindings()
}

/// A target the bar asked Settings to set a hotkey or alias for.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingBinding {
    pub target: String,
    pub label: String,
}

fn pending_binding() -> &'static std::sync::Mutex<Option<PendingBinding>> {
    static PENDING: std::sync::OnceLock<std::sync::Mutex<Option<PendingBinding>>> =
        std::sync::OnceLock::new();
    PENDING.get_or_init(Default::default)
}

/// From the bar's actions ("Set hotkey…"): opens Settings > Shortcuts on this target.
// Sync, like `open_settings`: Settings is usually built already, and shows straight from the
// main thread with no thread hop.
#[tauri::command]
pub fn edit_binding(app: AppHandle, target: String, label: String) -> Result<(), String> {
    if let Ok(mut pending) = pending_binding().lock() {
        *pending = Some(PendingBinding { target, label });
    }
    bar::hide(&app);
    window::open_settings(&app, Some("shortcuts"))?;
    let _ = app.emit_to("settings", "binding-pending", ());
    Ok(())
}

/// For Settings > Shortcuts: the target the bar asked about, once.
#[tauri::command]
pub fn take_pending_binding() -> Option<PendingBinding> {
    pending_binding().lock().ok()?.take()
}
