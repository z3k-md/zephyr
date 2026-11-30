//! The app's voice session: where keys come in, and where a hold reaches the rest of the
//! app.
//!
//! What a hold does is decided in [`super::hold`]. This is the part around it: the entry
//! functions the shortcuts, the keyboard hook and the commands call, the thread that does
//! what the hold asks for, and the functions that show the bar and the pill, tell their
//! pages, and paste.
//!
//! A key is fed to the hold on the thread that saw it, so the microphone closes there,
//! the moment the key comes up. Everything else happens in order on the voice thread:
//! the microphone opens, windows show, pages hear about it, words are pasted. The model
//! runs on [`SpeechThread`]'s own thread. Recording starts on key down, while the model
//! is still loading, so the start of the sentence is not dropped.
//!
//! The microphone is opened only from a press and closed on release, cancel, or the
//! hold's cap. Audio and transcript text are never logged.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use super::capture::Microphone;
use super::driver::Driver;
use super::engine::SpeechThread;
use super::hold::{
    BarEvent, Effect, Event, Hide, Key, Outcome, PillEvent, Placed, Policy, Scene, Stage, Taking,
};
use super::model_installed;
use super::ports::Reply;
use super::target::Target;
use crate::state::AppState;
use crate::{shortcut, window};

static SESSION: OnceLock<Session> = OnceLock::new();

struct Session {
    driver: Arc<Driver<Microphone, SpeechThread>>,
    /// Wakes the voice thread.
    wake: Sender<Wake>,
    /// Whoever is waiting for the model to be dropped.
    unloading: Arc<Mutex<Option<Sender<()>>>>,
}

enum Wake {
    /// The hold was fed on another thread and may have asked for something.
    Fed,
    /// The model answered.
    Speech(Reply),
}

pub fn press(app: &AppHandle) {
    session(app).feed(Event::Key(Key::BarDown));
}

/// Closes the microphone on this thread and finishes the hold. A release while dictation
/// owns the microphone is ignored.
pub fn release() {
    feed(Event::Key(Key::BarUp));
}

/// Starts dictation, or finishes a tapped one. A press during any other hold is ignored.
pub fn dictate_press(app: &AppHandle) {
    session(app).feed(Event::Key(Key::DictateDown));
}

/// A quick release leaves the dictation listening. A longer one finishes it. The release
/// of the press that ends a tapped dictation is ignored.
pub fn dictate_release() {
    feed(Event::Key(Key::DictateUp));
}

/// Esc cancels a dictation and Enter finishes one that is still listening. The app in
/// front gets neither the press nor its key-up. Windows only.
#[cfg(windows)]
pub fn take_key(vk: u32, message: u32) -> bool {
    use std::sync::atomic::Ordering;

    const VK_RETURN: u32 = 0x0D;
    const VK_ESCAPE: u32 = 0x1B;
    const KEY_DOWN: u32 = 0x0100;
    const KEY_UP: u32 = 0x0101;
    const SYS_DOWN: u32 = 0x0104;
    const SYS_UP: u32 = 0x0105;
    if vk != VK_RETURN && vk != VK_ESCAPE {
        return false;
    }
    if message == KEY_UP || message == SYS_UP {
        return hook::SWALLOWED
            .compare_exchange(vk, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
    }
    if message != KEY_DOWN && message != SYS_DOWN {
        return false;
    }
    let key = match (vk, hook::taking()) {
        (VK_ESCAPE, Taking::EscAndEnter | Taking::Esc) => Key::Escape,
        (VK_RETURN, Taking::EscAndEnter) => Key::Enter,
        // Auto-repeat of a key already taken stays taken.
        _ => return hook::SWALLOWED.load(Ordering::SeqCst) == vk,
    };
    // Closing the mic can take a while, and Windows drops a hook that is slow to return.
    if hook::SWALLOWED.swap(vk, Ordering::SeqCst) != vk {
        std::thread::spawn(move || feed(Event::Key(key)));
    }
    true
}

/// What the keyboard hook reads. It cannot wait on the hold, so the keys it should keep
/// are left here for it each time they change.
#[cfg(windows)]
mod hook {
    use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

    use super::Taking;

    static TAKING: AtomicU8 = AtomicU8::new(0);
    /// The key whose press [`super::take_key`] took, so its key-up is taken too.
    pub(super) static SWALLOWED: AtomicU32 = AtomicU32::new(0);

    pub(super) fn taking() -> Taking {
        match TAKING.load(Ordering::SeqCst) {
            1 => Taking::EscAndEnter,
            2 => Taking::Esc,
            _ => Taking::Nothing,
        }
    }

    pub(super) fn take(taking: Taking) {
        // The hook is only needed once a dictation listens.
        if taking == Taking::EscAndEnter {
            crate::keyhook::install();
        }
        let stored = match taking {
            Taking::Nothing => 0,
            Taking::EscAndEnter => 1,
            Taking::Esc => 2,
        };
        TAKING.store(stored, Ordering::SeqCst);
    }
}

/// Drops the hold and what was said. The microphone closes on this thread.
pub fn cancel() {
    feed(Event::Cancel);
}

/// Drops the loaded model and waits until it has. The microphone is closed first if a hold
/// is in progress. A session that was never started has nothing to unload.
pub fn unload() {
    let Some(session) = SESSION.get() else {
        return;
    };
    let (done, wait) = mpsc::channel();
    *lock(&session.unloading) = Some(done);
    session.feed(Event::Unload);
    let _ = wait.recv_timeout(Duration::from_secs(30));
}

fn feed(event: Event) {
    if let Some(session) = SESSION.get() {
        session.feed(event);
    }
}

fn session(app: &AppHandle) -> &'static Session {
    SESSION.get_or_init(|| {
        let (wake, woken) = mpsc::channel();
        let answers = wake.clone();
        let speech = SpeechThread::spawn(move |reply| {
            let _ = answers.send(Wake::Speech(reply));
        });
        let driver = Arc::new(Driver::new(Microphone::default(), speech, Instant::now()));
        let unloading = Arc::new(Mutex::new(None));
        let voice = Voice {
            app: app.clone(),
            driver: Arc::clone(&driver),
            unloading: Arc::clone(&unloading),
        };
        std::thread::Builder::new()
            .name("voice".into())
            .spawn(move || voice.run(woken))
            .expect("voice thread");
        Session {
            driver,
            wake,
            unloading,
        }
    })
}

impl Session {
    /// Feeds the hold on the calling thread, which is where the microphone closes if the
    /// event ends the listening. The voice thread is woken to do the rest.
    fn feed(&self, event: Event) {
        self.driver.feed(event, Instant::now());
        let _ = self.wake.send(Wake::Fed);
    }
}

/// The voice thread's side of the session.
struct Voice {
    app: AppHandle,
    driver: Arc<Driver<Microphone, SpeechThread>>,
    unloading: Arc<Mutex<Option<Sender<()>>>>,
}

impl Voice {
    fn run(self, woken: Receiver<Wake>) {
        loop {
            self.driver.drain(Instant::now, |effect| self.apply(effect));
            let wake = match self.driver.pause() {
                None => match woken.recv() {
                    Ok(wake) => wake,
                    Err(_) => break,
                },
                Some(pause) => match woken.recv_timeout(pause) {
                    Ok(wake) => wake,
                    Err(RecvTimeoutError::Timeout) => {
                        self.driver.tick(Instant::now());
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                },
            };
            if let Wake::Speech(reply) = wake {
                self.driver.feed(Event::Speech(reply), Instant::now());
            }
        }
    }

    /// Does one thing the hold asked for. What comes back is the answer, for the effects
    /// that are questions.
    fn apply(&self, effect: Effect) -> Option<Event> {
        match effect {
            Effect::Begin(policy) => return Some(Event::Began(self.scene(policy))),
            // The bar's own show event goes first, then whatever the hold tells its page.
            Effect::ShowBar => window::show_bar(&self.app),
            Effect::ShowPill(target) => crate::dictate_window::show(&self.app, target),
            Effect::HidePill(Hide::Now) => crate::dictate_window::hide_now(&self.app),
            Effect::HidePill(Hide::Later) => crate::dictate_window::hide_later(&self.app),
            Effect::TakeKeys(taking) => take_keys(taking),
            Effect::Bar(event) => self.tell_bar(event),
            Effect::Pill(event) => self.tell_pill(event),
            Effect::Aim => return Some(Event::Front(Target::current())),
            Effect::Paste(text) => return Some(Event::Placed(paste(&text))),
            Effect::Copy(text) => return Some(Event::Placed(copy(&text))),
            Effect::Unloaded => {
                if let Some(done) = lock(&self.unloading).take() {
                    let _ = done.send(());
                }
            }
        }
        None
    }

    /// What a hold that was just claimed needs to know about the app.
    fn scene(&self, policy: Policy) -> Scene {
        let enabled = self
            .app
            .state::<AppState>()
            .snapshot()
            .is_ok_and(|snapshot| snapshot.voice.enabled);
        Scene {
            recording: shortcut::recording(),
            enabled,
            installed: model_installed(),
            front: match policy {
                Policy::Bar => Target::none(),
                Policy::Dictate => Target::current(),
            },
        }
    }

    fn tell_bar(&self, event: BarEvent) {
        let app = &self.app;
        match event {
            BarEvent::State { stage, model_ready } => {
                let state = stage_name(stage);
                emit(app, "voice-state", StateEvent { state, model_ready });
            }
            BarEvent::Level(level) => emit(app, "voice-level", LevelEvent { level }),
            BarEvent::Partial(text) => emit(app, "voice-partial", TextEvent { text }),
            BarEvent::Final { text, cancelled } => {
                emit(app, "voice-final", FinalEvent { text, cancelled });
            }
            BarEvent::Error(message) => emit(app, "voice-error", ErrorEvent { message }),
        }
    }

    fn tell_pill(&self, event: PillEvent) {
        let app = &self.app;
        match event {
            PillEvent::State {
                stage,
                latched,
                model_ready,
            } => emit_pill(
                app,
                "dictate-state",
                DictateStateEvent {
                    state: stage_name(stage),
                    latched,
                    model_ready,
                },
            ),
            PillEvent::Level(level) => emit_pill(app, "dictate-level", LevelEvent { level }),
            PillEvent::Partial(text) => emit_pill(app, "dictate-partial", TextEvent { text }),
            PillEvent::Done { outcome, message } => {
                let outcome = outcome_name(outcome);
                emit_pill(app, "dictate-done", DoneEvent { outcome, message });
            }
        }
    }
}

fn take_keys(taking: Taking) {
    #[cfg(windows)]
    hook::take(taking);
    #[cfg(not(windows))]
    let _ = taking;
}

/// The words are pasted, and what was on the clipboard is put back right after.
fn paste(text: &str) -> Placed {
    match crate::clipboard::paste_dictation(text) {
        Ok(crate::clipboard::PasteOutcome::Pasted) => Placed::Pasted,
        Ok(crate::clipboard::PasteOutcome::NeedsPermission) => Placed::NeedsPermission,
        Err(err) => {
            log::error!("dictate paste failed: {err}");
            Placed::Failed(err)
        }
    }
}

fn copy(text: &str) -> Placed {
    match crate::clipboard::copy_text(text) {
        Ok(()) => Placed::Copied,
        Err(err) => {
            log::error!("dictate copy failed: {err}");
            Placed::Failed(err)
        }
    }
}

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Listening => "listening",
        Stage::Finishing => "finishing",
        Stage::Idle => "idle",
    }
}

fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Pasted => "pasted",
        Outcome::Copied => "copied",
        Outcome::NeedsPermission => "needsPermission",
        Outcome::Empty => "empty",
        Outcome::Cancelled => "cancelled",
        Outcome::Error => "error",
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

fn emit(app: &AppHandle, event: &str, payload: impl serde::Serialize + Clone) {
    if let Err(err) = app.emit_to("main", event, payload) {
        log::error!("couldn't send {event}: {err}");
    }
}

fn emit_pill(app: &AppHandle, event: &str, payload: impl serde::Serialize + Clone) {
    if let Err(err) = app.emit_to("dictate", event, payload) {
        log::error!("couldn't send {event}: {err}");
    }
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct StateEvent {
    state: &'static str,
    model_ready: bool,
}

#[derive(Clone, serde::Serialize)]
struct LevelEvent {
    level: f32,
}

#[derive(Clone, serde::Serialize)]
struct TextEvent {
    text: String,
}

#[derive(Clone, serde::Serialize)]
struct FinalEvent {
    text: String,
    cancelled: bool,
}

#[derive(Clone, serde::Serialize)]
struct ErrorEvent {
    message: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DictateStateEvent {
    state: &'static str,
    latched: bool,
    model_ready: bool,
}

#[derive(Clone, serde::Serialize)]
struct DoneEvent {
    outcome: &'static str,
    message: Option<String>,
}
