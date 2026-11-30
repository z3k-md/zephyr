//! Zephyr's global shortcuts: the five named slots (summon, clipboard, notes, voice, dictate)
//! and the hotkeys the user gives commands, apps and bookmarks. Which keys each takes, whether
//! two of them clash, what is registered with the OS and what a press does are all here.
//!
//! A settings change that shortcuts depend on is saved through [`apply`]. Anything else that
//! changes what should be registered (startup, the speech model arriving or going) calls
//! [`refresh`]. Both hold a lock while they wait on the main thread for the OS, so they run
//! on a worker thread. The one exception is the first `refresh`, at startup, when nothing
//! else can be changing shortcuts yet.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::state::{AppState, Persisted};

/// Previous default, kept so existing installs pick up the new one.
pub const LEGACY_DEFAULT_SHORTCUT: &str = "ctrl+shift+space";

/// The key immediately left of Space: Command on a Mac keyboard, Alt on a PC keyboard.
#[cfg(target_os = "macos")]
pub const DEFAULT_SHORTCUT: &str = "command+space";

#[cfg(not(target_os = "macos"))]
pub const DEFAULT_SHORTCUT: &str = "alt+space";

/// Hold-to-talk. Same canonical form as the other shortcuts (`ctrl+alt+space`).
#[cfg(target_os = "macos")]
pub const DEFAULT_VOICE_SHORTCUT: &str = "control+shift+space";

#[cfg(not(target_os = "macos"))]
pub const DEFAULT_VOICE_SHORTCUT: &str = "ctrl+alt+space";

/// Dictation. Hold to talk, or tap to leave it running. Empty in settings means no hotkey.
#[cfg(target_os = "macos")]
pub const DEFAULT_DICTATE_SHORTCUT: &str = "control+alt+d";

#[cfg(not(target_os = "macos"))]
pub const DEFAULT_DICTATE_SHORTCUT: &str = "ctrl+alt+d";

pub fn canonical_shortcut(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("A shortcut is required".into());
    }
    parse(trimmed)?;
    Ok(trimmed.to_string())
}

/// A shortcut that may be left unset: empty for none, otherwise checked like
/// [`canonical_shortcut`].
pub fn optional_shortcut(input: &str) -> Result<String, String> {
    if input.trim().is_empty() {
        Ok(String::new())
    } else {
        canonical_shortcut(input)
    }
}

/// One of Zephyr's own shortcuts. A new one needs a variant here, a place in [`Slot::ALL`],
/// a row in [`Slot::spec`] and what its press does in [`Slot::act`]. Bug captures aren't
/// among them: Ctrl+Shift+S and Ctrl+R work only inside Zephyr's windows (main.ts), so other
/// apps keep them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Opens or closes the bar. The only one that must be set.
    Summon,
    Clipboard,
    Notes,
    /// Hold-to-talk into the bar.
    Voice,
    /// Hold or tap to dictate into the app in front.
    Dictate,
}

/// What everything else here needs to know about a slot.
struct Spec {
    /// Finishes "That shortcut already …" when something else asks for its keys.
    does: &'static str,
    /// Its keys as saved; empty for none.
    keys: fn(&Persisted) -> &str,
    /// Whether what it belongs to is switched on.
    on: fn(&Persisted) -> bool,
    /// Whether it is registered only once the speech model is on disk.
    needs_model: bool,
    /// Whether it is held down to talk, so letting go of it matters too.
    held: bool,
}

impl Slot {
    /// In the order they are checked and registered.
    const ALL: [Slot; 5] = [
        Slot::Summon,
        Slot::Clipboard,
        Slot::Notes,
        Slot::Voice,
        Slot::Dictate,
    ];

    fn spec(self) -> Spec {
        match self {
            Slot::Summon => Spec {
                does: "opens the bar",
                keys: |state| state.summon_shortcut.as_str(),
                on: |_| true,
                needs_model: false,
                held: false,
            },
            Slot::Clipboard => Spec {
                does: "opens clipboard history",
                keys: |state| state.clipboard.shortcut.as_str(),
                on: |state| state.clipboard.enabled,
                needs_model: false,
                held: false,
            },
            Slot::Notes => Spec {
                does: "opens notes",
                keys: |state| state.notes_shortcut.as_str(),
                on: |_| true,
                needs_model: false,
                held: false,
            },
            Slot::Voice => Spec {
                does: "starts voice input",
                keys: |state| state.voice.shortcut.as_str(),
                on: |state| state.voice.enabled,
                needs_model: true,
                held: true,
            },
            Slot::Dictate => Spec {
                does: "starts dictation",
                keys: |state| state.voice.dictate_shortcut.as_str(),
                on: |state| state.voice.enabled,
                needs_model: true,
                held: true,
            },
        }
    }

    /// Its keys while what it belongs to is switched on and a shortcut is set. Nothing else
    /// may take these, whether or not the OS has them yet.
    fn taken(self, state: &Persisted) -> Option<&str> {
        let spec = self.spec();
        let keys = (spec.keys)(state).trim();
        ((spec.on)(state) && !keys.is_empty()).then_some(keys)
    }

    /// Its keys when they should be registered: taken, and for the two that listen, the
    /// speech model is on disk.
    fn live(self, state: &Persisted, model_installed: bool) -> Option<&str> {
        self.taken(state)
            .filter(|_| model_installed || !self.spec().needs_model)
    }

    /// Does what a press of this shortcut is for, or a release of one that is held. Kept
    /// apart from [`Slot::spec`], which the tests read: a test binary that links the window
    /// code doesn't start on Windows.
    fn act(self, app: &AppHandle, state: ShortcutState) {
        use ShortcutState::{Pressed, Released};
        match (self, state) {
            (Slot::Summon, Pressed) => crate::bar::toggle(app),
            (Slot::Clipboard, Pressed) => crate::bar::open_on(app, crate::bar::View::Clipboard),
            (Slot::Notes, Pressed) => open_notes(app),
            (Slot::Voice, Pressed) => crate::voice::session::press(app),
            (Slot::Voice, Released) => crate::voice::session::release(),
            (Slot::Dictate, Pressed) => crate::voice::session::dictate_press(app),
            (Slot::Dictate, Released) => crate::voice::session::dictate_release(),
            (Slot::Summon | Slot::Clipboard | Slot::Notes, Released) => {}
        }
    }
}

/// The notes shortcut. Off the main thread, since it may build the window.
fn open_notes(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(err) = crate::note_windows::show(&app, None) {
            log::error!("couldn't open notes: {err}");
        }
    });
}

/// The one message for keys already in use. `does` finishes it: "opens notes", "runs Spotify".
pub fn in_use(does: &str) -> String {
    format!("That shortcut already {does}")
}

/// Checks a slot's keys, as `state` has them, against everything else that takes keys: the
/// other slots that are switched on, and the bindings' hotkeys. A slot that is switched off
/// or has no shortcut takes no keys, so it clashes with nothing.
pub fn check(state: &Persisted, slot: Slot) -> Result<(), String> {
    let Some(keys) = slot.taken(state) else {
        return Ok(());
    };
    for other in Slot::ALL {
        if other != slot && other.taken(state).is_some_and(|held| clashes(held, keys)) {
            return Err(in_use(other.spec().does));
        }
    }
    match state
        .bindings
        .iter()
        .find(|binding| clashes(&binding.hotkey, keys))
    {
        Some(binding) => Err(in_use(&format!("runs {}", binding.label))),
        None => Ok(()),
    }
}

/// The keys Zephyr's own shortcuts take, each with how [`in_use`] ends for it. A binding's
/// hotkey is checked against these.
pub fn taken(state: &Persisted) -> Vec<(&str, &'static str)> {
    Slot::ALL
        .into_iter()
        .filter_map(|slot| Some((slot.taken(state)?, slot.spec().does)))
        .collect()
}

/// Whether two shortcuts are the same keys, however they were written.
pub fn same(a: &str, b: &str) -> bool {
    matches!((parse(a), parse(b)), (Ok(a), Ok(b)) if a.id() == b.id())
}

/// Whether two shortcuts would take the same keys; an empty one (none set) clashes with
/// nothing. [`check`] and the bindings compare keys through this.
pub fn clashes(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && !b.trim().is_empty() && same(a.trim(), b.trim())
}

fn parse(shortcut: &str) -> Result<Shortcut, String> {
    shortcut
        .parse()
        .map_err(|err| format!("Invalid shortcut: {err}"))
}

/// What a registered shortcut belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Owner {
    Slot(Slot),
    /// A binding, by its target.
    Binding(String),
}

/// What a press or release asks for.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Press(Slot),
    Release(Slot),
    /// Run a binding's target.
    Run(String),
}

/// The OS side of global hotkeys: the plugin in the app, a list in tests.
trait Hotkeys {
    fn register(&self, keys: Shortcut) -> Result<(), String>;
    fn unregister_all(&self);
}

struct Plugin<'a>(&'a AppHandle);

impl Hotkeys for Plugin<'_> {
    fn register(&self, keys: Shortcut) -> Result<(), String> {
        self.0
            .global_shortcut()
            .register(keys)
            .map_err(|err| err.to_string())
    }

    fn unregister_all(&self) {
        let _ = self.0.global_shortcut().unregister_all();
    }
}

/// Everything that should be registered for these settings: the slots that are live, then
/// the bindings that have a hotkey.
fn wanted(state: &Persisted, model_installed: bool) -> Vec<(Owner, &str)> {
    let slots = Slot::ALL
        .into_iter()
        .filter_map(|slot| Some((Owner::Slot(slot), slot.live(state, model_installed)?)));
    let bindings = state
        .bindings
        .iter()
        .filter(|binding| !binding.hotkey.is_empty())
        .map(|binding| {
            (
                Owner::Binding(binding.target.clone()),
                binding.hotkey.as_str(),
            )
        });
    slots.chain(bindings).collect()
}

/// What the OS has registered for Zephyr, and what each registration is for.
struct Registry {
    /// Held for a whole change, so one finishes before the next reads the saved settings.
    changing: Mutex<()>,
    /// The shortcuts the OS gave us, by id, with what each belongs to.
    held: Mutex<Vec<(u32, Owner)>>,
    /// Bindings whose hotkey couldn't be registered (another app holds it), by target.
    failed: Mutex<Vec<String>>,
    /// Whether Settings is recording a shortcut. Registering ends it: a save made while
    /// recording is what the recording was for.
    recording: AtomicBool,
}

static REGISTRY: Registry = Registry::new();

/// A panic elsewhere leaves these lists as they were last written, which is still what the
/// OS has, so a poisoned lock is used as it is.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Registry {
    const fn new() -> Self {
        Self {
            changing: Mutex::new(()),
            held: Mutex::new(Vec::new()),
            failed: Mutex::new(Vec::new()),
            recording: AtomicBool::new(false),
        }
    }

    /// A settings change the user made: checks it, registers what it asks for, then saves
    /// it. A change that sets a summon shortcut the OS won't give, or that can't be saved,
    /// is refused: the old shortcuts are registered again and nothing is saved.
    fn apply(
        &self,
        os: &dyn Hotkeys,
        store: &AppState,
        model_installed: bool,
        change: impl Fn(&mut Persisted) -> Result<(), String>,
    ) -> Result<Persisted, String> {
        let _changing = lock(&self.changing);
        let previous = store.snapshot()?;
        let mut next = Persisted::clone(&previous);
        change(&mut next)?;
        let saved = match self.register(os, &next, model_installed) {
            Err(err) if !same(&previous.summon_shortcut, &next.summon_shortcut) => Err(err),
            summon => {
                // A summon shortcut another app already held is no reason to refuse some
                // other setting, so it is logged, as it is at startup.
                if let Err(err) = summon {
                    log::error!("{err}");
                }
                store.update(&change)
            }
        };
        if saved.is_err()
            && let Err(err) = self.register(os, &previous, model_installed)
        {
            log::error!("couldn't put the summon shortcut back: {err}");
        }
        saved
    }

    /// Makes the OS match the saved settings: nothing registered while Settings records a
    /// shortcut, otherwise what they ask for. Nothing the user just changed, so a summon
    /// shortcut that can't be registered is only logged.
    fn refresh(&self, os: &dyn Hotkeys, store: &AppState, model_installed: bool) {
        let _changing = lock(&self.changing);
        if self.recording() {
            os.unregister_all();
            return;
        }
        let registered = store
            .snapshot()
            .and_then(|state| self.register(os, &state, model_installed));
        if let Err(err) = registered {
            log::error!("{err}");
        }
    }

    /// Replaces what the OS has with what `state` asks for. One that can't be registered is
    /// logged and the rest still are, so a summon shortcut another app holds doesn't take
    /// the others down. Its error is what comes back.
    fn register(
        &self,
        os: &dyn Hotkeys,
        state: &Persisted,
        model_installed: bool,
    ) -> Result<(), String> {
        self.recording.store(false, Ordering::SeqCst);
        os.unregister_all();
        let mut held = Vec::new();
        let mut failed = Vec::new();
        let mut summon = Ok(());
        for (owner, keys) in wanted(state, model_installed) {
            let registered = parse(keys).and_then(|shortcut| {
                os.register(shortcut)
                    .map(|()| shortcut.id())
                    .map_err(|err| format!("Couldn't register {keys}: {err}"))
            });
            match (registered, owner) {
                (Ok(id), owner) => held.push((id, owner)),
                (Err(err), Owner::Slot(Slot::Summon)) => summon = Err(err),
                (Err(err), Owner::Slot(_)) => log::error!("{err}"),
                (Err(err), Owner::Binding(target)) => {
                    log::error!("{err}");
                    failed.push(target);
                }
            }
        }
        *lock(&self.held) = held;
        *lock(&self.failed) = failed;
        summon
    }

    fn set_recording(&self, recording: bool) {
        self.recording.store(recording, Ordering::SeqCst);
    }

    fn recording(&self) -> bool {
        self.recording.load(Ordering::SeqCst)
    }

    fn failed_bindings(&self) -> Vec<String> {
        lock(&self.failed).clone()
    }

    fn holds(&self, slot: Slot) -> bool {
        lock(&self.held)
            .iter()
            .any(|(_, owner)| *owner == Owner::Slot(slot))
    }

    /// What a press or release of the shortcut with this id asks for. Nothing while a
    /// shortcut is being recorded, and nothing for letting go of one that isn't held.
    fn resolve(&self, id: u32, state: ShortcutState) -> Option<Action> {
        if self.recording() {
            return None;
        }
        let owner = lock(&self.held)
            .iter()
            .find(|(held, _)| *held == id)
            .map(|(_, owner)| owner.clone())?;
        match (owner, state) {
            (Owner::Slot(slot), ShortcutState::Pressed) => Some(Action::Press(slot)),
            (Owner::Slot(slot), ShortcutState::Released) => {
                slot.spec().held.then_some(Action::Release(slot))
            }
            (Owner::Binding(target), ShortcutState::Pressed) => Some(Action::Run(target)),
            (Owner::Binding(_), ShortcutState::Released) => None,
        }
    }
}

/// Saves a settings change that shortcuts depend on: it is checked, what it asks for is
/// registered, and then it is saved. A change that sets a summon shortcut the OS won't give,
/// or that can't be saved, comes back as an error with the saved settings and the registered
/// shortcuts both as they were.
///
/// `change` runs twice, once to check and once to save, so all it does is edit the settings
/// it is handed.
pub fn apply(
    app: &AppHandle,
    change: impl Fn(&mut Persisted) -> Result<(), String>,
) -> Result<Persisted, String> {
    let saved = REGISTRY.apply(
        &Plugin(app),
        &app.state::<AppState>(),
        crate::voice::model_installed(),
        change,
    );
    prepare_dictation(app);
    saved
}

/// Makes the OS match the saved settings: at startup, and when the speech model arrives or
/// goes. A shortcut that can't be registered is logged. At startup this comes after
/// `voice::init`, which is what knows whether the model is installed.
pub fn refresh(app: &AppHandle) {
    REGISTRY.refresh(
        &Plugin(app),
        &app.state::<AppState>(),
        crate::voice::model_installed(),
    );
    prepare_dictation(app);
}

/// Builds the dictation pill while its shortcut is registered, so its page is listening
/// before the first press.
fn prepare_dictation(app: &AppHandle) {
    if REGISTRY.holds(Slot::Dictate) {
        crate::dictate_window::prepare(app);
    }
}

/// Settings started or stopped recording a shortcut. While it records, Zephyr lets go of
/// every shortcut, so pressing a combo it already uses (the summon key itself) is recorded
/// instead of acted on. Presses are ignored from this call on; the OS follows on a worker
/// thread, so this is safe on the main one.
pub fn set_recording(app: &AppHandle, recording: bool) {
    REGISTRY.set_recording(recording);
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || refresh(&app));
}

/// Whether a shortcut is being recorded. Presses meanwhile are ignored; on Windows,
/// Alt+Space is handed to the page instead (window.rs).
pub fn recording() -> bool {
    REGISTRY.recording()
}

/// The targets whose hotkey another app already holds, for Settings to point out.
pub fn failed_bindings() -> Vec<String> {
    REGISTRY.failed_bindings()
}

/// The plugin's handler: does what the pressed or released shortcut is for.
///
/// Releases arrive on both platforms (global-hotkey 0.8): Windows polls the main key with
/// GetAsyncKeyState after WM_HOTKEY, and macOS registers kEventHotKeyReleased.
pub fn handle(app: &AppHandle, shortcut: &Shortcut, state: ShortcutState) {
    match REGISTRY.resolve(shortcut.id(), state) {
        Some(Action::Press(slot)) => slot.act(app, ShortcutState::Pressed),
        Some(Action::Release(slot)) => slot.act(app, ShortcutState::Released),
        Some(Action::Run(target)) => {
            // Off the main thread, on one that may block: a note or a launch may build a
            // window, and a bookmark waits on the browser extension.
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                crate::commands::shortcuts::run_binding(&app, &target);
            });
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use super::*;
    use crate::clipboard::ClipboardSettings;
    use crate::state::{Binding, VoiceSettings};

    #[test]
    fn the_default_summon_shortcut_parses() {
        assert!(canonical_shortcut(DEFAULT_SHORTCUT).is_ok());
        assert!(canonical_shortcut(DEFAULT_VOICE_SHORTCUT).is_ok());
        assert!(canonical_shortcut(DEFAULT_DICTATE_SHORTCUT).is_ok());
        assert!(canonical_shortcut("control+shift+space").is_ok());
        assert!(canonical_shortcut("ctrl+alt+space").is_ok());
        assert!(canonical_shortcut("alt+space").is_ok());
        assert!(canonical_shortcut("command+space").is_ok());
        assert!(canonical_shortcut("ctrl+alt+k").is_ok());
        // The Settings recorder writes ⌘ as "super".
        assert!(canonical_shortcut("super+shift+v").is_ok());
        assert!(canonical_shortcut("not a shortcut").is_err());
    }

    #[test]
    fn clashes_compare_keys_not_text() {
        assert!(clashes("Ctrl+Alt+N", "ctrl+alt+n"));
        assert!(clashes("shift+alt+v", " alt+shift+v "));
        assert!(!clashes("ctrl+alt+n", "ctrl+alt+m"));
        assert!(!clashes("", ""));
        assert!(!clashes("ctrl+alt+n", ""));
    }

    fn binding(target: &str, label: &str, hotkey: &str) -> Binding {
        Binding {
            target: target.into(),
            label: label.into(),
            hotkey: hotkey.into(),
            ..Binding::default()
        }
    }

    /// Every slot switched on with keys of its own, and one binding.
    fn settings() -> Persisted {
        let mut state = Persisted::fresh();
        state.summon_shortcut = "ctrl+alt+k".into();
        state.clipboard.enabled = true;
        state.clipboard.shortcut = "ctrl+shift+v".into();
        state.notes_shortcut = "ctrl+alt+n".into();
        state.voice = VoiceSettings {
            enabled: true,
            shortcut: "ctrl+alt+space".into(),
            dictate_shortcut: "ctrl+alt+d".into(),
        };
        state.bindings = vec![binding("app:code", "Code", "ctrl+alt+c")];
        state
    }

    /// Who is asking for keys: a slot, or a binding by its target.
    #[derive(Debug, Clone, Copy)]
    enum Asker {
        Slot(Slot),
        Binding(&'static str),
    }

    /// Asks for `keys` the way a save from Settings does, leaving `state` as it was.
    fn ask(state: &Persisted, asker: Asker, keys: &str) -> Result<(), String> {
        let mut next = state.clone();
        let voice = next.voice.clone();
        let keys = keys.to_string();
        match asker {
            Asker::Slot(Slot::Summon) => next.set_general(keys, false),
            Asker::Slot(Slot::Clipboard) => {
                let clipboard = ClipboardSettings {
                    shortcut: keys,
                    ..next.clipboard.clone()
                };
                next.set_clipboard(clipboard)
            }
            Asker::Slot(Slot::Notes) => next.set_notes_shortcut(keys),
            Asker::Slot(Slot::Voice) => next.set_voice(voice.enabled, keys, voice.dictate_shortcut),
            Asker::Slot(Slot::Dictate) => next.set_voice(voice.enabled, voice.shortcut, keys),
            Asker::Binding(target) => {
                let asking = binding(target, "New", &keys);
                crate::bindings::upsert(&next.bindings, asking, &taken(&next)).map(|_| ())
            }
        }
    }

    #[test]
    fn keys_in_use_are_refused_whoever_asks() {
        let state = settings();
        // Who has which keys, written another way than they are saved, and what asking for
        // them says.
        let holders = [
            (
                Asker::Slot(Slot::Summon),
                "Alt+Ctrl+K",
                "That shortcut already opens the bar",
            ),
            (
                Asker::Slot(Slot::Clipboard),
                "Shift+Ctrl+V",
                "That shortcut already opens clipboard history",
            ),
            (
                Asker::Slot(Slot::Notes),
                "CTRL+ALT+N",
                "That shortcut already opens notes",
            ),
            (
                Asker::Slot(Slot::Voice),
                "alt+ctrl+space",
                "That shortcut already starts voice input",
            ),
            (
                Asker::Slot(Slot::Dictate),
                "Alt+Ctrl+D",
                "That shortcut already starts dictation",
            ),
            (
                Asker::Binding("app:code"),
                " alt+ctrl+c ",
                "That shortcut already runs Code",
            ),
        ];
        for (asking, (asker, ..)) in holders.iter().enumerate() {
            for (holding, (_, keys, message)) in holders.iter().enumerate() {
                let expected = if asking == holding {
                    Ok(())
                } else {
                    Err(message.to_string())
                };
                assert_eq!(
                    ask(&state, *asker, keys),
                    expected,
                    "{asker:?} asks for {keys}"
                );
            }
            assert_eq!(ask(&state, *asker, "ctrl+alt+f9"), Ok(()), "{asker:?}");
        }
    }

    #[test]
    fn a_shortcut_that_is_off_or_unset_takes_no_keys() {
        let mut state = settings();
        state.clipboard.enabled = false;
        state.voice.enabled = false;
        let others = [
            Asker::Slot(Slot::Summon),
            Asker::Slot(Slot::Notes),
            Asker::Binding("app:new"),
        ];
        for asker in others {
            for keys in ["ctrl+shift+v", "ctrl+alt+space", "ctrl+alt+d"] {
                assert_eq!(
                    ask(&state, asker, keys),
                    Ok(()),
                    "{asker:?} asks for {keys}"
                );
            }
        }

        // While it is off it can be saved with keys something else has. Switching it on is
        // what gets refused.
        assert_eq!(
            ask(&state, Asker::Slot(Slot::Clipboard), "ctrl+alt+n"),
            Ok(())
        );
        assert_eq!(ask(&state, Asker::Slot(Slot::Voice), "ctrl+alt+k"), Ok(()));
        state.clipboard.shortcut = "ctrl+alt+n".into();
        let on = ClipboardSettings {
            enabled: true,
            ..state.clipboard.clone()
        };
        assert_eq!(
            state.clone().set_clipboard(on),
            Err("That shortcut already opens notes".to_string())
        );
        assert_eq!(
            state
                .clone()
                .set_voice(true, "ctrl+alt+k".into(), String::new()),
            Err("That shortcut already opens the bar".to_string())
        );

        // No shortcut clashes with nothing, however many are unset.
        let mut unset = settings();
        unset.voice.dictate_shortcut.clear();
        assert_eq!(ask(&unset, Asker::Slot(Slot::Notes), ""), Ok(()));
        assert_eq!(ask(&unset, Asker::Slot(Slot::Clipboard), " "), Ok(()));
        assert!(taken(&unset).iter().all(|(keys, _)| !keys.is_empty()));
    }

    #[test]
    fn a_refused_shortcut_leaves_the_settings_alone() {
        let mut state = settings();
        let before = serde_json::to_value(&state).unwrap();
        assert!(state.set_general("ctrl+alt+n".into(), true).is_err());
        assert!(state.set_notes_shortcut("ctrl+alt+k".into()).is_err());
        assert!(
            state
                .set_voice(true, "ctrl+alt+n".into(), "ctrl+alt+k".into())
                .is_err()
        );
        let clipboard = ClipboardSettings {
            shortcut: "ctrl+alt+c".into(),
            ..state.clipboard.clone()
        };
        assert!(state.set_clipboard(clipboard).is_err());
        assert_eq!(serde_json::to_value(&state).unwrap(), before);
    }

    /// Stands in for the OS: keeps what is registered, and refuses keys another app holds.
    #[derive(Default)]
    struct Os {
        held: RefCell<Vec<u32>>,
        elsewhere: RefCell<Vec<u32>>,
    }

    impl Os {
        /// Another app takes these keys, so registering them fails from now on.
        fn take_elsewhere(&self, keys: &str) {
            self.elsewhere.borrow_mut().push(id(keys));
        }

        fn has(&self, keys: &str) -> bool {
            self.held.borrow().contains(&id(keys))
        }

        fn has_all(&self, keys: &[&str]) -> bool {
            keys.iter().all(|keys| self.has(keys))
        }

        fn count(&self) -> usize {
            self.held.borrow().len()
        }
    }

    impl Hotkeys for Os {
        fn register(&self, keys: Shortcut) -> Result<(), String> {
            let id = keys.id();
            if self.elsewhere.borrow().contains(&id) {
                return Err("another app has it".into());
            }
            if self.held.borrow().contains(&id) {
                return Err("already registered".into());
            }
            self.held.borrow_mut().push(id);
            Ok(())
        }

        fn unregister_all(&self) {
            self.held.borrow_mut().clear();
        }
    }

    fn id(keys: &str) -> u32 {
        parse(keys).unwrap().id()
    }

    /// A settings file in a temp folder of its own, gone when the test ends.
    struct Saved {
        dir: PathBuf,
        store: AppState,
    }

    impl Saved {
        fn new(name: &str, state: &Persisted) -> Self {
            let dir = Self::dir(name);
            let store = AppState::load(dir.join("state.json"));
            store
                .update(|saved| {
                    *saved = state.clone();
                    Ok(())
                })
                .unwrap();
            Self { dir, store }
        }

        /// Default settings that can't be saved: the folder the file belongs in is a file.
        fn unwritable(name: &str) -> Self {
            let dir = Self::dir(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("blocked"), b"").unwrap();
            let store = AppState::load(dir.join("blocked").join("state.json"));
            Self { dir, store }
        }

        fn dir(name: &str) -> PathBuf {
            std::env::temp_dir().join(format!("zephyr-shortcut-{name}-{}", std::process::id()))
        }
    }

    impl Drop for Saved {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Zephyr just started with `state` saved and the speech model installed.
    fn started(name: &str, state: &Persisted) -> (Registry, Os, Saved) {
        let (registry, os, saved) = (Registry::new(), Os::default(), Saved::new(name, state));
        registry.refresh(&os, &saved.store, true);
        (registry, os, saved)
    }

    fn press(registry: &Registry, keys: &str) -> Option<Action> {
        registry.resolve(id(keys), ShortcutState::Pressed)
    }

    fn release(registry: &Registry, keys: &str) -> Option<Action> {
        registry.resolve(id(keys), ShortcutState::Released)
    }

    /// The keys `settings()` asks for: the five slots in order, then the binding.
    const KEYS: [&str; 6] = [
        "ctrl+alt+k",
        "ctrl+shift+v",
        "ctrl+alt+n",
        "ctrl+alt+space",
        "ctrl+alt+d",
        "ctrl+alt+c",
    ];

    #[test]
    fn what_is_switched_on_and_set_is_registered() {
        let (registry, os, saved) = started("live", &settings());
        assert!(os.has_all(&KEYS));

        // Hold-to-talk and dictation wait for the speech model.
        registry.refresh(&os, &saved.store, false);
        assert!(!os.has("ctrl+alt+space") && !os.has("ctrl+alt+d"));
        assert_eq!(os.count(), 4);

        // Switched off or unset, a shortcut is let go.
        let mut quiet = settings();
        quiet.clipboard.enabled = false;
        quiet.voice.enabled = false;
        quiet.notes_shortcut.clear();
        quiet.bindings[0].hotkey.clear();
        saved
            .store
            .update(|saved| {
                *saved = quiet.clone();
                Ok(())
            })
            .unwrap();
        registry.refresh(&os, &saved.store, true);
        assert!(os.has("ctrl+alt+k"));
        assert_eq!(os.count(), 1);
    }

    #[test]
    fn a_saved_change_is_registered() {
        let (registry, os, saved) = started("saved", &settings());
        let snapshot = registry
            .apply(&os, &saved.store, true, |state| {
                state.set_notes_shortcut("ctrl+alt+m".into())
            })
            .unwrap();
        assert_eq!(snapshot.notes_shortcut, "ctrl+alt+m");
        assert_eq!(saved.store.snapshot().unwrap().notes_shortcut, "ctrl+alt+m");
        assert!(os.has("ctrl+alt+m") && !os.has("ctrl+alt+n"));
        assert_eq!(
            press(&registry, "ctrl+alt+m"),
            Some(Action::Press(Slot::Notes))
        );
        assert_eq!(press(&registry, "ctrl+alt+n"), None);
    }

    #[test]
    fn a_change_that_clashes_is_refused_and_nothing_moves() {
        let (registry, os, saved) = started("clash", &settings());
        let refused = registry.apply(&os, &saved.store, true, |state| {
            state.set_notes_shortcut("ctrl+alt+k".into())
        });
        assert_eq!(
            refused.err(),
            Some("That shortcut already opens the bar".to_string())
        );
        assert!(os.has_all(&KEYS));
        assert_eq!(saved.store.snapshot().unwrap().notes_shortcut, "ctrl+alt+n");
    }

    #[test]
    fn a_summon_shortcut_the_os_refuses_changes_nothing() {
        let (registry, os, saved) = started("refused", &settings());
        os.take_elsewhere("ctrl+alt+j");
        let refused = registry.apply(&os, &saved.store, true, |state| {
            state.set_general("ctrl+alt+j".into(), true)
        });
        assert!(refused.unwrap_err().contains("ctrl+alt+j"));

        let after = saved.store.snapshot().unwrap();
        assert_eq!(after.summon_shortcut, "ctrl+alt+k");
        assert!(!after.launch_at_startup);
        assert!(os.has_all(&KEYS));
        assert_eq!(
            press(&registry, "ctrl+alt+k"),
            Some(Action::Press(Slot::Summon))
        );
    }

    #[test]
    fn a_summon_shortcut_another_app_holds_leaves_the_rest_working() {
        let (registry, os, saved) = (
            Registry::new(),
            Os::default(),
            Saved::new("held-elsewhere", &settings()),
        );
        os.take_elsewhere("ctrl+alt+k");
        registry.refresh(&os, &saved.store, true);
        assert!(!os.has("ctrl+alt+k"));
        assert!(os.has_all(&KEYS[1..]));
        assert_eq!(
            press(&registry, "ctrl+alt+n"),
            Some(Action::Press(Slot::Notes))
        );

        // Other settings still save, and so does moving the summon shortcut to free keys.
        let notes = registry.apply(&os, &saved.store, true, |state| {
            state.set_notes_shortcut("ctrl+alt+m".into())
        });
        assert_eq!(notes.unwrap().notes_shortcut, "ctrl+alt+m");
        assert!(os.has("ctrl+alt+m"));
        let summon = registry.apply(&os, &saved.store, true, |state| {
            state.set_general("ctrl+alt+j".into(), false)
        });
        assert_eq!(summon.unwrap().summon_shortcut, "ctrl+alt+j");
        assert!(os.has("ctrl+alt+j"));
    }

    #[test]
    fn a_save_that_fails_puts_the_old_shortcuts_back() {
        let (registry, os, saved) = (Registry::new(), Os::default(), Saved::unwritable("unsaved"));
        registry.refresh(&os, &saved.store, true);
        let before = saved.store.snapshot().unwrap();
        assert!(os.has(&before.notes_shortcut));

        let failed = registry.apply(&os, &saved.store, true, |state| {
            state.set_notes_shortcut("ctrl+alt+f9".into())
        });
        assert!(failed.is_err());
        assert!(os.has(&before.notes_shortcut) && !os.has("ctrl+alt+f9"));
        assert_eq!(
            saved.store.snapshot().unwrap().notes_shortcut,
            before.notes_shortcut
        );
    }

    #[test]
    fn a_hotkey_another_app_holds_is_reported_and_the_rest_register() {
        let mut state = settings();
        state
            .bindings
            .push(binding("app:mail", "Mail", "ctrl+alt+m"));
        let (registry, os, saved) = (Registry::new(), Os::default(), Saved::new("hotkey", &state));
        os.take_elsewhere("ctrl+alt+m");
        os.take_elsewhere("ctrl+alt+n");
        registry.refresh(&os, &saved.store, true);
        // Only bindings are reported; Settings has nowhere to show a slot's.
        assert_eq!(registry.failed_bindings(), ["app:mail"]);
        assert_eq!(os.count(), 5);
        assert_eq!(
            press(&registry, "ctrl+alt+c"),
            Some(Action::Run("app:code".into()))
        );

        // Once the other app lets go, the next registration has them.
        os.elsewhere.borrow_mut().clear();
        registry.refresh(&os, &saved.store, true);
        assert!(registry.failed_bindings().is_empty());
        assert!(os.has("ctrl+alt+m") && os.has("ctrl+alt+n"));
    }

    #[test]
    fn presses_and_releases_reach_what_the_shortcut_is_for() {
        let (registry, _os, _saved) = started("dispatch", &settings());
        let slots = [
            Slot::Summon,
            Slot::Clipboard,
            Slot::Notes,
            Slot::Voice,
            Slot::Dictate,
        ];
        for (slot, keys) in slots.into_iter().zip(KEYS) {
            assert_eq!(press(&registry, keys), Some(Action::Press(slot)), "{keys}");
            // Only the two that are held do anything when let go.
            let held = matches!(slot, Slot::Voice | Slot::Dictate);
            assert_eq!(
                release(&registry, keys),
                held.then_some(Action::Release(slot)),
                "{keys}"
            );
        }
        assert_eq!(
            press(&registry, "ctrl+alt+c"),
            Some(Action::Run("app:code".into()))
        );
        assert_eq!(release(&registry, "ctrl+alt+c"), None);
        // Keys that aren't Zephyr's do nothing.
        assert_eq!(press(&registry, "ctrl+alt+f9"), None);
    }

    #[test]
    fn nothing_is_registered_while_a_shortcut_is_recorded() {
        let (registry, os, saved) = started("recording", &settings());
        registry.set_recording(true);
        // Presses are ignored at once, before the OS has let go.
        assert_eq!(press(&registry, "ctrl+alt+k"), None);
        registry.refresh(&os, &saved.store, true);
        assert_eq!(os.count(), 0);
        assert!(registry.recording());

        registry.set_recording(false);
        registry.refresh(&os, &saved.store, true);
        assert!(os.has_all(&KEYS));
        assert_eq!(
            press(&registry, "ctrl+alt+k"),
            Some(Action::Press(Slot::Summon))
        );

        // Saving what was recorded ends the recording, before Settings says it has.
        registry.set_recording(true);
        registry.refresh(&os, &saved.store, true);
        registry
            .apply(&os, &saved.store, true, |state| {
                state.set_notes_shortcut("ctrl+alt+m".into())
            })
            .unwrap();
        assert!(!registry.recording());
        assert!(os.has("ctrl+alt+m") && os.has("ctrl+alt+k"));
    }
}
