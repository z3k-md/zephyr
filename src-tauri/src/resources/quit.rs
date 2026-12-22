//! Quitting, force quitting and relaunching what the Resources view lists, and which
//! processes the system can't do without.

#[cfg(any(windows, test))]
use std::collections::{HashMap, HashSet};
#[cfg(any(windows, test))]
use std::path::Path;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind, Users};

use super::Identity;

/// Processes whose force quit would take the system down with them.
#[cfg(target_os = "macos")]
const PROTECTED: &[&str] = &["kernel_task", "launchd", "WindowServer", "loginwindow"];
#[cfg(windows)]
const PROTECTED: &[&str] = &[
    "system", "csrss", "wininit", "winlogon", "lsass", "smss", "services", "dwm",
];
#[cfg(not(any(target_os = "macos", windows)))]
const PROTECTED: &[&str] = &["init", "systemd"];

/// Whether `name` (a row's, or a program's without ".exe") is one force quit refuses.
pub(crate) fn protected(name: &str) -> bool {
    PROTECTED
        .iter()
        .any(|protected| protected.eq_ignore_ascii_case(name))
}

/// Apps that are relaunched rather than quit for good.
const RELAUNCHED: &[&str] = &["Finder", "Dock", "explorer"];

/// Whether `name` (a row's) is one relaunched rather than quit for good.
pub(super) fn relaunched(name: &str) -> bool {
    RELAUNCHED
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
}

/// Quits every process in a group, and says how many it ended (or asked to quit). Asked
/// politely, apps get the chance to save: macOS asks the app to quit the way the Dock does,
/// Windows closes its windows, and other processes get SIGTERM. A force quit ends them at
/// once. On Windows it takes the whole app down: the processes it started from its own folder
/// too (an Electron app's helpers, a tray app's workers), and what Windows keeps from Zephyr
/// goes to the force quit helper when `helper` (the setting) is on (quit_helper.rs).
pub fn quit(name: &str, pids: &[u32], force: bool, helper: bool) -> Result<usize, String> {
    #[cfg(windows)]
    if force {
        return force_quit(name, pids, helper);
    }
    #[cfg(not(windows))]
    let _ = helper;
    // The page's list can be a tick old, and an ended process's pid can be handed to another
    // since, so only the processes that are still `name` are acted on. That also makes the
    // protected check below hold for what actually runs, not just what the page called it.
    let pids = still_named(name, pids);
    if pids.is_empty() {
        return Err(format!("{name} isn't running any more"));
    }
    // A Windows force quit went to `force_quit` above.
    #[cfg(not(windows))]
    if force && protected(name) {
        return Err(refused(name));
    }
    let targets = polite_targets(&pids, force);
    let mut failed = 0;
    for pid in &targets {
        if !quit_one(*pid, force) {
            failed += 1;
        }
    }
    if failed == targets.len() && !targets.is_empty() {
        return Err(if cfg!(windows) {
            format!("{name} has no window to close. Force quit ends it.")
        } else if force {
            format!("Couldn't force quit {name}; it may need administrator rights")
        } else {
            format!("{name} didn't quit. Force quit ends it.")
        });
    }
    Ok(targets.len() - failed)
}

/// Windows: ends a row's processes and everything they started from the app's folder, all at
/// once, handing what Windows refuses to the helper when it's on.
#[cfg(windows)]
fn force_quit(name: &str, pids: &[u32], on: bool) -> Result<usize, String> {
    use crate::quit_helper;
    // Only what still runs `name`, as above, so the protected check holds for what runs.
    // Zephyr itself, when it's among them, goes once everything else has.
    let me = std::process::id();
    let (own, targets): (Vec<_>, Vec<_>) = force_targets(name, pids)
        .into_iter()
        .partition(|target| target.pid == me);
    if targets.is_empty() && own.is_empty() {
        return Err(format!("{name} isn't running any more"));
    }
    if protected(name) {
        return Err(refused(name));
    }
    let mut result = quit_helper::terminate(&targets);
    let helper = if quit_helper::available(on) {
        Helper::Ready
    } else if on {
        Helper::NeedsSetup
    } else {
        Helper::Off
    };
    let mut failed = None;
    if !result.denied.is_empty() && helper == Helper::Ready {
        match quit_helper::ask(&result.denied) {
            Ok(more) => {
                result.ended.extend(more.ended);
                result.critical.extend(more.critical);
                result.gone.extend(more.gone);
                result.denied = more.denied;
            }
            Err(err) => {
                log::error!("force quit: {err}");
                failed = Some(err);
            }
        }
    }
    if !own.is_empty() {
        result.ended.extend(quit_helper::terminate(&own).ended);
    }
    force_outcome(
        name,
        result.ended.len(),
        result.denied.len(),
        !result.critical.is_empty(),
        helper,
        failed,
    )
}

fn refused(name: &str) -> String {
    format!("{name} keeps the system running, so it can't be force quit")
}

/// The force quit helper, as a force quit finds it.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Helper {
    /// "Force quit any process" is off.
    Off,
    /// It's on, but the helper's copy is missing or outdated.
    NeedsSetup,
    Ready,
}

/// What a force quit says: how many processes ended, or why some are still running.
#[cfg(any(windows, test))]
fn force_outcome(
    name: &str,
    ended: usize,
    denied: usize,
    critical: bool,
    helper: Helper,
    failed: Option<String>,
) -> Result<usize, String> {
    if denied == 0 {
        return match (ended, critical) {
            (0, true) => Err(refused(name)),
            (0, false) => Err(format!("{name} isn't running any more")),
            _ => Ok(ended),
        };
    }
    let some = if ended > 0 {
        format!("Ended {ended} of {name}'s processes, but {denied} more")
    } else {
        name.to_string()
    };
    let plural = ended > 0 && denied != 1;
    let (it, runs, needs, is) = if plural {
        ("them", "run", "need", "are")
    } else {
        ("it", "runs", "needs", "is")
    };
    Err(match (helper, failed) {
        (_, Some(err)) => {
            format!("{some} {needs} administrator rights, and the force quit helper failed: {err}")
        }
        (Helper::Ready, None) if ended > 0 => {
            format!("{some} {is} protected by Windows, even from administrators.")
        }
        (Helper::Ready, None) => format!("Windows protects {name}, even from administrators."),
        (Helper::NeedsSetup, None) => format!(
            "{some} {runs} as administrator or another user. Choose \"Set up again\" under \
             \"Force quit any process\" in Settings › Resources to end {it}."
        ),
        (Helper::Off, None) => format!(
            "{some} {runs} as administrator or another user. Turn on \"Force quit any \
             process\" in Settings › Resources to end {it}."
        ),
    })
}

/// Windows: the row's processes that still run `name`, and those they started (and those
/// started in turn) whose program is in that process's own folder. Apps they launched from
/// elsewhere are left alone, and so is everything under Windows' own folder, so force quitting
/// Explorer or a shell ends only that. A folder many programs share (Downloads, a drive's
/// root) isn't an app's, so a program run from one ends alone.
#[cfg(windows)]
fn force_targets(name: &str, pids: &[u32]) -> Vec<crate::quit_helper::Target> {
    let Ok(mut system) = System::new() else {
        return Vec::new();
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    let asked: HashSet<u32> = pids.iter().copied().collect();
    let procs: Vec<Proc> = system
        .processes()
        .iter()
        .map(|(pid, process)| Proc {
            pid: pid.as_u32(),
            parent: process.parent().map(Pid::as_u32),
            exe: process.exe().map(Path::to_path_buf),
            started: process.start_time(),
            file: process.name().to_string_lossy().into_owned(),
            listed: asked
                .contains(&pid.as_u32())
                .then(|| Identity::of(process, None))
                .flatten()
                .map(|identity| identity.name),
        })
        .collect();
    let windows = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| r"C:\Windows".into());
    choose(name, pids, &procs, &windows, &shared_folders())
}

/// A running process, as force quit follows it down to what it started.
#[cfg(any(windows, test))]
struct Proc {
    pid: u32,
    parent: Option<u32>,
    exe: Option<std::path::PathBuf>,
    /// Seconds since 1970.
    started: u64,
    /// Its program's file name ("MetaTFT.exe").
    file: String,
    /// The row it lists under, read only for the processes asked about.
    listed: Option<String>,
}

/// The work of `force_targets` over a read of the running processes.
#[cfg(any(windows, test))]
fn choose(
    name: &str,
    pids: &[u32],
    procs: &[Proc],
    windows: &Path,
    shared: &[std::path::PathBuf],
) -> Vec<crate::quit_helper::Target> {
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|proc| (proc.pid, proc)).collect();
    let roots: Vec<&Proc> = pids
        .iter()
        .filter_map(|pid| by_pid.get(pid).copied())
        .filter(|proc| {
            proc.listed
                .as_ref()
                .is_some_and(|listed| listed.eq_ignore_ascii_case(name))
        })
        .collect();
    let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
    for proc in procs {
        if let Some(parent) = proc.parent {
            children.entry(parent).or_default().push(proc);
        }
    }
    let mut chosen = roots.clone();
    let mut seen: HashSet<u32> = roots.iter().map(|proc| proc.pid).collect();
    // Each root with its own folder, which its descendants carry down.
    let mut frontier: Vec<(&Proc, &Path)> = roots
        .iter()
        .filter_map(|root| {
            let folder = root.exe.as_deref()?.parent()?;
            own_folder(folder, windows, shared).then_some((*root, folder))
        })
        .collect();
    while let Some((parent, folder)) = frontier.pop() {
        for child in children.get(&parent.pid).into_iter().flatten() {
            // A parent's ID can be reused: a process older than its "parent" isn't its.
            if child.started < parent.started || !seen.insert(child.pid) {
                continue;
            }
            if child
                .exe
                .as_deref()
                .is_some_and(|exe| same_or_inside(exe, folder) && !same_or_inside(exe, windows))
            {
                chosen.push(child);
                frontier.push((child, folder));
            }
        }
    }
    chosen
        .into_iter()
        .map(|proc| crate::quit_helper::Target {
            pid: proc.pid,
            name: crate::util::program_name(&proc.file).to_string(),
            started: proc.started,
        })
        .collect()
}

/// Folders many programs share, so being in one doesn't make two programs one app's.
#[cfg(windows)]
fn shared_folders() -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;

    use windows::Win32::UI::Shell::{
        FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_ProgramData, FOLDERID_ProgramFiles,
        FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_Public,
        FOLDERID_RoamingAppData,
    };

    use crate::util::known_folder;

    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    // From the system's own record where it keeps one, rather than variables anyone can set.
    let home = known_folder(&FOLDERID_Profile);
    let local = known_folder(&FOLDERID_LocalAppData);
    let mut folders: Vec<PathBuf> = [
        home.clone(),
        known_folder(&FOLDERID_Public),
        env("TEMP"),
        env("TMP"),
        known_folder(&FOLDERID_RoamingAppData),
        local.clone(),
        known_folder(&FOLDERID_ProgramData),
        known_folder(&FOLDERID_ProgramFiles),
        known_folder(&FOLDERID_ProgramFilesX86),
        known_folder(&FOLDERID_ProgramFilesX64),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let Some(home) = home {
        for folder in ["Downloads", "Desktop", "Documents"] {
            folders.push(home.join(folder));
        }
    }
    if let Some(local) = local {
        folders.push(local.join("Programs"));
        folders.push(local.join("Temp"));
    }
    if let Some(drive) = std::env::var_os("SystemDrive") {
        folders.push(PathBuf::from(format!(r"{}\Users", drive.to_string_lossy())));
    }
    folders
}

/// Whether `folder` is one program's own: not under Windows' folder (whose programs start one
/// another), not a drive's root, and not one of the `shared` ones.
#[cfg(any(windows, test))]
fn own_folder(folder: &Path, windows: &Path, shared: &[std::path::PathBuf]) -> bool {
    let root = !folder
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .contains(['\\', '/']);
    !root
        && !same_or_inside(folder, windows)
        && !shared
            .iter()
            .any(|shared| same_or_inside(folder, shared) && same_or_inside(shared, folder))
}

/// Whether `path` is `folder` or inside it, ignoring case as Windows does.
#[cfg(any(windows, test))]
fn same_or_inside(path: &Path, folder: &Path) -> bool {
    let path = path.to_string_lossy().to_lowercase();
    let folder = folder.to_string_lossy().to_lowercase();
    let folder = folder.trim_end_matches(['\\', '/']);
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
}

/// Finder and the Dock come back on their own once quit; Explorer is started again.
pub fn relaunch(name: &str, pids: &[u32]) -> Result<(), String> {
    if !relaunched(name) {
        return Err(format!("{name} isn't one Zephyr relaunches"));
    }
    #[cfg(unix)]
    for pid in still_named(name, pids) {
        // SAFETY: kill only signals the pid; launchd starts Finder and the Dock again.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    }
    #[cfg(windows)]
    {
        // Explorer runs from Windows' own folder, so this ends only its own processes.
        crate::quit_helper::terminate(&force_targets(name, pids));
        std::thread::sleep(std::time::Duration::from_millis(500));
        crate::util::spawn_detached(&mut std::process::Command::new("explorer.exe"))
            .map_err(|err| format!("Couldn't start Explorer again: {err}"))?;
    }
    Ok(())
}

/// The processes among `pids` that, read afresh, still belong to the row called `name`.
fn still_named(name: &str, pids: &[u32]) -> Vec<u32> {
    let asked: Vec<Pid> = pids.iter().map(|pid| Pid::from_u32(*pid)).collect();
    let Ok(mut system) = System::new() else {
        return Vec::new();
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&asked),
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    let users = Users::new().ok();
    pids.iter()
        .copied()
        .filter(|pid| {
            system
                .process(Pid::from_u32(*pid))
                .and_then(|process| Identity::of(process, users.as_ref()))
                .is_some_and(|identity| identity.name.eq_ignore_ascii_case(name))
        })
        .collect()
}

/// macOS: a polite quit asks only the app itself, which closes its own helpers once it has
/// had the chance to save; signalling the helpers too would crash them out from under it.
#[cfg(target_os = "macos")]
fn polite_targets(pids: &[u32], force: bool) -> Vec<u32> {
    use objc2_app_kit::NSRunningApplication;
    if force {
        return pids.to_vec();
    }
    // Called off the main thread, which has no pool to drain what AppKit autoreleases.
    let apps: Vec<u32> = objc2::rc::autoreleasepool(|_| {
        pids.iter()
            .copied()
            .filter(|pid| {
                NSRunningApplication::runningApplicationWithProcessIdentifier(*pid as i32).is_some()
            })
            .collect()
    });
    if apps.is_empty() { pids.to_vec() } else { apps }
}

#[cfg(not(target_os = "macos"))]
fn polite_targets(pids: &[u32], _force: bool) -> Vec<u32> {
    pids.to_vec()
}

#[cfg(target_os = "macos")]
fn quit_one(pid: u32, force: bool) -> bool {
    use objc2_app_kit::NSRunningApplication;
    let asked = objc2::rc::autoreleasepool(|_| {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32).map(|app| {
            if force {
                app.forceTerminate()
            } else {
                app.terminate()
            }
        })
    });
    if let Some(done) = asked {
        return done;
    }
    // SAFETY: kill only signals the pid; no memory is involved.
    unsafe {
        libc::kill(
            pid as libc::pid_t,
            if force { libc::SIGKILL } else { libc::SIGTERM },
        ) == 0
    }
}

/// Windows: asking politely closes the program's windows, as their close buttons would. A
/// force quit never comes here: `quit` hands it to `force_quit`.
#[cfg(windows)]
fn quit_one(pid: u32, _force: bool) -> bool {
    crate::running::close_process_windows(pid)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn quit_one(pid: u32, force: bool) -> bool {
    // SAFETY: kill only signals the pid.
    unsafe {
        libc::kill(
            pid as libc::pid_t,
            if force { libc::SIGKILL } else { libc::SIGTERM },
        ) == 0
    }
}

/// Brings an app's windows to the front. False when it has none to show.
#[cfg(target_os = "macos")]
pub fn switch_to(pids: &[u32]) -> bool {
    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
    objc2::rc::autoreleasepool(|_| {
        pids.iter().any(|pid| {
            NSRunningApplication::runningApplicationWithProcessIdentifier(*pid as i32).is_some_and(
                |app| app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows),
            )
        })
    })
}

#[cfg(windows)]
pub fn switch_to(pids: &[u32]) -> bool {
    pids.iter().any(|pid| crate::running::focus_process(*pid))
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn switch_to(_pids: &[u32]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn shared_folders_are_the_profile_temp_app_data_and_program_folders() {
        use std::path::PathBuf;
        // On a machine nobody has redirected, the variables and the system's record agree.
        let env = |name: &str| PathBuf::from(std::env::var_os(name).unwrap());
        let home = env("USERPROFILE");
        let local = env("LOCALAPPDATA");
        let drive = env("SystemDrive");
        assert_eq!(
            shared_folders(),
            [
                home.clone(),
                env("PUBLIC"),
                env("TEMP"),
                env("TMP"),
                env("APPDATA"),
                local.clone(),
                env("ProgramData"),
                env("ProgramFiles"),
                env("ProgramFiles(x86)"),
                env("ProgramW6432"),
                home.join("Downloads"),
                home.join("Desktop"),
                home.join("Documents"),
                local.join("Programs"),
                local.join("Temp"),
                PathBuf::from(format!(r"{}\Users", drive.display())),
            ]
        );
    }

    #[test]
    fn a_force_quit_says_what_ended_and_what_to_do_about_the_rest() {
        let say = |ended, denied, critical, helper, failed: Option<&str>| {
            force_outcome(
                "MetaTFT",
                ended,
                denied,
                critical,
                helper,
                failed.map(str::to_string),
            )
        };
        assert_eq!(say(13, 0, false, Helper::Off, None), Ok(13));
        // Some were left alone for the system's sake, but the app itself ended.
        assert_eq!(say(2, 0, true, Helper::Off, None), Ok(2));
        assert_eq!(
            say(0, 0, true, Helper::Off, None),
            Err("MetaTFT keeps the system running, so it can't be force quit".into())
        );
        assert_eq!(
            say(0, 0, false, Helper::Off, None),
            Err("MetaTFT isn't running any more".into())
        );
        assert_eq!(
            say(0, 3, false, Helper::Off, None),
            Err(
                "MetaTFT runs as administrator or another user. Turn on \"Force quit any \
                 process\" in Settings › Resources to end it."
                    .into()
            )
        );
        assert_eq!(
            say(2, 3, false, Helper::Off, None),
            Err(
                "Ended 2 of MetaTFT's processes, but 3 more run as administrator or another \
                 user. Turn on \"Force quit any process\" in Settings › Resources to end them."
                    .into()
            )
        );
        // On, but the helper's copy is outdated.
        assert_eq!(
            say(2, 3, false, Helper::NeedsSetup, None),
            Err(
                "Ended 2 of MetaTFT's processes, but 3 more run as administrator or another \
                 user. Choose \"Set up again\" under \"Force quit any process\" in Settings › \
                 Resources to end them."
                    .into()
            )
        );
        assert_eq!(
            say(0, 1, false, Helper::NeedsSetup, None),
            Err(
                "MetaTFT runs as administrator or another user. Choose \"Set up again\" under \
                 \"Force quit any process\" in Settings › Resources to end it."
                    .into()
            )
        );
        assert_eq!(
            say(2, 1, false, Helper::Ready, None),
            Err(
                "Ended 2 of MetaTFT's processes, but 1 more is protected by Windows, even \
                 from administrators."
                    .into()
            )
        );
        assert_eq!(
            say(0, 1, false, Helper::Ready, None),
            Err("Windows protects MetaTFT, even from administrators.".into())
        );
        assert_eq!(
            say(0, 1, false, Helper::Ready, Some("it didn't start")),
            Err(
                "MetaTFT needs administrator rights, and the force quit helper failed: it \
                 didn't start"
                    .into()
            )
        );
    }

    #[test]
    fn the_app_folder_holds_what_it_contains_and_nothing_beside_it() {
        let folder = Path::new(r"C:\Users\me\AppData\Local\Programs\MetaTFT Standalone");
        let inside = |path: &str| same_or_inside(Path::new(path), folder);
        assert!(inside(
            r"C:\Users\me\AppData\Local\Programs\MetaTFT Standalone\MetaTFT.exe"
        ));
        assert!(inside(
            r"c:\users\me\appdata\local\programs\metatft standalone\resources\helper.exe"
        ));
        assert!(inside(
            r"C:\Users\me\AppData\Local\Programs\MetaTFT Standalone"
        ));
        assert!(!inside(
            r"C:\Users\me\AppData\Local\Programs\MetaTFT Standalone Beta\MetaTFT.exe"
        ));
        assert!(!inside(r"C:\Windows\System32\cmd.exe"));
        assert!(same_or_inside(
            Path::new(r"C:\Windows\System32"),
            Path::new(r"C:\Windows\")
        ));
    }

    #[test]
    fn only_a_folder_of_its_own_takes_its_children_down() {
        let windows = Path::new(r"C:\Windows");
        let shared = [
            std::path::PathBuf::from(r"C:\Users\me\Downloads"),
            std::path::PathBuf::from(r"C:\Program Files"),
        ];
        let own = |folder: &str| own_folder(Path::new(folder), windows, &shared);
        assert!(own(
            r"C:\Users\me\AppData\Local\Programs\MetaTFT Standalone"
        ));
        assert!(own(r"C:\Program Files\Mozilla Firefox"));
        assert!(own(r"C:\Users\me\Downloads\some-app"));
        assert!(!own(r"C:\Users\me\Downloads"));
        assert!(!own(r"c:\users\me\downloads\"));
        assert!(!own(r"C:\Program Files"));
        assert!(!own(r"C:\"));
        assert!(!own(r"D:"));
        assert!(!own(r"C:\Windows\System32"));
    }

    fn proc(pid: u32, parent: Option<u32>, exe: &str, started: u64) -> Proc {
        let file = exe.rsplit('\\').next().unwrap_or(exe).to_string();
        Proc {
            pid,
            parent,
            exe: Some(exe.into()),
            started,
            listed: Some(file.trim_end_matches(".exe").to_string()),
            file,
        }
    }

    fn force_chosen(name: &str, pids: &[u32], procs: &[Proc]) -> Vec<(u32, String)> {
        let shared = [
            std::path::PathBuf::from(r"C:\Users\me\Downloads"),
            std::path::PathBuf::from(r"C:\Program Files"),
        ];
        let mut chosen: Vec<(u32, String)> =
            choose(name, pids, procs, Path::new(r"C:\Windows"), &shared)
                .into_iter()
                .map(|target| (target.pid, target.name))
                .collect();
        chosen.sort();
        chosen
    }

    // Backslashes only separate folders on Windows, so elsewhere these paths have no parents.
    #[cfg(windows)]
    #[test]
    fn force_quit_takes_the_app_and_what_it_started_from_its_folder() {
        let app = r"C:\Users\me\AppData\Local\Programs\MetaTFT Standalone";
        let procs = [
            proc(10, Some(1), &format!(r"{app}\MetaTFT.exe"), 100),
            proc(11, Some(10), &format!(r"{app}\MetaTFT.exe"), 101),
            proc(12, Some(11), &format!(r"{app}\resources\helper.exe"), 102),
            // A browser it opened a link in.
            proc(
                13,
                Some(10),
                r"C:\Program Files\Google\Chrome\chrome.exe",
                103,
            ),
            // Its parent's ID once belonged to MetaTFT, but this started before it.
            proc(14, Some(10), &format!(r"{app}\MetaTFT.exe"), 50),
            proc(15, Some(10), r"C:\Windows\System32\conhost.exe", 104),
        ];
        assert_eq!(
            force_chosen("metatft", &[10], &procs),
            [
                (10, "MetaTFT".to_string()),
                (11, "MetaTFT".to_string()),
                (12, "helper".to_string())
            ]
        );
        // A pid that runs another program by now isn't the app's.
        assert!(force_chosen("Notepad", &[10], &procs).is_empty());
        assert!(force_chosen("MetaTFT", &[99], &procs).is_empty());
    }

    #[test]
    fn force_quit_takes_a_program_from_a_shared_folder_alone() {
        for exe in [
            r"C:\Users\me\Downloads\setup.exe",
            r"C:\setup.exe",
            r"C:\Program Files\setup.exe",
            r"C:\Windows\explorer.exe",
        ] {
            let procs = [
                proc(10, Some(1), exe, 100),
                proc(11, Some(10), exe, 101),
                proc(12, Some(10), &exe.replace("setup", "other"), 102),
            ];
            let name = exe.rsplit('\\').next().unwrap().trim_end_matches(".exe");
            assert_eq!(
                force_chosen(name, &[10], &procs),
                [(10, name.to_string())],
                "{exe}"
            );
        }
    }

    #[test]
    fn a_force_quit_target_names_its_program_without_exe() {
        let mut upper = proc(10, Some(1), r"C:\Apps\MetaTFT\MetaTFT.EXE", 100);
        upper.listed = Some("MetaTFT".into());
        assert_eq!(
            force_chosen("MetaTFT", &[10], &[upper]),
            [(10, "MetaTFT".to_string())]
        );
    }

    #[test]
    fn only_processes_still_under_the_name_are_acted_on() {
        let own = std::process::id();
        let mut system = System::new().unwrap();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[Pid::from_u32(own)]),
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
        );
        let users = Users::new().ok();
        let name = Identity::of(system.process(Pid::from_u32(own)).unwrap(), users.as_ref())
            .unwrap()
            .name;
        assert_eq!(still_named(&name.to_uppercase(), &[own]), [own]);
        // A pid now running something else, or nothing at all.
        assert!(still_named("lsass", &[own]).is_empty());
        assert!(still_named(&name, &[u32::MAX - 1]).is_empty());
        assert_eq!(
            quit("lsass", &[own], true, false),
            Err("lsass isn't running any more".to_string())
        );
    }
}
