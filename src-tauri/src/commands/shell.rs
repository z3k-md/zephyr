use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use super::{blocking, save, save_now};
use crate::bar;
use crate::shell::{self, ShellEvent, ShellInfo};
use crate::state::{AppState, Persisted};

/// Runs a command typed in the bar after `>`; output streams through `on_event`.
#[tauri::command]
pub async fn shell_run(
    app: AppHandle,
    command: String,
    dir: Option<String>,
    on_event: Channel<ShellEvent>,
) -> Result<(), String> {
    blocking(move || {
        let settings = app.state::<AppState>().snapshot()?.shell.clone();
        shell::run(&settings, &command, dir.as_deref(), move |event| {
            let _ = on_event.send(event);
        })?;
        save_now(&app, |persisted| {
            persisted.shell.record(&command);
            Ok(())
        })
        .map(|_| ())
    })
    .await
}

#[tauri::command]
pub fn shell_stop(id: u64) {
    shell::stop(id);
}

#[tauri::command]
pub async fn shell_open_terminal(
    app: AppHandle,
    command: String,
    dir: Option<String>,
) -> Result<(), String> {
    blocking(move || {
        let settings = app.state::<AppState>().snapshot()?.shell.clone();
        shell::open_in_terminal(&settings, &command, dir.as_deref())?;
        if !command.trim().is_empty() {
            save_now(&app, |persisted| {
                persisted.shell.record(&command);
                Ok(())
            })?;
        }
        bar::hide(&app);
        Ok(())
    })
    .await
}

/// Async because finding WSL or Git Bash reads the registry and looks on disk on Windows,
/// which would otherwise hold up the main thread while Settings opens.
#[tauri::command]
pub async fn shell_info(state: State<'_, AppState>) -> Result<ShellInfo, String> {
    let settings = state.snapshot()?.shell.clone();
    tauri::async_runtime::spawn_blocking(move || shell::info(&settings))
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn save_shell_program(app: AppHandle, program: String) -> Result<Persisted, String> {
    save(app, move |persisted| persisted.shell.set_program(&program)).await
}
