use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use super::{blocking, save, save_now};
use crate::shortcut;
use crate::state::{AppState, Persisted};
use crate::window;

/// Opens first-run setup again (Settings › General › Run setup again).
#[tauri::command]
pub async fn open_onboarding(app: AppHandle) -> Result<(), String> {
    crate::app_window::open_onboarding(&app)
}

/// Finishing or skipping setup: it won't show again (except with the dev switch).
#[tauri::command]
pub async fn finish_onboarding(app: AppHandle) -> Result<Persisted, String> {
    let snapshot = save(app.clone(), |persisted| {
        persisted.onboarding_done = true;
        Ok(())
    })
    .await?;
    crate::app_window::close_onboarding(&app);
    Ok(snapshot)
}

/// Dev builds: show setup on every launch.
#[tauri::command]
pub async fn save_onboarding_every_launch(
    app: AppHandle,
    every: bool,
) -> Result<Persisted, String> {
    save(app, move |persisted| {
        persisted.onboarding_every_launch = every;
        Ok(())
    })
    .await
}

/// Each permission the app can use on this system and whether it has it.
#[tauri::command]
pub async fn permissions_status(
    state: State<'_, AppState>,
) -> Result<Vec<crate::permissions::Permission>, String> {
    let protected = state.snapshot()?.protected_folders;
    tauri::async_runtime::spawn_blocking(move || crate::permissions::statuses(protected))
        .await
        .map_err(|err| err.to_string())
}

/// Allow on a permission: the system's own prompt when it has never been asked, otherwise
/// the exact System Settings pane. Returns the statuses afterward.
#[tauri::command]
pub async fn permission_request(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<crate::permissions::Permission>, String> {
    use crate::permissions::{self, Status};
    let open_pane = |app: &AppHandle| {
        if let Some(url) = permissions::pane(&id) {
            let _ = app.opener().open_url(url, None::<&str>);
        }
    };
    match id.as_str() {
        "accessibility" => {
            // The only one macOS won't grant from a dialog: the switch is in System Settings.
            permissions::request_accessibility(&app.config().identifier);
            open_pane(&app);
        }
        "automation" => {
            let status = tauri::async_runtime::spawn_blocking(|| permissions::automation(true))
                .await
                .map_err(|err| err.to_string())?;
            if status == Status::Denied {
                open_pane(&app);
            }
        }
        "screen" => {
            let status =
                tauri::async_runtime::spawn_blocking(|| permissions::screen_recording(true))
                    .await
                    .map_err(|err| err.to_string())?;
            if status != Status::Granted {
                open_pane(&app);
            }
        }
        "files" => {
            super::files::allow_protected_folders(app.clone()).await?;
            let status = tauri::async_runtime::spawn_blocking(permissions::probe_files)
                .await
                .map_err(|err| err.to_string())?;
            if status == Status::Denied {
                open_pane(&app);
            }
        }
        _ => return Err(format!("No permission called {id}")),
    }
    let protected = state.snapshot()?.protected_folders;
    tauri::async_runtime::spawn_blocking(move || permissions::statuses(protected))
        .await
        .map_err(|err| err.to_string())
}

// Async: turning startup on or off runs schtasks on Windows, which takes a moment.
#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    summon_shortcut: String,
    launch_at_startup: bool,
) -> Result<Persisted, String> {
    blocking(move || {
        // The summon shortcut can only be checked by registering it, so `shortcut::apply`
        // does that before it saves. Starting at sign-in then follows what was saved.
        shortcut::apply(&app, |persisted| {
            persisted.set_general(summon_shortcut.clone(), launch_at_startup)
        })?;
        start_at_sign_in(&app, crate::saved::announce(&app)?)
    })
    .await
}

/// Windows: start from a logon task the moment you sign in, instead of the startup list
/// Windows holds back for a few seconds. Opt-in, since Defender may flag it.
#[tauri::command]
pub async fn save_instant_startup(app: AppHandle, enabled: bool) -> Result<Persisted, String> {
    blocking(move || {
        let saved = save_now(&app, |persisted| {
            persisted.instant_startup = enabled;
            Ok(())
        })?;
        start_at_sign_in(&app, saved)
    })
    .await
}

/// Makes starting at sign-in match the settings that were just saved, and answers with
/// them. If the system refuses, that is the error, and the saved settings stand: every
/// start tries again.
fn start_at_sign_in(app: &AppHandle, saved: Persisted) -> Result<Persisted, String> {
    match crate::autostart::apply(app, &saved) {
        Ok(()) => Ok(saved),
        Err(err) => Err(format!(
            "{}. Zephyr will try again the next time it starts.",
            err.trim_end_matches('.')
        )),
    }
}

#[tauri::command]
pub async fn save_resume_seconds(app: AppHandle, seconds: u32) -> Result<Persisted, String> {
    save(app, move |persisted| {
        persisted.resume_seconds = seconds.min(24 * 60 * 60);
        Ok(())
    })
    .await
}

/// Switches the palette; every window repaints from the published snapshot.
#[tauri::command]
pub async fn save_theme(app: AppHandle, theme: String) -> Result<Persisted, String> {
    if !crate::state::THEMES.contains(&theme.as_str()) {
        return Err(format!("Unknown theme {theme}"));
    }
    save(app, |persisted| {
        persisted.theme = theme;
        persisted.theme_chosen = true;
        Ok(())
    })
    .await
}

/// Switches how the windows are drawn: Zephyr's glass, Windows' look or macOS's.
#[tauri::command]
pub async fn save_style(app: AppHandle, style: String) -> Result<Persisted, String> {
    if !crate::state::STYLES.contains(&style.as_str()) {
        return Err(format!("Unknown style {style}"));
    }
    let snapshot = save(app.clone(), |persisted| {
        persisted.style = style;
        Ok(())
    })
    .await?;
    window::apply_appearance(&app);
    Ok(snapshot)
}

/// Switches between dark, light and following the system.
#[tauri::command]
pub async fn save_mode(app: AppHandle, mode: String) -> Result<Persisted, String> {
    if !crate::state::MODES.contains(&mode.as_str()) {
        return Err(format!("Unknown mode {mode}"));
    }
    let snapshot = save(app.clone(), |persisted| {
        persisted.mode = mode;
        Ok(())
    })
    .await?;
    window::apply_appearance(&app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn save_open_behavior(app: AppHandle, return_to_mode: bool) -> Result<Persisted, String> {
    save(app, move |persisted| {
        persisted.return_to_mode = return_to_mode;
        Ok(())
    })
    .await
}
