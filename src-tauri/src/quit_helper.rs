//! Windows: force quitting any process, opt-in from Settings › Resources. Zephyr ends your
//! own processes itself; a service's, another user's, or one Windows otherwise keeps from
//! you only an administrator may end. For those an elevated helper (elevated.rs) does it, so a
//! force quit never stops to ask: a copy of this program, started with `--force-quit-helper`
//! from a Task Scheduler task that runs with the highest privileges. Turning it on asks Windows
//! once (one UAC prompt) to set the helper up; turning it off removes it, after one more.
//!
//! The helper waits on a named pipe that only the signed-in user can open (and nothing
//! sandboxed, below medium integrity), and only answers Zephyr's own program. Zephyr checks in
//! turn that the pipe's server is the helper's protected copy. That is the boundary: other
//! users, sandboxed apps and other machines can't use it, but a program already running as you
//! could, the way it could already drive Zephyr itself. Ending processes without asking each
//! time is what turning it on agrees to. A request names each process with the program it
//! should still be running and when it started, so a process ID that has since been reused is
//! left alone, and processes Windows can't do without are refused, as they are by Zephyr. Zephyr
//! asks it only while the setting is on, and it quits when Zephyr does.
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
    /// When it started, in seconds since 1970, or 0 when unknown: a process that has its ID
    /// now started later.
    #[serde(default)]
    pub started: u64,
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

    use std::sync::{Arc, Mutex};

    use windows::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED,
        ERROR_PIPE_CONNECTED, FILETIME, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0,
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
    use windows::Win32::System::IO::CancelSynchronousIo;
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
        GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, GetProcessTimes, IsProcessCritical, OpenProcess,
        OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
    };
    use windows::core::{BOOL, HSTRING};

    use super::{Ended, HELPER, Request, Target};
    use crate::elevated::same_path;

    /// The longest request or reply read, in bytes.
    const MOST: u64 = 256 * 1024;

    /// Zephyr's own program, the only one the helper answers.
    const ZEPHYR_EXE: &str = "zephyr.exe";

    /// The longest a request may take, end to end, before it's given up on.
    const PATIENCE: Duration = Duration::from_secs(10);

    /// The longest the helper waits on a caller to send or read, so a stalled one can't keep
    /// the pipe from Zephyr.
    const STALL: Duration = Duration::from_secs(5);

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

    /// Whether the process behind `handle` is still the one `target` names: the same program,
    /// started when it was (to the second, as the list knows it).
    fn still(handle: HANDLE, target: &Target) -> bool {
        crate::util::image_path(handle).is_some_and(|path| runs(&path, &target.name))
            && (target.started == 0
                || started(handle).is_some_and(|at| at.abs_diff(target.started) <= 1))
    }

    /// When a process started, in seconds since 1970.
    fn started(handle: HANDLE) -> Option<u64> {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: a handle with query rights; the times are written into the array.
        unsafe { GetProcessTimes(handle, created, exited, kernel, user) }.ok()?;
        let ticks = (u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime);
        // 100ns ticks since 1601.
        (ticks / 10_000_000).checked_sub(11_644_473_600)
    }

    /// Whether a process has ended.
    fn exited(handle: HANDLE) -> bool {
        // SAFETY: a handle opened with the right to wait on it; not waited on, only asked.
        unsafe { WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 }
    }

    /// Ends every target that still runs its program, all at once: each is opened first, then
    /// all are ended, so a process can't start another (or itself) again in between. Processes
    /// the system needs are refused, and so is any Windows can't say isn't one. This process,
    /// if asked, goes last.
    pub fn terminate(targets: &[Target]) -> Ended {
        let mut result = Ended::default();
        let me = std::process::id();
        let mut open: Vec<(&Target, HANDLE)> = Vec::new();
        for target in targets {
            // The idle process and System.
            if target.pid <= 4 || crate::resources::protected(&target.name) {
                result.critical.push(target.pid);
                continue;
            }
            // SAFETY: each handle is checked before use and closed below.
            unsafe {
                let handle = match OpenProcess(
                    PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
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
                if !still(handle, target) {
                    result.gone.push(target.pid);
                    let _ = CloseHandle(handle);
                    continue;
                }
                // Ending a critical process stops Windows, so only one known not to be ends.
                let mut critical = BOOL(0);
                if IsProcessCritical(handle, &mut critical).is_err() || critical.as_bool() {
                    result.critical.push(target.pid);
                    let _ = CloseHandle(handle);
                    continue;
                }
                open.push((target, handle));
            }
        }
        open.sort_by_key(|(target, _)| target.pid == me);
        for (target, handle) in open {
            // SAFETY: a handle opened above with the right to end it, closed after. One that
            // can't be ended but has, by now, counts as ended; one still running is refused.
            unsafe {
                if TerminateProcess(handle, 1).is_ok() || exited(handle) {
                    result.ended.push(target.pid);
                } else {
                    result.denied.push(target.clone());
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

    /// Whether the helper is on and set up for this Zephyr. A copy left behind with the
    /// setting off is never asked.
    pub fn available(on: bool) -> bool {
        on && HELPER.current()
    }

    /// Whether the helper needs setting up again: its copy is missing, or outdated.
    pub fn needs_setup() -> bool {
        !HELPER.current()
    }

    /// Turns the helper on or off. Either way Windows asks for permission once. On counts only
    /// once the helper answers, as this user, from its protected copy.
    pub fn set(on: bool) -> Result<(), String> {
        if !on {
            return HELPER.remove();
        }
        HELPER.set_up(None)?;
        ask(&[]).map(|_| ()).map_err(|err| {
            log::error!("force quit: set up, but the helper doesn't answer: {err}");
            format!(
                "The helper was set up but doesn't answer ({err}). Setting it up from an \
                 administrator's own account may help."
            )
        })
    }

    /// Has the helper end `targets`, starting it first when it isn't running. Gives up after
    /// a while rather than wait on a helper that's stuck.
    pub fn ask(targets: &[Target]) -> Result<Ended, String> {
        let targets = targets.to_vec();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(exchange(&targets));
        });
        receiver
            .recv_timeout(PATIENCE)
            .unwrap_or_else(|_| Err("The force quit helper didn't answer in time.".into()))
    }

    /// One request and its answer.
    fn exchange(targets: &[Target]) -> Result<Ended, String> {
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
        let (Some(name), Some(sid), Some(serving)) = (pipe_name(), user_sid(), watchdog()) else {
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
            if connected {
                set_serving(&serving, Some(Instant::now()));
                if from_zephyr(pipe) {
                    serve(pipe);
                }
                // SAFETY: the same pipe, emptied for the caller.
                unsafe {
                    let _ = FlushFileBuffers(pipe);
                }
                set_serving(&serving, None);
            }
            // SAFETY: the same pipe, freed for the next caller.
            unsafe {
                let _ = DisconnectNamedPipe(pipe);
            }
        }
    }

    /// Since when the helper has been serving a caller, if it is.
    type Serving = Arc<Mutex<Option<Instant>>>;

    fn set_serving(serving: &Serving, since: Option<Instant>) {
        *serving
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = since;
    }

    /// Watches this thread serve: a caller that stalls past [`STALL`] has its read or write
    /// cancelled. Cancelling only while serving (under the lock) never touches the wait for
    /// the next caller.
    fn watchdog() -> Option<Serving> {
        let mut thread = HANDLE::default();
        // SAFETY: a real handle to this thread from its pseudo-handle, kept for the helper's
        // life.
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                GetCurrentThread(),
                GetCurrentProcess(),
                &mut thread,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
            .ok()?;
        }
        let thread = thread.0 as usize;
        let serving: Serving = Arc::new(Mutex::new(None));
        let watched = Arc::clone(&serving);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let since = watched
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if since.is_some_and(|since| since.elapsed() > STALL) {
                    // SAFETY: the serving thread's handle, from above.
                    unsafe {
                        let _ = CancelSynchronousIo(HANDLE(thread as *mut _));
                    }
                }
            }
        });
        Some(serving)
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

#[cfg(test)]
mod tests {
    use super::*;

    // The helper's copy stays as it was set up, so these are what it reads and writes:
    // changing a golden string means raising `HELPER.protocol`.
    #[test]
    fn the_wire_format_holds() {
        let request =
            r#"{"protocol":1,"targets":[{"pid":42,"name":"MetaTFT","started":1700000000}]}"#;
        let parsed: Request = serde_json::from_str(request).unwrap();
        #[cfg(windows)]
        assert_eq!(parsed.protocol, HELPER.protocol);
        assert_eq!(
            parsed.targets,
            [Target {
                pid: 42,
                name: "MetaTFT".into(),
                started: 1_700_000_000,
            }]
        );
        assert_eq!(serde_json::to_string(&parsed).unwrap(), request);

        let undated: Target = serde_json::from_str(r#"{"pid":42,"name":"x"}"#).unwrap();
        assert_eq!(undated.started, 0);

        let reply = r#"{"ended":[1],"denied":[{"pid":2,"name":"svc","started":0}],"critical":[4],"gone":[]}"#;
        let parsed: Ended = serde_json::from_str(reply).unwrap();
        assert_eq!(parsed.ended, [1]);
        assert_eq!(parsed.critical, [4]);
        assert_eq!(serde_json::to_string(&parsed).unwrap(), reply);
    }

    #[cfg(windows)]
    #[test]
    fn only_the_process_that_started_then_is_ended() {
        let ping = || {
            std::process::Command::new(crate::elevated::system_tool("PING.EXE"))
                .args(["-n", "30", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut child = ping();
        let pid = child.id();
        let mut system = sysinfo::System::new().unwrap();
        system.refresh_processes(
            sysinfo::ProcessesToUpdate::Some(&[sysinfo::Pid::from_u32(pid)]),
            true,
        );
        let started = system
            .process(sysinfo::Pid::from_u32(pid))
            .unwrap()
            .start_time();
        let target = |started| Target {
            pid,
            name: "PING".into(),
            started,
        };
        // Started a minute later: some other process that has its ID now.
        let later = terminate(&[target(started + 60)]);
        assert_eq!(later.gone, [pid]);
        let named = |name: &str| Target {
            pid,
            name: name.into(),
            started,
        };
        // One the system needs, by its name or by its ID, is refused.
        let refused = terminate(&[
            named("csrss"),
            Target {
                pid: 4,
                name: "PING".into(),
                started: 0,
            },
        ]);
        assert_eq!(refused.critical, [pid, 4]);
        // Running another program by now.
        assert_eq!(terminate(&[named("notepad")]).gone, [pid]);
        assert!(child.try_wait().unwrap().is_none());
        let ended = terminate(&[target(started)]);
        assert_eq!(ended.ended, [pid]);
        assert!(child.wait().is_ok());

        // When it started isn't known, any start will do.
        let mut undated = ping();
        let ended = terminate(&[Target {
            pid: undated.id(),
            name: "PING".into(),
            started: 0,
        }]);
        assert_eq!(ended.ended, [undated.id()]);
        assert!(undated.wait().is_ok());
    }
}
