//! Windows: Zephyr's elevated helpers. A few things only an administrator may do: reading the
//! CPU's temperature through a driver (cputemp.rs), and force quitting any process, a
//! service's or another user's included (quit_helper.rs). Each is done by a small helper: a
//! copy of this program, started with the helper's own argument from a Task Scheduler task
//! that runs with the highest privileges.
//!
//! Zephyr installs per user, in a folder the user (and so anything they run) can write. A task
//! that ran that copy elevated would hand administrator rights to whatever replaced it, so
//! turning a helper on asks Windows once (one UAC prompt) to copy this program into a folder
//! under Program Files only administrators can change, and to have that copy register the task
//! for itself. A helper refuses to run when its copy could be changed without administrator
//! rights. The copy stays as it was set up; Zephyr's own updates don't touch it. Setting it up
//! records the helper's `protocol` beside the copy, and a Zephyr that expects a newer one
//! leaves the old copy stopped and offers to set it up again (one prompt). Turning a helper
//! off removes its task and its copy after one prompt, and so does uninstalling Zephyr
//! (installer/hooks.nsh).
//!
//! Each helper quits once Zephyr is gone: Zephyr holds the [`ALIVE`] mutex for its whole life.

/// One elevated helper: where its copy lives and how its task runs it.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Helper {
    /// For logs: "cpu temperature".
    pub label: &'static str,
    /// The Task Scheduler task. At the library's top level: creating it in a folder of its own
    /// failed with "path not found" from schtasks /XML.
    pub task: &'static str,
    /// What the task says it does.
    pub description: &'static str,
    /// The argument that makes this program the helper instead of the app.
    pub arg: &'static str,
    /// The copy's folder under Program Files, and its name there: apart from Zephyr's so it
    /// can be stopped by name.
    pub folder: &'static str,
    pub exe: &'static str,
    /// What the helper and Zephyr agree on; raised whenever a change needs the copy set up
    /// again.
    pub protocol: u32,
}

/// Held by Zephyr for its whole life; a helper quits once it's gone.
#[cfg(windows)]
pub const ALIVE: &str = r"Local\ZephyrRunning";

/// The last line a command printed, as text. cmd writes in the console's code page, and
/// winget in UTF-16, so both are tried.
#[cfg(any(windows, test))]
fn last_line(bytes: &[u8]) -> String {
    let text = if bytes.len() >= 2 && bytes[1] == 0 {
        String::from_utf16_lossy(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or_default()
        .trim_start_matches("ERROR:")
        .trim()
        .to_string()
}

/// SYSTEM, administrators and TrustedInstaller: who may change what a helper runs.
#[cfg(any(windows, test))]
const TRUSTED: [&str; 3] = [
    "S-1-5-18",
    "S-1-5-32-544",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
];

/// Whether one access-control entry on a file or folder a helper runs from lets anyone
/// outside `TRUSTED` change it. Entries that only pass down to what's made inside don't count;
/// deny entries are ignored, so this errs towards refusing.
#[cfg(any(windows, test))]
fn lets_others_write(ace_type: u8, ace_flags: u8, mask: u32, sid: &str) -> bool {
    const INHERIT_ONLY: u8 = 0x08;
    // Write or append data (add a file or folder), delete a child, delete, change the
    // permissions or the owner, and the generic all and write rights.
    const WRITE: u32 =
        0x2 | 0x4 | 0x40 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;
    if ace_flags & INHERIT_ONLY != 0 {
        return false;
    }
    match ace_type {
        // Allowed, and allowed with a condition.
        0 | 9 => mask & WRITE != 0 && !TRUSTED.contains(&sid),
        // Denied, and its variants.
        1 | 6 | 10 | 12 => false,
        // Object-specific allows have no place on files; anything else is unknown.
        _ => true,
    }
}

/// A helper's task: at sign-in and whenever Zephyr starts it, as `user` with the highest
/// privileges, on battery too, for as long as it runs, one copy at a time. From XML, since
/// schtasks' own flags can't lift the defaults that would stop it: on battery, and after three
/// days of running.
#[cfg(any(windows, test))]
fn task_xml(user: &str, command: &str, description: &str, arguments: &str) -> String {
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>{description}</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        user = escape(user),
        command = escape(command),
        description = escape(description),
        arguments = escape(arguments),
    )
}

#[cfg(windows)]
mod imp {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        SHGetKnownFolderPath, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, PCWSTR, PWSTR};

    use super::{ALIVE, Helper};

    /// With a helper's argument: registers the task for the copy this runs from.
    const INSTALL_ARG: &str = "--install";
    /// With a helper's argument, from the uninstaller: removes the task and the copy, as
    /// turning the helper off does.
    const REMOVE_ARG: &str = "--remove";
    /// The copy's protocol, written by the copy as it registers its task.
    const PROTOCOL_FILE: &str = "protocol";
    /// What setting it up printed, beside the copy, where only administrators can write.
    const SETUP_LOG: &str = "setup.log";

    /// Program Files, from the system's own record rather than an environment variable the
    /// user could set.
    pub fn program_files() -> Option<PathBuf> {
        // SAFETY: the returned string is copied, then freed as the call requires.
        unsafe {
            let path =
                SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG(0), None).ok()?;
            let text = path.to_string().ok();
            CoTaskMemFree(Some(path.0 as *const _));
            text.map(PathBuf::from)
        }
    }

    /// A program in System32, by its full path, so a same-named one elsewhere on the path
    /// can't stand in for it when run as administrator.
    pub fn system_tool(name: &str) -> String {
        let mut buffer = [0u16; 260];
        // SAFETY: the buffer's length is passed with it.
        let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
        let dir = String::from_utf16_lossy(&buffer[..length.min(buffer.len())]);
        let dir = if dir.is_empty() {
            r"C:\Windows\System32"
        } else {
            &dir
        };
        format!(r"{dir}\{name}")
    }

    pub fn same_path(a: &Path, b: &Path) -> bool {
        a.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    }

    /// Run first in a helper: frees it from a console (dev builds are console programs, so
    /// the task opens a terminal window for them; release builds have none), and has libraries
    /// it loads later come from System32 only.
    pub fn detach() {
        // SAFETY: detaching from a console this process may or may not have.
        unsafe {
            let _ = windows::Win32::System::Console::FreeConsole();
            let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        }
    }

    /// Whether Zephyr is running: it holds [`ALIVE`] for its whole life.
    pub fn zephyr_running() -> bool {
        // SAFETY: a handle opened by name and closed at once.
        unsafe {
            OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(ALIVE))
                .map(|handle| {
                    let _ = CloseHandle(handle);
                })
                .is_ok()
        }
    }

    /// Marks Zephyr as running for its helpers, for the life of the process.
    pub fn mark_running() {
        // SAFETY: a named mutex owned for the life of the process; its handle is never closed.
        unsafe {
            let _ =
                windows::Win32::System::Threading::CreateMutexW(None, true, &HSTRING::from(ALIVE));
        }
    }

    /// Whether `path` can only be changed, and is owned, by SYSTEM, administrators or
    /// TrustedInstaller.
    fn admin_only(path: &Path) -> bool {
        let mut owner = PSID::default();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the owner and list point into the descriptor, which is freed last; each
        // entry is read as the type its header names.
        unsafe {
            if GetNamedSecurityInfoW(
                &HSTRING::from(path.as_os_str()),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                Some(&mut owner),
                None,
                Some(&mut dacl),
                None,
                &mut descriptor,
            ) != ERROR_SUCCESS
            {
                return false;
            }
            // No list at all lets everyone in.
            let safe = !dacl.is_null()
                && sid_string(owner).is_some_and(|sid| super::TRUSTED.contains(&sid.as_str()))
                && (0..u32::from((*dacl).AceCount)).all(|index| {
                    let mut ace = std::ptr::null_mut();
                    if GetAce(dacl, index, &mut ace).is_err() {
                        return false;
                    }
                    let header = *ace.cast::<ACE_HEADER>();
                    // Allowed entries (with a condition or not) end in the SID; the others
                    // are judged by type alone.
                    let sid = if matches!(header.AceType, 0 | 9) {
                        let allowed = ace.cast::<ACCESS_ALLOWED_ACE>();
                        sid_string(PSID(std::ptr::addr_of_mut!((*allowed).SidStart).cast()))
                    } else {
                        Some(String::new())
                    };
                    let mask = (*ace.cast::<ACCESS_ALLOWED_ACE>()).Mask;
                    sid.is_some_and(|sid| {
                        !super::lets_others_write(header.AceType, header.AceFlags, mask, &sid)
                    })
                });
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
            safe
        }
    }

    pub fn sid_string(sid: PSID) -> Option<String> {
        let mut text = PWSTR::null();
        // SAFETY: a valid SID; the string is copied and freed.
        unsafe {
            ConvertSidToStringSidW(sid, &mut text).ok()?;
            let result = text.to_string().ok();
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            result
        }
    }

    /// Makes a named object with the security an SDDL string describes: `make` gets the
    /// attributes, and the descriptor is freed once it returns. None when `sddl` doesn't parse.
    pub fn with_security<T>(sddl: &str, make: impl FnOnce(&SECURITY_ATTRIBUTES) -> T) -> Option<T> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the descriptor is made here and freed once `make` is done with it.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(sddl),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .ok()?;
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let made = make(&attributes);
        // SAFETY: the descriptor from above, which nothing holds any more.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        }
        Some(made)
    }

    /// Whether `path` and the folder it's in are both `admin_only`, logging which isn't.
    pub fn locked_down(path: &Path, label: &str) -> bool {
        let checks = [Some(path), path.parent()];
        checks.into_iter().flatten().all(|path| {
            let safe = admin_only(path);
            if !safe {
                log::error!(
                    "{label} helper: {} can be changed without administrator rights",
                    path.display()
                );
            }
            safe
        })
    }

    /// Runs `command` through cmd as administrator, after Windows asks, and waits for it. On
    /// failure, says why from the last line of `log` when there is one.
    fn elevated(
        command: &str,
        log: Option<&Path>,
        failed: &str,
        label: &str,
    ) -> Result<(), String> {
        // /d: no AutoRun commands from the user's registry.
        let parameters = HSTRING::from(format!("/d /c {command}"));
        let verb = HSTRING::from("runas");
        let file = HSTRING::from(system_tool("cmd.exe"));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        // SAFETY: the strings outlive the call; the process handle is waited on and closed.
        unsafe {
            ShellExecuteExW(&mut info)
                .map_err(|_| "Windows didn't get permission to set it up.".to_string())?;
            if info.hProcess.is_invalid() {
                return Ok(());
            }
            WaitForSingleObject(info.hProcess, INFINITE);
            let mut code = 0u32;
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
            if code != 0 {
                let output = log
                    .and_then(|log| std::fs::read(log).ok())
                    .unwrap_or_default();
                let reason = super::last_line(&output);
                log::error!("{label}: {failed} ({code}): {reason}");
                return Err(if reason.is_empty() {
                    format!("{failed} (code {code}).")
                } else {
                    format!("{failed}: {reason}")
                });
            }
        }
        Ok(())
    }

    impl Helper {
        pub fn dir(&self) -> Option<PathBuf> {
            Some(program_files()?.join(self.folder))
        }

        /// Where the helper's copy is, set up or not.
        pub fn copy(&self) -> Option<PathBuf> {
            Some(self.dir()?.join(self.exe))
        }

        /// Whether the copy is set up for this Zephyr's protocol. A copy from before the
        /// protocol was recorded counts as outdated.
        pub fn current(&self) -> bool {
            self.dir()
                .and_then(|dir| std::fs::read_to_string(dir.join(PROTOCOL_FILE)).ok())
                .and_then(|text| text.trim().parse::<u32>().ok())
                .is_some_and(|protocol| protocol >= self.protocol)
        }

        /// Whether a copy is there at all, current or not.
        pub fn installed(&self) -> bool {
            self.dir().is_some_and(|dir| dir.exists())
        }

        /// Starts the helper through its task. Needs no prompt: the task was set up with
        /// permission when the helper was turned on. A helper already running stays the only
        /// one.
        pub fn run_task(&self) {
            let _ = crate::util::hidden_command(system_tool("schtasks.exe"))
                .args(["/Run", "/TN", self.task])
                .output();
        }

        /// One prompt puts the helper's copy in place and has it register its task, which
        /// starts it. `install` runs first, as administrator, when given.
        pub fn set_up(&self, install: Option<&str>) -> Result<(), String> {
            let exe = std::env::current_exe().map_err(|err| err.to_string())?;
            let dir = self.dir().ok_or("Couldn't find Program Files.")?;
            elevated(
                &self.setup_command(&exe, &dir, install),
                Some(&dir.join(SETUP_LOG)),
                "Setting it up failed",
                self.label,
            )
        }

        /// What runs as administrator to set the helper up: stop a helper already running,
        /// make its folder afresh with only SYSTEM and administrators able to change it (and
        /// owning it), run `install` when given, copy `exe` in, and have the copy register its
        /// task. The task's definition is written there by the copy, so nothing outside the
        /// folder can swap it. What's printed goes to the folder's log.
        pub fn setup_command(&self, exe: &Path, dir: &Path, install: Option<&str>) -> String {
            let taskkill = system_tool("taskkill.exe");
            let ping = system_tool("PING.EXE");
            let icacls = system_tool("icacls.exe");
            let dir = dir.display();
            let (exe_name, arg) = (self.exe, self.arg);
            let helper = format!(r"{dir}\{exe_name}");
            let install = install
                .map(|step| format!("{step} && "))
                .unwrap_or_default();
            // Wrapped in parentheses so cmd keeps the quotes; the icacls grants are quoted so
            // their parentheses don't end it.
            format!(
                "(\"{taskkill}\" /F /IM {exe_name} >nul 2>&1 && \"{ping}\" -n 2 127.0.0.1 >nul \
                 & (if exist \"{dir}\" rmdir /S /Q \"{dir}\") \
                 & mkdir \"{dir}\" && \"{icacls}\" \"{dir}\" /inheritance:r /grant:r \
                 \"*S-1-5-18:(OI)(CI)F\" \"*S-1-5-32-544:(OI)(CI)F\" \"*S-1-5-32-545:(OI)(CI)RX\" >nul \
                 && ({install}copy /Y \"{exe}\" \"{helper}\" >nul \
                 && \"{icacls}\" \"{dir}\" /setowner *S-1-5-32-544 /T /C >nul \
                 && \"{helper}\" {arg} {INSTALL_ARG}) > \"{dir}\\{SETUP_LOG}\" 2>&1)",
                exe = exe.display(),
            )
        }

        /// One prompt stops the helper and removes its task and its copy. Fails only when the
        /// task or the folder is still there afterwards.
        pub fn remove(&self) -> Result<(), String> {
            let dir = self.dir().ok_or("Couldn't find Program Files.")?;
            let taskkill = system_tool("taskkill.exe");
            let ping = system_tool("PING.EXE");
            let schtasks = system_tool("schtasks.exe");
            let dir = dir.display();
            let (exe, task) = (self.exe, self.task);
            elevated(
                &format!(
                    "(\"{taskkill}\" /F /IM {exe} >nul 2>&1 && \"{ping}\" -n 2 127.0.0.1 >nul \
                     & \"{schtasks}\" /Delete /F /TN \"{task}\" >nul 2>&1 \
                     & (if exist \"{dir}\" rmdir /S /Q \"{dir}\") \
                     & \"{schtasks}\" /Query /TN \"{task}\" >nul 2>&1 && exit 1 \
                     || if exist \"{dir}\" (exit 2) else (exit 0))"
                ),
                None,
                "Turning it off failed",
                self.label,
            )
        }

        /// Run first in the helper: with `--install` registers its task, with `--remove`
        /// runs `remove` (from the uninstaller). Either way the process should end after, and
        /// on failure it does with the reason printed. Says whether it was one of those.
        pub fn setup_step(&self, remove: impl FnOnce() -> Result<(), String>) -> bool {
            let result = if std::env::args().any(|arg| arg == INSTALL_ARG) {
                self.install()
            } else if std::env::args().any(|arg| arg == REMOVE_ARG) {
                remove()
            } else {
                return false;
            };
            if let Err(reason) = result {
                println!("{reason}");
                std::process::exit(1);
            }
            true
        }

        /// Whether this process is the helper's own copy, in its protected folder, so it may
        /// act as administrator.
        pub fn trusted(&self) -> bool {
            let (Ok(exe), Some(copy)) = (std::env::current_exe(), self.copy()) else {
                return false;
            };
            same_path(&exe, &copy) && locked_down(&exe, self.label)
        }

        /// Quits this helper once Zephyr is gone, after a grace period for it to start (the
        /// task also runs at sign-in, maybe before Zephyr does).
        pub fn quit_with_zephyr(&self) {
            std::thread::spawn(|| {
                let started = Instant::now();
                loop {
                    std::thread::sleep(Duration::from_secs(5));
                    if !zephyr_running() && started.elapsed() > Duration::from_secs(15) {
                        std::process::exit(0);
                    }
                }
            });
        }

        /// Run as administrator from the helper's folder: registers the task for this copy and
        /// starts it. The definition is written in the folder, which only administrators can
        /// change, and removed once registered.
        fn install(&self) -> Result<(), String> {
            let exe = std::env::current_exe().map_err(|err| err.to_string())?;
            let dir = self.dir().ok_or("Couldn't find Program Files.")?;
            if !same_path(&exe, &dir.join(self.exe)) || !admin_only(&dir) || !admin_only(&exe) {
                return Err("The helper isn't in its own protected folder.".into());
            }
            let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
                (Ok(domain), Ok(name)) => format!("{domain}\\{name}"),
                (_, Ok(name)) => name,
                _ => return Err("Couldn't tell which user to set it up for.".into()),
            };
            let xml = super::task_xml(
                &user,
                &exe.display().to_string(),
                self.description,
                self.arg,
            );
            // UTF-16 with a byte-order mark, as the declaration says.
            let mut bytes = vec![0xFF, 0xFE];
            bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
            let definition = dir.join("task.xml");
            std::fs::write(&definition, bytes).map_err(|err| err.to_string())?;
            let schtasks = system_tool("schtasks.exe");
            let created = crate::util::hidden_command(&schtasks)
                .args(["/Create", "/F", "/TN", self.task, "/XML"])
                .arg(&definition)
                .status();
            let _ = std::fs::remove_file(&definition);
            if !created.is_ok_and(|status| status.success()) {
                return Err("Windows didn't register the helper's task.".into());
            }
            // Read by Zephyr, which can't run this copy to ask.
            std::fs::write(dir.join(PROTOCOL_FILE), self.protocol.to_string())
                .map_err(|err| err.to_string())?;
            let _ = crate::util::hidden_command(&schtasks)
                .args(["/Run", "/TN", self.task])
                .status();
            Ok(())
        }
    }
}

#[cfg(windows)]
pub use imp::{
    detach, locked_down, mark_running, program_files, same_path, sid_string, system_tool,
    with_security, zephyr_running,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_line_takes_the_last_said() {
        let utf16 =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let cases: [(Vec<u8>, &str); 5] = [
            (Vec::new(), ""),
            (b"one\r\ntwo\r\n\r\n".to_vec(), "two"),
            (
                b"ERROR: Access is denied.\r\n".to_vec(),
                "Access is denied.",
            ),
            (utf16("Found PawnIO\r\n  Installed  \r\n"), "Installed"),
            (b"  \r\n \n".to_vec(), ""),
        ];
        for (bytes, line) in cases {
            assert_eq!(last_line(&bytes), line);
        }
    }

    #[test]
    fn only_trusted_accounts_may_write() {
        const USERS: &str = "S-1-5-32-545";
        const ME: &str = "S-1-5-21-1-2-3-1001";
        let read_execute = 0x1200A9;
        let full = 0x1F01FF;
        let cases = [
            (0, 0, full, "S-1-5-18", false),
            (0, 0, full, "S-1-5-32-544", false),
            (0, 0, full, TRUSTED[2], false),
            (0, 0, read_execute, USERS, false),
            (0, 0, full, ME, true),
            (0, 0, 0x2, USERS, true),
            (0, 0, 0x4_0000, ME, true),
            (0, 0, 0x4000_0000, USERS, true),
            // Passed down only, as CREATOR OWNER's is.
            (0, 0x08 | 0x03, 0x1000_0000, "S-1-3-0", false),
            (9, 0, full, ME, true),
            (1, 0, full, ME, false),
            (5, 0, read_execute, USERS, true),
        ];
        for (ace_type, flags, mask, sid, unsafe_) in cases {
            assert_eq!(
                lets_others_write(ace_type, flags, mask, sid),
                unsafe_,
                "{ace_type} {flags:#x} {mask:#x} {sid}"
            );
        }
    }

    #[test]
    fn task_xml_escapes_and_runs_the_helper() {
        let xml = task_xml(
            r#"PC\a&b"#,
            r"C:\Program Files\Zephyr CPU Temperature\zephyr-cpu-temperature.exe",
            "Reads <it>",
            "--cpu-temp-helper",
        );
        assert!(xml.contains("<UserId>PC\\a&amp;b</UserId>"));
        assert!(xml.contains(
            r"<Command>C:\Program Files\Zephyr CPU Temperature\zephyr-cpu-temperature.exe</Command>"
        ));
        assert!(xml.contains("<Description>Reads &lt;it&gt;</Description>"));
        assert!(xml.contains("<Arguments>--cpu-temp-helper</Arguments>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
    }
}
