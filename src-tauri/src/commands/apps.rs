use tauri::AppHandle;

use super::{blocking, publish};
use crate::apps;
use crate::query::DispatchOutcome;
use crate::shortcut;
use crate::state::Persisted;
use crate::window;

#[tauri::command]
pub async fn launch_app(
    app: AppHandle,
    app_id: String,
    new_window: Option<bool>,
    private: Option<bool>,
) -> Result<DispatchOutcome, String> {
    blocking(move || {
        let app_id = if private == Some(true) {
            apps::open_private(&app, &app_id)
        } else if new_window == Some(true) {
            apps::open_another(&app, &app_id)
        } else {
            apps::open(&app, &app_id)
        }?;
        Ok(DispatchOutcome::Launched { app_id })
    })
    .await
}

/// Opens an app, or switches to its front window when it's already running.
pub(super) fn launch(app: &AppHandle, app_id: &str) -> Result<DispatchOutcome, String> {
    apps::open(app, app_id).map(|app_id| DispatchOutcome::Launched { app_id })
}

/// Switches to an open window (a "Windows" row, or one picked from an app's actions).
#[tauri::command]
pub fn window_focus(app: AppHandle, handle: i64) -> Result<(), String> {
    crate::running::supported()?;
    if !crate::running::focus(handle) {
        return Err("That window is gone.".into());
    }
    window::hide_bar(&app);
    Ok(())
}

/// Asks an open window to close, as its own close button would.
#[tauri::command]
pub fn window_close(handle: i64) -> Result<(), String> {
    crate::running::supported()?;
    let asked = crate::running::close(handle);
    crate::running::refresh();
    if asked {
        Ok(())
    } else {
        Err("That window is gone.".into())
    }
}

/// Quits an app gracefully, so it can still offer to save. Nothing is force-killed.
#[tauri::command]
pub fn app_quit(app_id: String) -> Result<(), String> {
    let target = apps::index()
        .find(&app_id)
        .ok_or_else(|| "That app is no longer installed.".to_string())?;
    crate::running::quit(&target)
}

#[tauri::command]
pub async fn save_launch_groups(
    app: AppHandle,
    groups: Vec<crate::state::LaunchGroup>,
) -> Result<Persisted, String> {
    crate::launch_groups::validate(&groups)?;
    blocking(move || {
        shortcut::apply(&app, |persisted| {
            // A deleted group's hotkey and alias go with it.
            persisted
                .bindings
                .retain(|binding| match binding.target.strip_prefix("group:") {
                    Some(id) => groups.iter().any(|group| group.id == id),
                    None => true,
                });
            persisted.launch_groups = groups.clone();
            Ok(())
        })?;
        publish(&app)
    })
    .await
}

/// Opens everything in a launch group; the bar closes at once.
#[tauri::command]
pub async fn launch_group(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || crate::launch_groups::launch(&app, &id))
        .await
        .map_err(|err| err.to_string())?
}
