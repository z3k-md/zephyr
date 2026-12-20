//! Windows: force quitting any process, opt-in from Settings › Resources. Zephyr ends your
//! own processes itself; a service's, another user's, or one Windows otherwise keeps from
//! you only an administrator may end. For those an elevated helper (elevated.rs) does it, so a
//! force quit never stops to ask: a copy of this program, started with `--force-quit-helper`
//! from a Task Scheduler task that runs with the highest privileges. Turning it on asks Windows
//! once (one UAC prompt) to set the helper up; turning it off removes it, after one more.
//!
//! The helper waits on a named pipe that only the signed-in user can open (and nothing
//! sandboxed, below medium integrity), and only answers Zephyr's own program. Zephyr checks in
//! turn that the pipe's server is the helper's protected copy. A request names each process
//! with the program it should still be running, so a process ID that has since been reused is
//! left alone, and processes Windows can't do without are refused, as they are by Zephyr.
//! The helper quits when Zephyr does.
//!
//! [`terminate`] is how both Zephyr and the helper end processes: every one is opened first,
//! then all are ended together, so none gets the chance to restart another.

use serde::{Deserialize, Serialize};

/// The argument that makes this program the helper instead of the app.
pub const HELPER_ARG: &str = "--force-quit-helper";

/// The helper (elevated.rs). Its protocol covers the pipe's name and messages.
#[cfg(windows)]
const HELPER: crate::elevated::Helper = crate::elevated::Helper {
    label: "force quit",
    task: "Zephyr force quit",
    description: "Force quits the processes Zephyr is asked to, when that needs an administrator.",
    arg: HELPER_ARG,
    folder: "Zephyr Force Quit",
    exe: "zephyr-force-quit.exe",
    protocol: 1,
};

/// A process to end, and the program (its file name, without ".exe") it must still be running.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub pid: u32,
    pub name: String,
}

/// What became of each process asked to end.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Ended {
    pub ended: Vec<u32>,
    /// Windows refused: an administrator (or the helper) may still end these.
    pub denied: Vec<Target>,
    /// The system can't run without them, so they were left alone.
    pub critical: Vec<u32>,
    /// Gone already, or running another program by now.
    pub gone: Vec<u32>,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Serialize, Deserialize)]
struct Request {
    protocol: u32,
    targets: Vec<Target>,
}

#[cfg(windows)]
mod imp {
    use std::fs::File;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::mem::ManuallyDrop;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::Path;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    };
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
        GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, IsProcessCritical, OpenProcess, OpenProcessToken,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
    };
    use windows::core::{BOOL, HSTRING};

    use super::{Ended, HELPER, Request, Target};
    use crate::elevated::same_path;

    /// The longest request or reply read, in bytes.
    const MOST: u64 = 256 * 1024;

    /// Zephyr's own program, the only one the helper answers.
    const ZEPHYR_EXE: &str = "zephyr.exe";

    /// The signed-in user's SID, which this process (elevated or not) runs as.
    fn user_sid() -> Option<String> {
        // SAFETY: the token is closed after use; the buffer, sized by the first call and
        // aligned for TOKEN_USER, holds the SID the second fills in.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
            let mut size = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
            let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(1)];
            let read = GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                size,
                &mut size,
            );
            let _ = CloseHandle(token);
            read.ok()?;
            let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
            crate::elevated::sid_string(user.User.Sid)
        }
    }

    /// The helper's pipe, one per user: anyone signed in at once has their own.
    fn pipe_name() -> Option<String> {
        Some(format!(r"\\.\pipe\ZephyrForceQuit-{}", user_sid()?))
    }

    /// The program a process runs, by its full path.
    fn image(pid: u32) -> Option<String> {
        // SAFETY: a query-only handle, closed after reading.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let path = crate::util::image_path(handle);
            let _ = CloseHandle(handle);
            path
        }
    }

    fn runs(path: &str, name: &str) -> bool {
        Path::new(path)
            .file_stem()
            .is_some_and(|stem| stem.to_string_lossy().eq_ignore_ascii_case(name))
    }

    /// Ends every target that still runs its program, all at once: each is opened first, then
    /// all are ended, so a process can't start another (or itself) again in between. Processes
    /// the system needs are refused. This process, if asked, goes last.
    pub fn terminate(targets: &[Target]) -> Ended {
        let mut result = Ended::default();
        let me = std::process::id();
        let mut open: Vec<(u32, HANDLE)> = Vec::new();
        for target in targets {
            // The idle process and System.
            if target.pid <= 4 || crate::resources::protected(&target.name) {
                result.critical.push(target.pid);
                continue;
            }
            // SAFETY: each handle is checked before use and closed below.
            unsafe {
                let handle = match OpenProcess(
                    PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    target.pid,
                ) {
                    Ok(handle) => handle,
                    Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                        result.denied.push(target.clone());
                        continue;
                    }
                    Err(_) => {
                        result.gone.push(target.pid);
                        continue;
                    }
                };
                if !crate::util::image_path(handle).is_some_and(|path| runs(&path, &target.name)) {
                    result.gone.push(target.pid);
                    let _ = CloseHandle(handle);
                    continue;
                }
                let mut critical = BOOL(0);
                if IsProcessCritical(handle, &mut critical).is_ok() && critical.as_bool() {
                    result.critical.push(target.pid);
                    let _ = CloseHandle(handle);
                    continue;
                }
                open.push((target.pid, handle));
            }
        }
        open.sort_by_key(|(pid, _)| *pid == me);
        for (pid, handle) in open {
            // SAFETY: a handle opened above with the right to end it, closed after.
            unsafe {
                match TerminateProcess(handle, 1) {
                    Ok(()) => result.ended.push(pid),
                    Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                        if let Some(target) = targets.iter().find(|target| target.pid == pid) {
                            result.denied.push(target.clone());
                        }
                    }
                    // Already on its way out.
                    Err(_) => result.ended.push(pid),
                }
                let _ = CloseHandle(handle);
            }
        }
        result
    }

    // ---- The app's side ----

    /// Starts the helper when it's on, so the first force quit that needs it doesn't wait.
    /// An outdated copy isn't started; Settings offers to set it up again.
    pub fn start(settings: &crate::state::Persisted) {
        if settings.force_quit_any {
            std::thread::spawn(|| {
                if HELPER.current() {
                    HELPER.run_task();
                } else if HELPER.installed() {
                    log::warn!("force quit: the helper is outdated; set it up again");
                }
            });
        }
    }

    /// Whether the helper is set up for this Zephyr.
    pub fn available() -> bool {
        HELPER.current()
    }

    /// Whether the helper needs setting up again: its copy is missing, or outdated.
    pub fn needs_setup() -> bool {
        !HELPER.current()
    }

    /// Turns the helper on or off. Either way Windows asks for permission once.
    pub fn set(on: bool) -> Result<(), String> {
        if on {
            HELPER.set_up(None)
        } else {
            HELPER.remove()
        }
    }

    /// Has the helper end `targets`, starting it first when it isn't running.
    pub fn ask(targets: &[Target]) -> Result<Ended, String> {
        let pipe = connect()?;
        let mut server = 0u32;
        // SAFETY: the pipe's own handle, borrowed for the call.
        let known = unsafe {
            GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut server).is_ok()
        };
        let genuine = known
            && image(server)
                .zip(HELPER.copy())
                .is_some_and(|(path, copy)| same_path(Path::new(&path), &copy));
        if !genuine {
            log::error!("force quit: the pipe's server isn't the helper (pid {server})");
            return Err("Something other than Zephyr's helper answered.".into());
        }
        let request = Request {
            protocol: HELPER.protocol,
            targets: targets.to_vec(),
        };
        let mut line = serde_json::to_string(&request).map_err(|err| err.to_string())?;
        line.push('\n');
        (&pipe)
            .write_all(line.as_bytes())
            .map_err(|err| format!("The helper didn't take the request: {err}"))?;
        let mut reply = String::new();
        BufReader::new((&pipe).take(MOST))
            .read_line(&mut reply)
            .map_err(|err| format!("The helper didn't answer: {err}"))?;
        serde_json::from_str(&reply).map_err(|_| "The helper's answer made no sense.".into())
    }

    /// Opens the helper's pipe, starting the helper through its task when it isn't there.
    fn connect() -> Result<File, String> {
        let name = pipe_name().ok_or("Couldn't tell who's signed in.")?;
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut started = false;
        loop {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&name)
            {
                Ok(pipe) => return Ok(pipe),
                // Busy with another request: it's there, so wait for it.
                Err(err) if err.raw_os_error() == Some(231) => {}
                Err(_) if !started => {
                    started = true;
                    HELPER.run_task();
                }
                Err(_) => {}
            }
            if Instant::now() > deadline {
                return Err("The force quit helper didn't start.".into());
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    // ---- The helper's side ----

    /// The helper, or its setup. Ends what Zephyr asks until Zephyr quits.
    pub fn helper() {
        if HELPER.setup_step(|| HELPER.remove()) {
            return;
        }
        crate::elevated::detach();
        if !HELPER.trusted() {
            return;
        }
        HELPER.quit_with_zephyr();
        let (Some(name), Some(sid)) = (pipe_name(), user_sid()) else {
            return;
        };
        // SAFETY: the security descriptor is freed once the pipe is made; the pipe's handle
        // lives as long as the helper.
        let pipe = unsafe {
            // SYSTEM, administrators and this user; nothing below medium integrity can write.
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(format!(
                    "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{sid})S:(ML;;NW;;;ME)"
                )),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .is_err()
            {
                return;
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            // The first and only instance: a pipe already there (another helper, or a fake)
            // makes this fail rather than share the name.
            let pipe = CreateNamedPipeW(
                &HSTRING::from(name),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 * 1024,
                64 * 1024,
                0,
                Some(&attributes),
            );
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
            if pipe.is_invalid() {
                return;
            }
            pipe
        };
        loop {
            // SAFETY: the helper's pipe, waited on for the next caller.
            let connected = match unsafe { ConnectNamedPipe(pipe, None) } {
                Ok(()) => true,
                Err(err) => err.code() == ERROR_PIPE_CONNECTED.to_hresult(),
            };
            if connected && from_zephyr(pipe) {
                serve(pipe);
            }
            // SAFETY: the same pipe, emptied and freed for the next caller.
            unsafe {
                let _ = FlushFileBuffers(pipe);
                let _ = DisconnectNamedPipe(pipe);
            }
        }
    }

    /// Whether the caller on the pipe runs Zephyr's own program.
    fn from_zephyr(pipe: HANDLE) -> bool {
        let mut client = 0u32;
        // SAFETY: the connected pipe's handle.
        if unsafe { GetNamedPipeClientProcessId(pipe, &mut client) }.is_err() {
            return false;
        }
        image(client).is_some_and(|path| {
            Path::new(&path)
                .file_name()
                .is_some_and(|file| file.to_string_lossy().eq_ignore_ascii_case(ZEPHYR_EXE))
        })
    }

    /// Reads one request, ends what it names, and answers.
    fn serve(pipe: HANDLE) {
        // SAFETY: the pipe's handle, borrowed; ManuallyDrop keeps the File from closing it.
        let file = ManuallyDrop::new(unsafe { File::from_raw_handle(pipe.0) });
        let mut line = String::new();
        if BufReader::new((&*file).take(MOST))
            .read_line(&mut line)
            .is_err()
        {
            return;
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            return;
        };
        if request.protocol != HELPER.protocol {
            return;
        }
        let ended = terminate(&request.targets);
        if let Ok(mut reply) = serde_json::to_string(&ended) {
            reply.push('\n');
            let _ = (&*file).write_all(reply.as_bytes());
        }
    }
}

#[cfg(windows)]
pub use imp::{ask, available, helper, needs_setup, set, start, terminate};

#[cfg(not(windows))]
mod imp_other {
    pub fn start(_settings: &crate::state::Persisted) {}
    pub fn helper() {}
    pub fn needs_setup() -> bool {
        false
    }
    pub fn set(_on: bool) -> Result<(), String> {
        Err("Force quitting through a helper is for Windows".into())
    }
}

#[cfg(not(windows))]
pub use imp_other::{helper, needs_setup, set, start};
