use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::state::Persisted;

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

/// One of Zephyr's own shortcuts. A new one needs a variant here, a place in [`Slot::ALL`]
/// and a row in [`Slot::spec`].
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
}

impl Slot {
    /// In the order they are checked.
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
            },
            Slot::Clipboard => Spec {
                does: "opens clipboard history",
                keys: |state| state.clipboard.shortcut.as_str(),
                on: |state| state.clipboard.enabled,
            },
            Slot::Notes => Spec {
                does: "opens notes",
                keys: |state| state.notes_shortcut.as_str(),
                on: |_| true,
            },
            Slot::Voice => Spec {
                does: "starts voice input",
                keys: |state| state.voice.shortcut.as_str(),
                on: |state| state.voice.enabled,
            },
            Slot::Dictate => Spec {
                does: "starts dictation",
                keys: |state| state.voice.dictate_shortcut.as_str(),
                on: |state| state.voice.enabled,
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

static CLIPBOARD_ID: AtomicU32 = AtomicU32::new(0);
static NOTES_ID: AtomicU32 = AtomicU32::new(0);
static VOICE_ID: AtomicU32 = AtomicU32::new(0);
static DICTATE_ID: AtomicU32 = AtomicU32::new(0);
/// Optional shortcuts besides the summon one. Bug captures aren't among them: Ctrl+Shift+S
/// and Ctrl+R work only inside Zephyr's windows (main.ts), so other apps keep them.
#[derive(Default, Clone, Copy)]
pub struct Extras<'a> {
    pub clipboard: Option<&'a str>,
    pub notes: Option<&'a str>,
    /// Hold-to-talk. Registered only while voice is on and the model is installed.
    pub voice: Option<&'a str>,
    /// Dictation, under the same condition as `voice`. Empty means no hotkey.
    pub dictate: Option<&'a str>,
    /// Hotkeys the user gave commands, apps and bookmarks.
    pub bindings: &'a [crate::state::Binding],
}

/// The registered binding hotkeys, by shortcut id, with what each runs.
fn bound() -> &'static Mutex<Vec<(u32, String)>> {
    static BOUND: OnceLock<Mutex<Vec<(u32, String)>>> = OnceLock::new();
    BOUND.get_or_init(Default::default)
}

/// Bindings whose hotkey couldn't be registered (another app holds it), by target.
fn failed() -> &'static Mutex<Vec<String>> {
    static FAILED: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    FAILED.get_or_init(Default::default)
}

/// What a pressed binding hotkey runs.
pub fn binding_for(shortcut: &Shortcut) -> Option<String> {
    bound()
        .lock()
        .ok()?
        .iter()
        .find(|(id, _)| *id == shortcut.id())
        .map(|(_, target)| target.clone())
}

/// The targets whose hotkey another app already holds, for Settings to point out.
pub fn failed_bindings() -> Vec<String> {
    failed()
        .lock()
        .map(|failed| failed.clone())
        .unwrap_or_default()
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

/// Lets go of every shortcut while Settings records a new one, so pressing a combo Zephyr
/// already uses (the summon key itself) is recorded instead of acted on. `register` takes
/// them back.
pub fn pause(app: &AppHandle) {
    RECORDING.store(true, Ordering::SeqCst);
    let _ = app.global_shortcut().unregister_all();
}

static RECORDING: AtomicBool = AtomicBool::new(false);

/// Whether a shortcut is being recorded (between `pause` and the next `register`). Presses
/// in that gap are ignored; on Windows, Alt+Space is handed to the page instead (window.rs).
pub fn recording() -> bool {
    RECORDING.load(Ordering::SeqCst)
}

/// Replaces the registered shortcuts with the summon shortcut and the optional ones. An
/// optional shortcut that can't be registered is logged, not fatal.
pub fn register(app: &AppHandle, shortcut: &str, extras: Extras<'_>) -> Result<(), String> {
    RECORDING.store(false, Ordering::SeqCst);
    let parsed = parse(shortcut)?;
    let shortcuts = app.global_shortcut();
    let _ = shortcuts.unregister_all();
    CLIPBOARD_ID.store(0, Ordering::SeqCst);
    NOTES_ID.store(0, Ordering::SeqCst);
    VOICE_ID.store(0, Ordering::SeqCst);
    DICTATE_ID.store(0, Ordering::SeqCst);
    // A summon key another app holds shouldn't take the other shortcuts down with it:
    // register the rest, then report it.
    let summon = shortcuts
        .register(parsed)
        .map_err(|err| format!("Couldn't register {shortcut}: {err}"));
    for (wanted, slot) in [
        (extras.clipboard, &CLIPBOARD_ID),
        (extras.notes, &NOTES_ID),
        (extras.voice, &VOICE_ID),
        (extras.dictate, &DICTATE_ID),
    ] {
        let Some(wanted) = wanted.filter(|value| !value.is_empty()) else {
            continue;
        };
        match parse(wanted).and_then(|extra| {
            shortcuts
                .register(extra)
                .map(|()| extra)
                .map_err(|err| format!("Couldn't register {wanted}: {err}"))
        }) {
            Ok(extra) => slot.store(extra.id(), Ordering::SeqCst),
            Err(err) => log::error!("{err}"),
        }
    }

    let mut registered = Vec::new();
    let mut failures = Vec::new();
    for binding in extras
        .bindings
        .iter()
        .filter(|binding| !binding.hotkey.is_empty())
    {
        match parse(&binding.hotkey).and_then(|hotkey| {
            shortcuts
                .register(hotkey)
                .map(|()| hotkey)
                .map_err(|err| format!("Couldn't register {}: {err}", binding.hotkey))
        }) {
            Ok(hotkey) => registered.push((hotkey.id(), binding.target.clone())),
            Err(err) => {
                log::error!("{err}");
                failures.push(binding.target.clone());
            }
        }
    }
    if let Ok(mut bound) = bound().lock() {
        *bound = registered;
    }
    if let Ok(mut failed) = failed().lock() {
        *failed = failures;
    }
    if DICTATE_ID.load(Ordering::SeqCst) != 0 {
        crate::dictate_window::prepare(app);
    }
    summon
}

pub fn is_notes(shortcut: &Shortcut) -> bool {
    let id = NOTES_ID.load(Ordering::SeqCst);
    id != 0 && shortcut.id() == id
}

pub fn is_clipboard(shortcut: &Shortcut) -> bool {
    let id = CLIPBOARD_ID.load(Ordering::SeqCst);
    id != 0 && shortcut.id() == id
}

pub fn is_voice(shortcut: &Shortcut) -> bool {
    let id = VOICE_ID.load(Ordering::SeqCst);
    id != 0 && shortcut.id() == id
}

pub fn is_dictate(shortcut: &Shortcut) -> bool {
    let id = DICTATE_ID.load(Ordering::SeqCst);
    id != 0 && shortcut.id() == id
}

fn parse(shortcut: &str) -> Result<Shortcut, String> {
    shortcut
        .parse()
        .map_err(|err| format!("Invalid shortcut: {err}"))
}

#[cfg(test)]
mod tests {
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
}
