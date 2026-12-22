//! Sound: the output devices, the master level, and every app's level in the volume mixer,
//! for the Sound view and the volume keys. Windows only for now; macOS has no per-app levels
//! without a virtual audio driver.

use serde::Serialize;

/// An output device, as Windows' sound settings list it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    /// "Speakers", "Headphones".
    pub name: String,
    /// The hardware behind it: "Realtek High Definition Audio".
    pub detail: String,
}

/// One app's audio, all its sessions together (a browser plays from several processes).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppAudio {
    /// What the setters take: the program's path in lowercase, or `system` for system sounds.
    pub key: String,
    pub name: String,
    pub icon: String,
    /// 0–1, the mixer's level for the app.
    pub volume: f32,
    pub muted: bool,
    /// 0–1, how loud it is right now.
    pub peak: f32,
    /// Playing, rather than open and quiet.
    pub active: bool,
}

/// The default output device and what's on it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sound {
    pub device: Option<Device>,
    pub devices: Vec<Device>,
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
    pub apps: Vec<AppAudio>,
}

/// Where a level change lands: the default device, or a set of apps on it (a channel's), which
/// all land on the same level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Master,
    Apps(Vec<String>),
}

/// A channel's level, for the volume overlay and the bar's drawer.
#[cfg(windows)]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Level {
    /// The channel's key: `master`, `rest` or one of the user's.
    pub key: String,
    pub name: String,
    pub icon: String,
    pub volume: f32,
    pub muted: bool,
    /// Playing now (master always is).
    pub active: bool,
}

/// The key system sounds go by, in place of a program's path.
pub const SYSTEM_KEY: &str = "system";

#[cfg(windows)]
pub use win::{change, keys_of, set_default_device, snapshot};

#[cfg(not(windows))]
mod other {
    use super::*;

    pub fn snapshot() -> Option<Sound> {
        None
    }
    pub fn change(
        _target: &Target,
        _change: impl Fn(f32, bool) -> (f32, Option<bool>),
    ) -> Option<(f32, bool)> {
        None
    }
    pub fn set_default_device(_id: &str) -> Result<(), String> {
        Err("Switching the output device isn't available here".into())
    }
}

#[cfg(not(windows))]
pub use other::{change, set_default_device, snapshot};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::util::{lock, take_string};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
    use windows::Win32::Media::Audio::{
        AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, ERole,
        IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ,
    };
    use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR};

    // Device names, from the property store (FunctionDiscovery's keys, without its feature).
    const DEVICE_DESC: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 2,
    };
    const INTERFACE_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x026e516e_b814_414b_83cd_856d6fef4822),
        pid: 2,
    };

    /// App names by program path, read once from the program's version info.
    static NAMES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    fn init() {
        // SAFETY: COM on this thread; already initialized (in any mode) is fine.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    fn enumerator() -> Option<IMMDeviceEnumerator> {
        init();
        // SAFETY: a plain COM object creation.
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
    }

    fn default_device(devices: &IMMDeviceEnumerator) -> Option<IMMDevice> {
        // SAFETY: a call on a live enumerator.
        unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole).ok() }
    }

    fn device_info(device: &IMMDevice) -> Option<Device> {
        // SAFETY: calls on a live device and the property store it opens.
        unsafe {
            let id = take_string(device.GetId().ok()?)?;
            let store = device.OpenPropertyStore(STGM_READ).ok()?;
            let read = |key: &PROPERTYKEY| {
                let value = store.GetValue(key).ok()?;
                take_string(PropVariantToStringAlloc(&value).ok()?)
            };
            let name = read(&DEVICE_DESC).unwrap_or_else(|| "Output".to_string());
            let detail = read(&INTERFACE_NAME).unwrap_or_default();
            Some(Device { id, name, detail })
        }
    }

    fn device_list(devices: &IMMDeviceEnumerator) -> Vec<Device> {
        // SAFETY: calls on a live enumerator and the collection it returns.
        unsafe {
            let Ok(collection) = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
                return Vec::new();
            };
            let count = collection.GetCount().unwrap_or(0);
            (0..count)
                .filter_map(|index| collection.Item(index).ok())
                .filter_map(|device| device_info(&device))
                .collect()
        }
    }

    /// A session on the default device, with the app it belongs to.
    struct Session {
        key: String,
        path: String,
        display: String,
        volume: ISimpleAudioVolume,
        meter: Option<IAudioMeterInformation>,
        active: bool,
    }

    fn sessions(device: &IMMDevice) -> Vec<Session> {
        let mut found = Vec::new();
        // SAFETY: WASAPI calls on objects the device hands back, released as they drop.
        unsafe {
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                return found;
            };
            let Ok(list) = manager.GetSessionEnumerator() else {
                return found;
            };
            for index in 0..list.GetCount().unwrap_or(0) {
                let Ok(control) = list.GetSession(index) else {
                    continue;
                };
                let state = control.GetState().unwrap_or(AudioSessionStateExpired);
                if state == AudioSessionStateExpired {
                    continue;
                }
                let Ok(control) = control.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                    continue;
                };
                let meter = control.cast::<IAudioMeterInformation>().ok();
                let system = control.IsSystemSoundsSession() == HRESULT(0);
                let (key, path) = if system {
                    (SYSTEM_KEY.to_string(), String::new())
                } else {
                    let pid = control.GetProcessId().unwrap_or(0);
                    let Some(path) = (pid != 0).then(|| crate::util::process_path(pid)).flatten()
                    else {
                        continue;
                    };
                    (path.to_lowercase(), path)
                };
                let display = control
                    .GetDisplayName()
                    .ok()
                    .and_then(take_string)
                    .filter(|name| !name.is_empty() && !name.starts_with('@'))
                    .unwrap_or_default();
                found.push(Session {
                    key,
                    path,
                    display,
                    volume,
                    meter,
                    active: state == AudioSessionStateActive,
                });
            }
        }
        found
    }

    fn app_name(session: &Session) -> String {
        if session.key == SYSTEM_KEY {
            return "System sounds".to_string();
        }
        if !session.display.is_empty() {
            return session.display.clone();
        }
        let mut names = lock(&NAMES);
        let names = names.get_or_insert_with(HashMap::new);
        names
            .entry(session.key.clone())
            .or_insert_with(|| {
                crate::util::file_description(&session.path).unwrap_or_else(|| stem(&session.path))
            })
            .clone()
    }

    fn app_icon(session: &Session) -> String {
        if session.key == SYSTEM_KEY {
            "glyph:speaker".to_string()
        } else {
            format!("app:exe:{}", session.path)
        }
    }

    /// "C:\…\Discord.exe" → "Discord".
    fn stem(path: &str) -> String {
        crate::util::program_name(path.rsplit('\\').next().unwrap_or(path)).to_string()
    }

    fn endpoint_volume(device: &IMMDevice) -> Option<IAudioEndpointVolume> {
        // SAFETY: a call on a live device.
        unsafe {
            device
                .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                .ok()
        }
    }

    fn peak(meter: Option<&IAudioMeterInformation>) -> f32 {
        // SAFETY: a call on a live meter.
        meter
            .and_then(|meter| unsafe { meter.GetPeakValue().ok() })
            .unwrap_or(0.0)
    }

    /// The default device, every output device, and the apps on the default one: playing
    /// apps first, then by name, with system sounds last.
    pub fn snapshot() -> Option<Sound> {
        let devices = enumerator()?;
        let device = default_device(&devices);
        let list = device_list(&devices);
        let Some(device) = device else {
            return Some(Sound {
                device: None,
                devices: list,
                volume: 0.0,
                muted: false,
                peak: 0.0,
                apps: Vec::new(),
            });
        };
        let endpoint = endpoint_volume(&device);
        // SAFETY: calls on a live endpoint volume.
        let (volume, muted) = endpoint
            .as_ref()
            .map(|endpoint| unsafe {
                (
                    endpoint.GetMasterVolumeLevelScalar().unwrap_or(0.0),
                    endpoint
                        .GetMute()
                        .map(|mute| mute.as_bool())
                        .unwrap_or(false),
                )
            })
            .unwrap_or((0.0, false));
        // SAFETY: a call on a live device.
        let meter = unsafe {
            device
                .Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
                .ok()
        };

        let mut apps: Vec<AppAudio> = Vec::new();
        for session in sessions(&device) {
            // SAFETY: calls on a live session volume.
            let (level, mute) = unsafe {
                (
                    session.volume.GetMasterVolume().unwrap_or(0.0),
                    session
                        .volume
                        .GetMute()
                        .map(|mute| mute.as_bool())
                        .unwrap_or(false),
                )
            };
            let level_peak = peak(session.meter.as_ref());
            if let Some(app) = apps.iter_mut().find(|app| app.key == session.key) {
                app.peak = app.peak.max(level_peak);
                app.active |= session.active;
                app.muted &= mute;
                continue;
            }
            apps.push(AppAudio {
                key: session.key.clone(),
                name: app_name(&session),
                icon: app_icon(&session),
                volume: level,
                muted: mute,
                peak: level_peak,
                active: session.active,
            });
        }
        apps.sort_by(|a, b| {
            (a.key == SYSTEM_KEY)
                .cmp(&(b.key == SYSTEM_KEY))
                .then(b.active.cmp(&a.active))
                .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Some(Sound {
            device: device_info(&device),
            devices: list,
            volume,
            muted,
            peak: peak(meter.as_ref()),
            apps,
        })
    }

    /// Changes `target`'s level and mute with `change`, which gets the current pair and
    /// returns the new level and mute, or no mute to leave each session's as it is; returns
    /// the new pair. A set of apps reads as its loudest, and is muted only if all of it is;
    /// every session of every app lands on the same level.
    pub fn change(
        target: &Target,
        change: impl Fn(f32, bool) -> (f32, Option<bool>),
    ) -> Option<(f32, bool)> {
        let devices = enumerator()?;
        let device = default_device(&devices)?;
        match target {
            Target::Master => {
                let endpoint = endpoint_volume(&device)?;
                // SAFETY: calls on a live endpoint volume.
                unsafe {
                    let level = endpoint.GetMasterVolumeLevelScalar().ok()?;
                    let muted = endpoint.GetMute().ok()?.as_bool();
                    let (next, mute) = change(level, muted);
                    let mute = mute.unwrap_or(muted);
                    let next = next.clamp(0.0, 1.0);
                    if next != level {
                        endpoint
                            .SetMasterVolumeLevelScalar(next, std::ptr::null())
                            .ok()?;
                    }
                    if mute != muted {
                        endpoint.SetMute(mute, std::ptr::null()).ok()?;
                    }
                    Some((next, mute))
                }
            }
            Target::Apps(keys) => {
                let found: Vec<Session> = sessions(&device)
                    .into_iter()
                    .filter(|session| keys.contains(&session.key))
                    .collect();
                if found.is_empty() {
                    return None;
                }
                // SAFETY: calls on live session volumes.
                unsafe {
                    let level = found
                        .iter()
                        .filter_map(|session| session.volume.GetMasterVolume().ok())
                        .fold(0.0_f32, f32::max);
                    let muted = found
                        .iter()
                        .all(|session| session.volume.GetMute().is_ok_and(|mute| mute.as_bool()));
                    let (next, mute) = change(level, muted);
                    let next = next.clamp(0.0, 1.0);
                    for session in &found {
                        let _ = session.volume.SetMasterVolume(next, std::ptr::null());
                        if let Some(mute) = mute {
                            let _ = session.volume.SetMute(mute, std::ptr::null());
                        }
                    }
                    Some((next, mute.unwrap_or(muted)))
                }
            }
        }
    }

    /// The keys of the sessions on the default device whose program is `program`
    /// ("chrome.exe", any case), for a [`Target::Apps`].
    pub fn keys_of(program: &str) -> Vec<String> {
        let Some(device) = enumerator().and_then(|devices| default_device(&devices)) else {
            return Vec::new();
        };
        let program = program.to_lowercase();
        sessions(&device)
            .into_iter()
            .filter(|session| crate::mixer::app_id(&session.key) == program)
            .map(|session| session.key)
            .collect()
    }

    // Windows has no public way to change the default device; this is the interface its own
    // sound settings use, as EarTrumpet and SoundSwitch do. Only SetDefaultEndpoint is
    // called; the slots before it only keep the vtable in order.
    #[allow(non_snake_case)]
    mod policy {
        use super::*;
        #[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
        pub unsafe trait IPolicyConfig: IUnknown {
            fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut core::ffi::c_void) -> HRESULT;
            fn GetDeviceFormat(
                &self,
                device: PCWSTR,
                default: i32,
                format: *mut *mut core::ffi::c_void,
            ) -> HRESULT;
            fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
            fn SetDeviceFormat(
                &self,
                device: PCWSTR,
                endpoint: *mut core::ffi::c_void,
                mix: *mut core::ffi::c_void,
            ) -> HRESULT;
            fn GetProcessingPeriod(
                &self,
                device: PCWSTR,
                default: i32,
                period: *mut i64,
                minimum: *mut i64,
            ) -> HRESULT;
            fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
            fn GetShareMode(&self, device: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
            fn SetShareMode(&self, device: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
            fn GetPropertyValue(
                &self,
                device: PCWSTR,
                fx: i32,
                key: *const PROPERTYKEY,
                value: *mut core::ffi::c_void,
            ) -> HRESULT;
            fn SetPropertyValue(
                &self,
                device: PCWSTR,
                fx: i32,
                key: *const PROPERTYKEY,
                value: *mut core::ffi::c_void,
            ) -> HRESULT;
            fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
            fn SetEndpointVisibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
        }

        const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

        /// Makes `id` the default output for everything: media, games and calls.
        pub fn set_default_device(id: &str) -> Result<(), String> {
            init();
            let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
            // SAFETY: a COM object made and called on this thread; the id outlives the calls.
            unsafe {
                let policy: IPolicyConfig =
                    CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
                        .map_err(|err| err.message())?;
                for role in [eConsole, eMultimedia, eCommunications] {
                    policy
                        .SetDefaultEndpoint(PCWSTR(wide.as_ptr()), role)
                        .ok()
                        .map_err(|err| err.message())?;
                }
            }
            Ok(())
        }
    }
    pub use policy::set_default_device;

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn stem_drops_the_folder_and_extension() {
            assert_eq!(stem(r"C:\Apps\Discord.exe"), "Discord");
            assert_eq!(stem(r"C:\Apps\GAME.EXE"), "GAME");
            assert_eq!(stem("tool"), "tool");
        }

        /// Prints this computer's mix: `cargo test prints_the_mix -- --ignored --nocapture`.
        #[test]
        #[ignore]
        fn prints_the_mix() {
            println!("{:#?}", snapshot());
        }
    }
}
