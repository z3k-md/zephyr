//! Starting at sign-in (Settings › General, Run at boot). Normally that's the system's
//! startup list: the Run key on Windows, a launch agent on macOS. Windows can use a Task
//! Scheduler logon task instead (login_task.rs), which starts right at sign-in, skipping the
//! delay Windows gives the startup list. Defender's behavior scan can mistake that task for
//! malware persistence, so it is opt-in and never the default.
//!
//! [`apply`] makes the system match the saved settings. Startup calls it, and so does
//! Settings after saving either choice.

use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

use crate::state::Persisted;

/// How the app starts at sign-in. Only one of the two ways is ever set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// It doesn't.
    Off,
    /// From the system's startup list.
    List,
    /// Windows: from a logon task.
    Task,
}

impl Way {
    /// What the settings ask for. The logon task is only on Windows; anywhere else the
    /// choice of it means the startup list.
    fn of(settings: &Persisted, windows: bool) -> Self {
        match (
            settings.launch_at_startup,
            windows && settings.instant_startup,
        ) {
            (false, _) => Way::Off,
            (true, false) => Way::List,
            (true, true) => Way::Task,
        }
    }
}

/// Makes starting at sign-in match the saved settings: sets up the way they ask for and
/// takes the other away. On Windows it runs schtasks, which takes a moment, so it stays off
/// the main thread. Dev builds leave this to the installed app, so the login item never
/// points at a debug build.
pub fn apply(app: &AppHandle, settings: &Persisted) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let way = Way::of(settings, cfg!(windows));
    #[cfg(windows)]
    crate::login_task::set(way == Way::Task)?;
    list(app, way == Way::List)
}

/// Puts the app on the system's startup list, or takes it off.
fn list(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let autostart = app.autolaunch();
    let currently = autostart
        .is_enabled()
        .map_err(|err| format!("Couldn't read startup setting: {err}"))?;
    if enabled && !currently {
        autostart
            .enable()
            .map_err(|err| format!("Couldn't turn on startup: {err}"))?;
    } else if !enabled && currently {
        autostart
            .disable()
            .map_err(|err| format!("Couldn't turn off startup: {err}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(launch_at_startup: bool, instant_startup: bool) -> Persisted {
        Persisted {
            launch_at_startup,
            instant_startup,
            ..Persisted::fresh()
        }
    }

    #[test]
    fn the_settings_pick_one_way_of_starting_or_none() {
        const WINDOWS: bool = true;
        assert_eq!(Way::of(&settings(false, false), WINDOWS), Way::Off);
        assert_eq!(Way::of(&settings(true, false), WINDOWS), Way::List);
        assert_eq!(Way::of(&settings(true, true), WINDOWS), Way::Task);
        // The logon task chosen, with starting at sign-in off, starts nothing.
        assert_eq!(Way::of(&settings(false, true), WINDOWS), Way::Off);
        assert_eq!(Way::of(&Persisted::fresh(), WINDOWS), Way::Off);
    }

    #[test]
    fn off_windows_there_is_only_the_startup_list() {
        const WINDOWS: bool = false;
        assert_eq!(Way::of(&settings(true, false), WINDOWS), Way::List);
        assert_eq!(Way::of(&settings(true, true), WINDOWS), Way::List);
        assert_eq!(Way::of(&settings(false, true), WINDOWS), Way::Off);
    }
}
