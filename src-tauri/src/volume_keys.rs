//! The volume keys, taken over (Settings › Sound): Zephyr changes the level itself and shows
//! its own overlay instead of Windows' flyout, or a drawer in the bar when the bar is open.
//! Plain keys change master. Alt with Volume Up or Down steps through the channels (mixer.rs),
//! always in the same order, and the channel picked stays the keys' target until the overlay
//! fades; while the overlay is up, Tab and Shift+Tab step through them too. Alt+Mute opens the
//! bar's Sound view on the target.

#[cfg(windows)]
use serde::Serialize;

#[cfg(windows)]
use crate::audio::Level;

/// What the overlay and the bar's drawer show after a press.
#[cfg(windows)]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    /// The keys' target: a channel's key.
    pub key: String,
    /// The channels, in the order Alt steps through them.
    pub levels: Vec<Level>,
}

/// Where the overlay can show (Settings › Sound): `bottom` or `top`, centered, or
/// `bottom-right`.
pub const POSITIONS: &[&str] = &["bottom", "top", "bottom-right"];

/// Makes the volume keys match the saved settings: whether Zephyr takes them, and where its
/// overlay shows. Startup calls it, and so does Settings after saving either.
pub fn apply(app: &tauri::AppHandle, settings: &crate::state::Persisted) {
    #[cfg(windows)]
    {
        win::set_position(&settings.volume_overlay);
        win::set_enabled(app, settings.volume_keys);
    }
    #[cfg(not(windows))]
    let _ = (app, settings);
}

#[cfg(windows)]
pub(crate) use win::on_key;
#[cfg(windows)]
pub use win::{guard, hold, open_sound, press, wheel};

#[cfg(not(windows))]
pub fn wheel(_delta: f32) {}
#[cfg(not(windows))]
pub fn hold(_app: &tauri::AppHandle, _on: bool) {}
#[cfg(not(windows))]
pub fn press(_key: &str, _alt: bool) {}
#[cfg(not(windows))]
pub fn open_sound(_app: &tauri::AppHandle, _key: Option<String>) {}

#[cfg(windows)]
mod win {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use crate::mixer::{self, Command, MASTER_KEY};
    use crate::state::AppState;
    use tauri::{AppHandle, Emitter, Manager};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
        VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_RWIN, VK_SHIFT, VK_TAB, VK_VOLUME_DOWN,
        VK_VOLUME_MUTE, VK_VOLUME_UP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, WM_KEYDOWN, WM_SYSKEYDOWN,
    };

    use super::Shown;
    use crate::overlay::{Overlay, Screen, Spot};

    /// A notch of the volume keys, as Windows steps them.
    const STEP: f32 = 0.02;
    /// The overlay stays this long after the last press; an app picked with Alt stays the
    /// target as long.
    const SHOWN_FOR: Duration = Duration::from_millis(1600);
    /// While the pointer is on the overlay the app picked stays the target; this only bounds
    /// a pointer that left without the overlay hearing it.
    const HELD_FOR: Duration = Duration::from_secs(60);
    /// The overlay's size, in logical pixels, and its gap from the screen's edge: more at the
    /// bottom, so it sits above the taskbar where Windows' own flyout does.
    const WIDTH: f64 = 272.0;
    const HEIGHT: f64 = 64.0;
    const MARGIN: f64 = 24.0;
    const BOTTOM_MARGIN: f64 = 64.0;
    /// An unassigned key, pressed after an Alt+volume key is taken so the app in front
    /// doesn't read the lone Alt as a tap that opens its menu bar.
    const MENU_MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

    static ENABLED: AtomicBool = AtomicBool::new(false);
    static PRESSES: OnceLock<Sender<Press>> = OnceLock::new();
    static OSD: Overlay = Overlay::new("osd", "Zephyr volume", WIDTH, HEIGHT).on_hide(hidden);
    /// The pointer is over the overlay: it stays up, and the app picked stays the target.
    static HOVERED: AtomicBool = AtomicBool::new(false);
    /// The overlay is up, so Tab steps through the sources instead of reaching the app in
    /// front.
    static SHOWING: AtomicBool = AtomicBool::new(false);
    /// A Tab went down while the overlay was up, so its release is taken too, and only then:
    /// an app that saw the press must see the release.
    static TAB_TAKEN: AtomicBool = AtomicBool::new(false);
    /// Where the overlay shows: one of [`super::POSITIONS`].
    static POSITION: Mutex<String> = Mutex::new(String::new());

    #[derive(Debug, Clone, Copy)]
    enum Press {
        Up {
            alt: bool,
        },
        Down {
            alt: bool,
        },
        Mute {
            alt: bool,
        },
        /// The wheel over the overlay: steps the target.
        Wheel(f32),
        /// Tab (Shift+Tab back) while the overlay is up: the next source.
        Cycle {
            back: bool,
        },
        /// The bar took over showing levels; the target goes back to master.
        Reset,
        /// The pointer came onto the overlay (true) or left it.
        Hold(bool),
    }

    /// Turns the takeover on or off. The worker starts the first time it's on and then
    /// stays, passing every key through while it's off. The keyboard hook is the shared
    /// one, and starts when this or the clipboard cycler is on.
    pub(super) fn set_enabled(app: &AppHandle, on: bool) {
        ENABLED.store(on, Ordering::SeqCst);
        if !on {
            return;
        }
        if PRESSES.get().is_none() {
            let (sender, presses) = mpsc::channel();
            if PRESSES.set(sender).is_ok() {
                let app = app.clone();
                std::thread::spawn(move || work(app, presses));
            }
        }
        crate::keyhook::install();
        OSD.prepare(app);
    }

    pub(super) fn set_position(position: &str) {
        *POSITION.lock().unwrap_or_else(|poison| poison.into_inner()) = position.to_string();
    }

    pub fn wheel(delta: f32) {
        send(Press::Wheel(delta));
    }

    /// The pointer over the overlay keeps it up; leaving starts the fade's wait again.
    pub fn hold(app: &AppHandle, on: bool) {
        HOVERED.store(on, Ordering::SeqCst);
        OSD.hide_after(app, if on { HELD_FOR } else { SHOWN_FOR });
        send(Press::Hold(on));
    }

    /// A volume key the bar's page got: with Zephyr's own window in front, the hook never
    /// sees the volume keys, so the bar hands them on itself.
    pub fn press(key: &str, alt: bool) {
        if !ENABLED.load(Ordering::SeqCst) {
            return;
        }
        log::debug!("volume key {key} from the bar's page");
        let key = match key {
            "up" => Key::Up,
            "down" => Key::Down,
            _ => Key::Mute,
        };
        from_window(key, alt, Source::Page);
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Key {
        Up,
        Down,
        Mute,
    }

    /// Which of the two ways a key reached a Zephyr window, when the hook didn't see it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Source {
        Page,
        Command,
    }

    /// The last key a Zephyr window handed on, so the same press arriving the other way
    /// (the page's keydown and the window's WM_APPCOMMAND) counts once.
    static LAST_FROM_WINDOW: Mutex<Option<(Key, Source, Instant)>> = Mutex::new(None);
    const SAME_PRESS: Duration = Duration::from_millis(120);

    fn from_window(key: Key, alt: bool, source: Source) {
        let now = Instant::now();
        let mut last = LAST_FROM_WINDOW
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some((was, from, at)) = *last
            && was == key
            && from != source
            && now.duration_since(at) < SAME_PRESS
        {
            *last = None;
            return;
        }
        *last = Some((key, source, now));
        drop(last);
        send(match key {
            Key::Up => Press::Up { alt },
            Key::Down => Press::Down { alt },
            Key::Mute => Press::Mute { alt },
        });
    }

    /// With a Zephyr window in front, the hook doesn't see the volume keys: the window gets
    /// them, and lets Windows change the level and show its flyout (WM_APPCOMMAND, passed up
    /// from the webview). Zephyr's windows take those commands here instead.
    pub fn guard(window: &tauri::WebviewWindow) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_MENU};
        use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
        use windows::Win32::UI::WindowsAndMessaging::WM_APPCOMMAND;

        const APPCOMMAND_VOLUME_MUTE: u32 = 8;
        const APPCOMMAND_VOLUME_DOWN: u32 = 9;
        const APPCOMMAND_VOLUME_UP: u32 = 10;

        unsafe extern "system" fn proc(
            hwnd: HWND,
            message: u32,
            wparam: WPARAM,
            lparam: LPARAM,
            _id: usize,
            _data: usize,
        ) -> LRESULT {
            if message == WM_APPCOMMAND && ENABLED.load(Ordering::Relaxed) {
                // GET_APPCOMMAND_LPARAM: the high word, less the device bits.
                let command = ((lparam.0 as u32) >> 16) & 0x0FFF;
                let key = match command {
                    APPCOMMAND_VOLUME_UP => Some(Key::Up),
                    APPCOMMAND_VOLUME_DOWN => Some(Key::Down),
                    APPCOMMAND_VOLUME_MUTE => Some(Key::Mute),
                    _ => None,
                };
                if let Some(key) = key {
                    // SAFETY: a plain key state read.
                    let alt = unsafe { GetKeyState(i32::from(VK_MENU.0)) } < 0;
                    log::debug!("volume key {key:?} from a Zephyr window");
                    from_window(key, alt, Source::Command);
                    // Handled, so Windows neither changes the level nor shows its flyout.
                    return LRESULT(1);
                }
            }
            // SAFETY: the default handling for every other message.
            unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
        }

        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let hwnd = hwnd.0 as isize;
        // A window is subclassed on the thread that owns it.
        let _ = window.app_handle().run_on_main_thread(move || {
            // SAFETY: a live window handle and a subclass procedure that lives as long as
            // the app.
            unsafe {
                let _ = SetWindowSubclass(HWND(hwnd as *mut _), Some(proc), 0x766f6c, 0);
            }
        });
    }

    /// A click on the overlay or Alt+Mute: the Sound view, in the bar, with `key` (master or
    /// an app) picked.
    pub fn open_sound(app: &AppHandle, key: Option<String>) {
        HOVERED.store(false, Ordering::SeqCst);
        OSD.hide(app);
        send(Press::Reset);
        crate::bar::open_on(app, crate::bar::View::Sound(key));
    }

    fn send(press: Press) {
        if let Some(presses) = PRESSES.get() {
            let _ = presses.send(press);
        }
    }

    /// Whether Zephyr is taking this key: a volume key, down and up, so Windows doesn't
    /// change the level or show its flyout, or a Tab while the overlay is up. Only queues
    /// the press: the hook that calls this is removed if it's slow.
    pub(crate) fn on_key(info: &KBDLLHOOKSTRUCT, message: u32) -> bool {
        if !ENABLED.load(Ordering::Relaxed) {
            return false;
        }
        let key = VIRTUAL_KEY(info.vkCode as u16);
        if key == VK_VOLUME_UP || key == VK_VOLUME_DOWN || key == VK_VOLUME_MUTE {
            if message == WM_KEYDOWN || message == WM_SYSKEYDOWN {
                let alt = info.flags.0 & LLKHF_ALTDOWN.0 != 0;
                send(match key {
                    VK_VOLUME_UP => Press::Up { alt },
                    VK_VOLUME_DOWN => Press::Down { alt },
                    _ => Press::Mute { alt },
                });
            }
            return true;
        }
        key == VK_TAB && take_tab(message, info)
    }

    /// Whether the hook takes this Tab: a plain or shifted one while the overlay is up, and
    /// the release of one it took. Alt, Ctrl and Win with Tab always pass, for Alt+Tab and
    /// the like.
    fn take_tab(message: u32, info: &KBDLLHOOKSTRUCT) -> bool {
        if message != WM_KEYDOWN && message != WM_SYSKEYDOWN {
            return TAB_TAKEN.swap(false, Ordering::SeqCst);
        }
        // SAFETY: plain key state reads.
        let held = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0;
        if !SHOWING.load(Ordering::SeqCst)
            || info.flags.0 & LLKHF_ALTDOWN.0 != 0
            || held(VK_CONTROL)
            || held(VK_LWIN)
            || held(VK_RWIN)
        {
            return false;
        }
        TAB_TAKEN.store(true, Ordering::SeqCst);
        send(Press::Cycle {
            back: held(VK_SHIFT),
        });
        true
    }

    /// Where the keys land, and until when, after an Alt press picked a channel.
    struct Picked {
        key: String,
        until: Instant,
    }

    fn work(app: AppHandle, presses: mpsc::Receiver<Press>) {
        let mut picked: Option<Picked> = None;
        for press in presses {
            log::debug!("volume key {press:?}, bar open: {}", crate::bar::is_open());
            if let Press::Reset = press {
                picked = None;
                continue;
            }
            if let Press::Hold(on) = press {
                if let Some(picked) = picked.as_mut() {
                    picked.until = Instant::now() + if on { HELD_FOR } else { SHOWN_FOR };
                }
                continue;
            }
            if matches!(
                press,
                Press::Up { alt: true } | Press::Down { alt: true } | Press::Mute { alt: true }
            ) {
                mask_alt();
            }
            let now = Instant::now();
            let saved = app
                .state::<AppState>()
                .snapshot()
                .map(|persisted| persisted.channels.clone())
                .unwrap_or_default();
            let Some(mut mix) = mixer::snapshot(&saved) else {
                continue;
            };
            let mut levels = mix.levels();
            let held = picked
                .as_ref()
                .filter(|picked| picked.until > now)
                .map(|picked| picked.key.clone())
                .filter(|key| levels.iter().any(|level| &level.key == key));
            let mut key = held.unwrap_or_else(|| MASTER_KEY.to_string());
            if let Press::Mute { alt: true } = press {
                picked = None;
                open_sound(&app, Some(key));
                continue;
            }
            let at = levels
                .iter()
                .position(|level| level.key == key)
                .unwrap_or(0);
            let changed = match press {
                Press::Up { alt: true } | Press::Down { alt: true } | Press::Cycle { .. } => {
                    let forward = matches!(press, Press::Up { .. } | Press::Cycle { back: false });
                    let count = levels.len();
                    let next = if forward {
                        (at + 1) % count
                    } else {
                        (at + count - 1) % count
                    };
                    key = levels[next].key.clone();
                    None
                }
                Press::Up { alt: false } => Some(Command::Step(STEP)),
                Press::Down { alt: false } => Some(Command::Step(-STEP)),
                Press::Wheel(delta) => Some(Command::Step(delta)),
                Press::Mute { .. } => Some(Command::ToggleMute),
                Press::Reset | Press::Hold(_) => None,
            };
            if let Some(command) = changed
                && let Some(after) = mixer::run(&saved, &key, command)
            {
                mix = after;
                levels = mix.levels();
            }
            let hovered = HOVERED.load(Ordering::SeqCst);
            picked = Some(Picked {
                key: key.clone(),
                until: now + if hovered { HELD_FOR } else { SHOWN_FOR },
            });
            show(&app, &Shown { key, levels });
        }
    }

    /// The bar's drawer when the bar is open, the overlay otherwise: on the screen the
    /// pointer is on, without taking focus from the app in front.
    fn show(app: &AppHandle, shown: &Shown) {
        if crate::bar::is_open() {
            let _ = app.emit_to("main", "sound-key", shown);
            return;
        }
        let _ = app.emit_to("osd", "osd-show", shown);
        if !OSD.show(app, Screen::Cursor, spot()) {
            return;
        }
        SHOWING.store(true, Ordering::SeqCst);
        let wait = if HOVERED.load(Ordering::SeqCst) {
            HELD_FOR
        } else {
            SHOWN_FOR
        };
        OSD.hide_after(app, wait);
    }

    /// Where Settings › Sound puts the overlay.
    fn spot() -> Spot {
        let position = POSITION
            .lock()
            .map(|position| position.clone())
            .unwrap_or_default();
        match position.as_str() {
            "top" => Spot::Top(MARGIN),
            "bottom-right" => Spot::BottomRight(MARGIN),
            _ => Spot::Bottom(BOTTOM_MARGIN),
        }
    }

    /// The overlay is gone, so Tab reaches the app in front again.
    fn hidden(_app: &AppHandle) {
        SHOWING.store(false, Ordering::SeqCst);
    }

    /// Presses and releases an unassigned key, so a held Alt isn't read as a lone tap.
    fn mask_alt() {
        let key = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: MENU_MASK,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        let inputs = [key(Default::default()), key(KEYEVENTF_KEYUP)];
        // SAFETY: two keyboard inputs, sized as SendInput expects.
        unsafe {
            SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }
}
