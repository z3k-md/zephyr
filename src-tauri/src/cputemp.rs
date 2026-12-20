//! Windows: the CPU's temperature, opt-in from Settings › Resources. Windows only lets a
//! driver read it, so this uses PawnIO (a signed, open-source driver) and its signed AMD and
//! Intel modules. PawnIO only answers administrators, so an elevated helper (elevated.rs) does
//! the reading: a copy of this program, started with `--cpu-temp-helper` from a Task
//! Scheduler task that runs with the highest privileges.
//!
//! Turning this on asks Windows once (one UAC prompt) to install PawnIO when it's missing and
//! to set the helper up. The helper refuses to run when it, or the PawnIO library it loads,
//! could be changed without administrator rights. A task left by an older Zephyr, which ran
//! Zephyr's own copy, moves itself over the next time it runs.
//!
//! The helper puts each reading in a small shared memory block anyone signed in can read,
//! reads once a second while Zephyr asks for it and not at all otherwise, and quits when
//! Zephyr does or when it's turned off. Turning it off removes the task and the copy.
//!
//! Startup calls [`start`] with the saved settings, which never prompts. Settings turns the
//! reading on or off through [`set`], and saves the setting only once that has worked.

/// The argument that makes this program the helper instead of the app.
pub const HELPER_ARG: &str = "--cpu-temp-helper";

/// The helper (elevated.rs). Its protocol covers the shared reading, the events and the task.
#[cfg(windows)]
const HELPER: crate::elevated::Helper = crate::elevated::Helper {
    label: "cpu temperature",
    task: "Zephyr CPU temperature",
    description: "Reads the CPU's temperature for Zephyr through PawnIO.",
    arg: HELPER_ARG,
    folder: "Zephyr CPU Temperature",
    exe: "zephyr-cpu-temperature.exe",
    protocol: 1,
};

/// Tctl, as AMD's own tools show it: 0.125 °C steps in bits 21–31 of the SMN register, 49
/// lower when the range-select bit (19) is set.
#[cfg(any(windows, test))]
fn amd_tctl(value: u64) -> f32 {
    let mut celsius = ((value >> 21) & 0x7FF) as f32 / 8.0;
    if value & (1 << 19) != 0 {
        celsius -= 49.0;
    }
    celsius
}

/// Intel: the package's distance below its throttle point (bits 16–22 of
/// IA32_PACKAGE_THERM_STATUS), taken from that point (bits 16–23 of MSR_TEMPERATURE_TARGET).
#[cfg(any(windows, test))]
fn intel_package(status: u64, target: u64) -> f32 {
    let tj_max = ((target >> 16) & 0xFF) as f32;
    tj_max - ((status >> 16) & 0x7F) as f32
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_SUCCESS, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
        WAIT_ABANDONED, WAIT_OBJECT_0,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::Packaging::Appx::{
        GetPackagePathByFullName, GetPackagesByPackageFamily,
    };
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
        LoadLibraryExW,
    };
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, OpenFileMappingW,
        PAGE_READWRITE, UnmapViewOfFile,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
        SetEvent, WaitForSingleObject,
    };
    use windows::core::{HSTRING, PCSTR, PCWSTR, PWSTR, s};

    use super::HELPER;
    use crate::elevated::{locked_down, program_files, same_path, system_tool};

    /// The shared reading: °C, and when it was taken (ms since 1970).
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Reading {
        celsius: f32,
        taken_ms: u64,
    }

    const MAPPING: &str = r"Global\ZephyrCpuTemperature";
    /// Set by Zephyr when the reading is turned off.
    const STOP: &str = r"Local\ZephyrCpuTemperatureStop";
    /// Set by Zephyr whenever it looks at the reading, so the helper reads only while it's used.
    const WANTED: &str = r"Local\ZephyrCpuTemperatureWanted";
    /// AMD's SMN registers sit behind PCI config space other tools use too; this named mutex is
    /// how they take turns.
    const PCI_MUTEX: &str = r"Global\Access_PCI";

    /// How often the helper reads while it's used, how long it keeps on after the last look,
    /// and how often it checks on Zephyr meanwhile.
    const SAMPLE_EVERY: Duration = Duration::from_secs(1);
    const STAY_ACTIVE: Duration = Duration::from_secs(30);
    const IDLE_CHECK: Duration = Duration::from_secs(5);

    const AMD_MODULE: &[u8] = include_bytes!("../resources/pawnio/AMDFamily17.bin");
    const INTEL_MODULE: &[u8] = include_bytes!("../resources/pawnio/IntelMSR.bin");

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_millis() as u64)
    }

    // ---- The app's side ----

    /// The event `read` sets for the helper, made at startup.
    static WANTED_EVENT: OnceLock<usize> = OnceLock::new();

    /// The helper's latest reading, when it's running and read in the last few seconds. Asks
    /// the helper to keep reading, so after a while without asking the first answer is none.
    pub fn read() -> Option<f32> {
        // SAFETY: the event made at startup, never closed; a read-only view of the helper's
        // block, its size, released before return.
        unsafe {
            if let Some(&wanted) = WANTED_EVENT.get() {
                let _ = SetEvent(HANDLE(wanted as *mut _));
            }
            let mapping = OpenFileMappingW(FILE_MAP_READ.0, false, &HSTRING::from(MAPPING)).ok()?;
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, size_of::<Reading>());
            let reading = (!view.Value.is_null())
                .then(|| std::ptr::read_volatile(view.Value.cast::<Reading>()));
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(mapping);
            let reading = reading?;
            (now_ms().saturating_sub(reading.taken_ms) < 5000 && reading.celsius > 0.0)
                .then_some(reading.celsius)
        }
    }

    /// Whether the reading needs setting up again: its copy is missing, or outdated.
    pub fn needs_setup() -> bool {
        !HELPER.current()
    }

    /// Makes the events the helper listens for, and starts the helper when the reading is on.
    /// An outdated copy isn't started (Settings offers to set it up again); with no copy at
    /// all the task may be an older Zephyr's, which moves itself over as it runs.
    pub fn start(settings: &crate::state::Persisted) {
        let enabled = settings.cpu_temp;
        // SAFETY: named objects owned for the life of the process; their handles are never
        // closed.
        unsafe {
            if let Ok(stop) = CreateEventW(None, true, false, &HSTRING::from(STOP)) {
                // Kept open so the helper can find it; reset in case an old one lingered.
                let _ = windows::Win32::System::Threading::ResetEvent(stop);
            }
            if let Ok(wanted) = CreateEventW(None, false, false, &HSTRING::from(WANTED)) {
                let _ = WANTED_EVENT.set(wanted.0 as usize);
            }
        }
        if enabled {
            std::thread::spawn(|| {
                if HELPER.installed() && !HELPER.current() {
                    log::warn!("cpu temperature: the helper is outdated; set it up again");
                    return;
                }
                HELPER.run_task();
            });
        }
    }

    /// Whether PawnIO's library is installed.
    pub fn pawnio_installed() -> bool {
        pawnio_library().is_some_and(|path| path.exists())
    }

    fn pawnio_library() -> Option<PathBuf> {
        Some(program_files()?.join(r"PawnIO\PawnIOLib.dll"))
    }

    /// Turns the reading on: one administrator prompt installs PawnIO when it's missing, puts
    /// the helper's copy in place and has it register its task, then the helper starts.
    pub fn enable() -> Result<(), String> {
        // A stop left over from turning it off would end the new helper at once.
        // SAFETY: the event this process made at startup, opened by name and cleared.
        unsafe {
            if let Ok(stop) = OpenEventW(
                windows::Win32::System::Threading::EVENT_MODIFY_STATE,
                false,
                &HSTRING::from(STOP),
            ) {
                let _ = windows::Win32::System::Threading::ResetEvent(stop);
                let _ = CloseHandle(stop);
            }
        }
        let install = if pawnio_installed() {
            None
        } else {
            let winget = winget().ok_or(
                "PawnIO isn't installed, and winget wasn't found to install it. Install PawnIO \
                 from pawnio.eu, then turn this on again.",
            )?;
            Some(format!(
                "\"{}\" install --id namazso.PawnIO -e --silent --accept-package-agreements \
                 --accept-source-agreements",
                winget.display()
            ))
        };
        HELPER.set_up(install.as_deref())?;
        if !pawnio_installed() {
            return Err("PawnIO didn't install. Try again, or install it from pawnio.eu.".into());
        }
        Ok(())
    }

    /// winget, from its package's folder under Program Files\WindowsApps, which only the
    /// system can change. Never looked up by name: as administrator, a `winget` planted
    /// earlier on the user's PATH would run instead.
    fn winget() -> Option<PathBuf> {
        let family = HSTRING::from("Microsoft.DesktopAppInstaller_8wekyb3d8bbwe");
        let (mut count, mut length) = (0u32, 0u32);
        // SAFETY: the first calls only size the buffers; the second fill buffers of those sizes.
        unsafe {
            let _ = GetPackagesByPackageFamily(&family, &mut count, None, &mut length, None);
            if count == 0 || length == 0 {
                return None;
            }
            let mut names = vec![PWSTR::null(); count as usize];
            let mut buffer = vec![0u16; length as usize];
            if GetPackagesByPackageFamily(
                &family,
                &mut count,
                Some(names.as_mut_ptr()),
                &mut length,
                Some(PWSTR(buffer.as_mut_ptr())),
            ) != ERROR_SUCCESS
            {
                return None;
            }
            names.iter().take(count as usize).find_map(|name| {
                let mut size = 0u32;
                let _ = GetPackagePathByFullName(PCWSTR(name.0), &mut size, None);
                let mut path = vec![0u16; size as usize];
                if size == 0
                    || GetPackagePathByFullName(
                        PCWSTR(name.0),
                        &mut size,
                        Some(PWSTR(path.as_mut_ptr())),
                    ) != ERROR_SUCCESS
                {
                    return None;
                }
                let end = path
                    .iter()
                    .position(|unit| *unit == 0)
                    .unwrap_or(path.len());
                let exe = PathBuf::from(String::from_utf16_lossy(&path[..end])).join("winget.exe");
                (exe.is_file() && locked_down(&exe, HELPER.label)).then_some(exe)
            })
        }
    }

    /// Turns the reading off: the helper quits, and one prompt removes its task and its copy.
    /// PawnIO stays installed (other tools may use it; it's removable from Installed apps).
    pub fn disable() -> Result<(), String> {
        // SAFETY: an event this process created at startup, opened by name and set.
        unsafe {
            if let Ok(stop) = OpenEventW(
                windows::Win32::System::Threading::EVENT_MODIFY_STATE,
                false,
                &HSTRING::from(STOP),
            ) {
                let _ = SetEvent(stop);
                let _ = CloseHandle(stop);
            }
        }
        HELPER.remove()
    }

    // ---- The helper's side ----

    type Open = unsafe extern "system" fn(*mut HANDLE) -> i32;
    type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
    type Execute = unsafe extern "system" fn(
        HANDLE,
        PCSTR,
        *const u64,
        usize,
        *mut u64,
        usize,
        *mut usize,
    ) -> i32;
    type Close = unsafe extern "system" fn(HANDLE) -> i32;

    struct PawnIo {
        handle: HANDLE,
        execute: Execute,
        close: Close,
    }

    impl PawnIo {
        /// PawnIO's library, an executor, and the module for this CPU loaded into it. The
        /// library is only loaded when no one but administrators can change it, and what it
        /// loads in turn comes from its own folder or System32.
        fn open(module: &[u8]) -> Option<PawnIo> {
            let library = pawnio_library()?;
            if !locked_down(&library, HELPER.label) {
                return None;
            }
            let path = HSTRING::from(library.as_os_str());
            // SAFETY: PawnIO's documented exports, called with the arguments they take.
            unsafe {
                let library = LoadLibraryExW(
                    &path,
                    None,
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
                .ok()?;
                let open: Open = std::mem::transmute(GetProcAddress(library, s!("pawnio_open"))?);
                let load: Load = std::mem::transmute(GetProcAddress(library, s!("pawnio_load"))?);
                let execute: Execute =
                    std::mem::transmute(GetProcAddress(library, s!("pawnio_execute"))?);
                let close: Close =
                    std::mem::transmute(GetProcAddress(library, s!("pawnio_close"))?);
                let mut handle = HANDLE::default();
                if open(&mut handle) < 0 {
                    return None;
                }
                if load(handle, module.as_ptr(), module.len()) < 0 {
                    close(handle);
                    return None;
                }
                Some(PawnIo {
                    handle,
                    execute,
                    close,
                })
            }
        }

        fn call(&self, name: PCSTR, input: &[u64]) -> Option<u64> {
            let mut out = [0u64; 1];
            let mut written = 0usize;
            // SAFETY: an open executor, and buffers of the sizes passed.
            let result = unsafe {
                (self.execute)(
                    self.handle,
                    name,
                    input.as_ptr(),
                    input.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut written,
                )
            };
            (result >= 0 && written >= 1).then_some(out[0])
        }
    }

    impl Drop for PawnIo {
        fn drop(&mut self) {
            // SAFETY: the executor is ours and used no more.
            unsafe {
                (self.close)(self.handle);
            }
        }
    }

    #[derive(Clone, Copy)]
    enum Vendor {
        Amd,
        Intel,
    }

    fn vendor() -> Option<Vendor> {
        // Leaf 0 exists on every x86-64 CPU.
        let leaf = std::arch::x86_64::__cpuid(0);
        let mut name = [0u8; 12];
        name[..4].copy_from_slice(&leaf.ebx.to_le_bytes());
        name[4..8].copy_from_slice(&leaf.edx.to_le_bytes());
        name[8..].copy_from_slice(&leaf.ecx.to_le_bytes());
        match &name {
            b"AuthenticAMD" => Some(Vendor::Amd),
            b"GenuineIntel" => Some(Vendor::Intel),
            _ => None,
        }
    }

    /// One reading in °C.
    fn sample(pawn: &PawnIo, vendor: Vendor, pci: HANDLE) -> Option<f32> {
        match vendor {
            Vendor::Amd => {
                // Only read with the lock held (abandoned still hands it over); otherwise skip
                // this reading rather than race another tool.
                // SAFETY: a mutex handle this thread holds only around the read.
                let wait = unsafe { WaitForSingleObject(pci, 1000) };
                if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
                    return None;
                }
                let value = pawn.call(s!("ioctl_read_smn"), &[0x0005_9800]);
                // SAFETY: owned since the wait above, released as soon as the register is read.
                unsafe {
                    let _ = ReleaseMutex(pci);
                }
                Some(super::amd_tctl(value?))
            }
            Vendor::Intel => {
                let status = pawn.call(s!("ioctl_read_msr"), &[0x1B1])?;
                let target = pawn.call(s!("ioctl_read_msr"), &[0x1A2])?;
                Some(super::intel_package(status, target))
            }
        }
    }

    /// The helper, or its setup. Reads while Zephyr asks for it until Zephyr quits or the
    /// reading is turned off.
    pub fn helper() {
        if HELPER.setup_step(disable) {
            return;
        }
        crate::elevated::detach();
        let (Ok(exe), Some(dir)) = (std::env::current_exe(), HELPER.dir()) else {
            return;
        };
        if !same_path(&exe, &dir.join(HELPER.exe)) {
            migrate(&exe, &dir);
            return;
        }
        if !HELPER.trusted() {
            return;
        }
        let Some(vendor) = vendor() else {
            return;
        };
        let module = match vendor {
            Vendor::Amd => AMD_MODULE,
            Vendor::Intel => INTEL_MODULE,
        };
        let Some(pawn) = PawnIo::open(module) else {
            log::error!("cpu temperature helper: PawnIO didn't open");
            return;
        };
        // SAFETY: the security descriptor is freed after the mapping is made; the view stays
        // mapped for the helper's life.
        let view = unsafe {
            // Everyone signed in may read it; only SYSTEM and administrators write.
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)"),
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
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                Some(&attributes),
                PAGE_READWRITE,
                0,
                size_of::<Reading>() as u32,
                &HSTRING::from(MAPPING),
            );
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
            let Ok(mapping) = mapping else {
                return;
            };
            MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, size_of::<Reading>())
        };
        if view.Value.is_null() {
            return;
        }
        // SAFETY: named objects opened and created by name; each handle lives with the helper.
        let pci =
            unsafe { CreateMutexW(None, false, &HSTRING::from(PCI_MUTEX)).unwrap_or_default() };
        let started = Instant::now();
        // Zephyr's ask, once it has made it: without one (an older Zephyr), it reads always.
        let mut wanted: Option<HANDLE> = None;
        let mut wanted_at = Instant::now();
        let mut sampled: Option<Instant> = None;
        loop {
            // Zephyr gone (after a grace period for it to start), or the reading turned off.
            let alive = crate::elevated::zephyr_running();
            // SAFETY: handles opened and closed here, waited on without blocking.
            let stopped = unsafe {
                let stopped = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(STOP))
                    .map(|handle| {
                        let set = WaitForSingleObject(handle, 0) == WAIT_OBJECT_0;
                        let _ = CloseHandle(handle);
                        set
                    })
                    .unwrap_or(false);
                if wanted.is_none() {
                    wanted =
                        OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(WANTED)).ok();
                }
                stopped
            };
            if stopped || (!alive && started.elapsed() > Duration::from_secs(15)) {
                break;
            }
            let active = wanted.is_none() || wanted_at.elapsed() < STAY_ACTIVE;
            if active && sampled.is_none_or(|at| at.elapsed() >= SAMPLE_EVERY) {
                sampled = Some(Instant::now());
                if let Some(celsius) = sample(&pawn, vendor, pci) {
                    let reading = Reading {
                        celsius,
                        taken_ms: now_ms(),
                    };
                    // SAFETY: the view is the size of one reading and this is its only writer.
                    unsafe { std::ptr::write_volatile(view.Value.cast::<Reading>(), reading) };
                }
            }
            let pause = if active { SAMPLE_EVERY } else { IDLE_CHECK };
            match wanted {
                // SAFETY: an event handle the helper keeps open.
                Some(event) => {
                    if unsafe { WaitForSingleObject(event, pause.as_millis() as u32) }
                        == WAIT_OBJECT_0
                    {
                        wanted_at = Instant::now();
                    }
                }
                None => std::thread::sleep(pause),
            }
        }
    }

    /// Started by a task an older Zephyr registered, which runs Zephyr's own copy: already
    /// running as administrator, it sets up the protected copy and its task in place of this
    /// one (the same steps as turning it on), and quits without reading.
    fn migrate(exe: &Path, dir: &Path) {
        log::warn!("cpu temperature helper: moving to {}", dir.display());
        let _ = crate::util::hidden_command(system_tool("cmd.exe"))
            .raw_arg(format!("/d /c {}", HELPER.setup_command(exe, dir, None)))
            .status();
    }
}

#[cfg(windows)]
use imp::{disable, enable};
#[cfg(windows)]
pub use imp::{helper, needs_setup, pawnio_installed, read, start};

/// Turns the reading on or off, from Settings. Either way Windows asks for permission once:
/// on sets the helper up and starts it, off stops it and removes its task and its copy. It
/// returns once that is done, or with why it wasn't (permission refused, PawnIO missing).
pub fn set(on: bool) -> Result<(), String> {
    if on { enable() } else { disable() }
}

#[cfg(not(windows))]
mod imp_other {
    pub fn read() -> Option<f32> {
        None
    }
    pub fn start(_settings: &crate::state::Persisted) {}
    pub fn pawnio_installed() -> bool {
        false
    }
    pub fn enable() -> Result<(), String> {
        Err("CPU temperature through PawnIO is for Windows".into())
    }
    pub fn disable() -> Result<(), String> {
        Ok(())
    }
    pub fn helper() {}
    pub fn needs_setup() -> bool {
        false
    }
}

#[cfg(not(windows))]
use imp_other::{disable, enable};
#[cfg(not(windows))]
pub use imp_other::{helper, needs_setup, pawnio_installed, read, start};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_tctl_reads_eighths_and_the_range_select_bit() {
        let cases = [
            (0u64, 0.0f32),
            (400 << 21, 50.0),
            (401 << 21, 50.125),
            ((400 << 21) | (1 << 19), 1.0),
            ((0x7FF << 21) | 0x7_FFFF, 255.875),
            // Bits above 31 and below 19 don't count.
            ((1 << 32) | (360 << 21) | 0xFFFF, 45.0),
        ];
        for (value, celsius) in cases {
            assert_eq!(amd_tctl(value), celsius, "{value:#x}");
        }
    }

    #[test]
    fn intel_package_counts_down_from_tj_max() {
        let cases = [
            (30u64 << 16, 100u64 << 16, 70.0f32),
            (0, 100 << 16, 100.0),
            // The valid bit and the other fields around the readout don't count.
            (
                (1 << 31) | (1 << 23) | (25 << 16) | 0xFFFF,
                (5 << 24) | (95 << 16) | 0xFFFF,
                70.0,
            ),
            (0x7F << 16, 0xFF << 16, 128.0),
        ];
        for (status, target, celsius) in cases {
            assert_eq!(
                intel_package(status, target),
                celsius,
                "{status:#x} {target:#x}"
            );
        }
    }
}
