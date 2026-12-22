//! Small helpers that several modules share.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch.
pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Takes a lock even after a panic while it was held: the data inside stays usable, and
/// giving up on it would blank whatever reads it for the rest of the session.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A program's name from its file name, without one ".exe" in any case: "Discord.EXE" →
/// "Discord".
pub fn program_name(file: &str) -> &str {
    match file.len().checked_sub(4) {
        Some(end) if file.is_char_boundary(end) && file[end..].eq_ignore_ascii_case(".exe") => {
            &file[..end]
        }
        _ => file,
    }
}

/// A command for a console program. On Windows it gets no console window, which would
/// otherwise flash up for every run.
pub fn hidden_command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Starts a program that carries on by itself (an app, Explorer, Terminal) without waiting for
/// it. On macOS a thread waits instead, so the finished child is reaped rather than left a
/// zombie until Zephyr quits; Windows has no zombies, so nothing waits there.
pub fn spawn_detached(command: &mut Command) -> std::io::Result<()> {
    let child = command.spawn()?;
    #[cfg(unix)]
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    #[cfg(not(unix))]
    drop(child);
    Ok(())
}

/// Writes through a temp file beside `path` (making its folder if needed), so a crash never
/// leaves half a file behind.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    write_synced(Path::new(&tmp), data)?;
    std::fs::rename(&tmp, path)
}

/// Writes `data` and waits for it to reach the disk, so a rename after it never swaps in a
/// file a power cut left empty.
pub fn write_synced(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(data)?;
    file.sync_all()
}

/// Windows: the full path of the program process `pid` runs, when it can be read.
#[cfg(windows)]
pub fn process_path(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a handle opened, read and closed here.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let path = image_path(process);
        let _ = CloseHandle(process);
        path
    }
}

/// Windows: the full path of the program behind an open process handle, which needs at least
/// `PROCESS_QUERY_LIMITED_INFORMATION`.
#[cfg(windows)]
pub fn image_path(process: windows::Win32::Foundation::HANDLE) -> Option<String> {
    use windows::Win32::System::Threading::{PROCESS_NAME_WIN32, QueryFullProcessImageNameW};
    use windows::core::PWSTR;
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: a buffer and its length in characters, which the call updates.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
        .ok()?;
    }
    Some(String::from_utf16_lossy(&path[..length as usize]))
}

/// Windows: a string COM allocated for the caller, read once and freed; none when null.
#[cfg(windows)]
pub fn take_string(text: windows::core::PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: a non-null string COM handed over, read once, then freed as the call requires.
    unsafe {
        let value = text.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(text.0 as *const _));
        value
    }
}

/// Windows: where a known folder is, from the system's own record rather than an
/// environment variable the user could set.
#[cfg(windows)]
pub fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
    // SAFETY: the returned string goes straight to `take_string`, which frees it.
    let path = unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None) }.ok()?;
    take_string(path).map(std::path::PathBuf::from)
}

/// Windows: the program's own name for itself ("Google Chrome"), from its version info.
#[cfg(windows)]
pub fn file_description(path: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use windows::core::PCWSTR;
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: a buffer sized by the first call, and pointers into it from VerQueryValue,
    // read only while the buffer lives.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wide.as_ptr()), None, size, block.as_mut_ptr() as _).ok()?;
        let mut pointer = std::ptr::null_mut();
        let mut length = 0u32;
        let translation: Vec<u16> = "\\VarFileInfo\\Translation"
            .encode_utf16()
            .chain([0])
            .collect();
        let (language, page) = if VerQueryValueW(
            block.as_ptr() as _,
            PCWSTR(translation.as_ptr()),
            &mut pointer,
            &mut length,
        )
        .as_bool()
            && length >= 4
        {
            let pair = pointer as *const u16;
            (*pair, *pair.add(1))
        } else {
            (0x0409, 0x04b0)
        };
        let query = format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription");
        let query: Vec<u16> = query.encode_utf16().chain([0]).collect();
        if !VerQueryValueW(
            block.as_ptr() as _,
            PCWSTR(query.as_ptr()),
            &mut pointer,
            &mut length,
        )
        .as_bool()
            || length == 0
        {
            return None;
        }
        let text = std::slice::from_raw_parts(pointer as *const u16, length as usize);
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_string())
    }
}

/// Shows a system notification; a failure is only logged.
pub fn notify(app: &tauri::AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    if let Err(err) = app.notification().builder().title(title).body(body).show() {
        log::error!("couldn't show a notification: {err}");
    }
}

/// The one HTTP client: suggestions, icons, weather, the public address, the speed test and
/// sync share its connection pool and TLS setup. Each request sets its own time limit.
pub fn http() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("Zephyr")
            .connect_timeout(std::time::Duration::from_secs(8))
            .build()
            .unwrap_or_else(|err| {
                // Only a TLS backend that won't start gets here; a bare client still works.
                log::error!("couldn't set up the HTTP client, using a plain one: {err}");
                reqwest::Client::new()
            })
    })
}

/// Logs a failure that would otherwise be dropped, then carries on: for work whose failure
/// the user never sees but a bug hunt wants to.
pub trait LogErr<T> {
    fn log_err(self, context: &str) -> Option<T>;
}

impl<T, E: std::fmt::Display> LogErr<T> for Result<T, E> {
    fn log_err(self, context: &str) -> Option<T> {
        self.map_err(|err| log::warn!("{context}: {err}")).ok()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_program_name_drops_one_exe_in_any_case() {
        for (file, name) in [
            ("Discord.exe", "Discord"),
            ("GAME.EXE", "GAME"),
            ("Setup.Exe", "Setup"),
            ("odd.exe.exe", "odd.exe"),
            ("node", "node"),
            ("notes.txt", "notes.txt"),
            ("exe", "exe"),
            (".exe", ""),
            ("日本.exe", "日本"),
            ("a日本", "a日本"),
        ] {
            assert_eq!(super::program_name(file), name, "{file}");
        }
    }

    #[test]
    fn a_detached_program_starts_or_says_why_not() {
        #[cfg(windows)]
        let mut quick = super::hidden_command("cmd");
        #[cfg(windows)]
        quick.args(["/C", "exit"]);
        #[cfg(unix)]
        let mut quick = std::process::Command::new("true");
        assert!(super::spawn_detached(&mut quick).is_ok());
        let mut missing = std::process::Command::new("no-such-program-zz");
        assert!(super::spawn_detached(&mut missing).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_known_folder_is_found_and_a_null_string_is_none() {
        use windows::Win32::UI::Shell::FOLDERID_ProgramFiles;
        let folder = super::known_folder(&FOLDERID_ProgramFiles).expect("Program Files");
        assert!(folder.is_absolute() && folder.is_dir());
        assert_eq!(super::take_string(windows::core::PWSTR::null()), None);
    }
}
