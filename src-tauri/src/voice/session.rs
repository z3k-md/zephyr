//! Hold-to-talk. A control thread owns the microphone and the timers. A second thread owns
//! the [`Engine`]: it loads the model and is the only caller of `transcribe`, which is what
//! the engine asks for. Recording starts on key down, while that load is still running, so the
//! start of the sentence is not dropped.
//!
//! Partials and the final pass see the speech gate's trimmed buffer, not the raw hold.
//! A partial runs only when that buffer gains speech; trailing silence does not start one.
//! If the final buffer is the one a partial already transcribed, that text is reused.
//!
//! The microphone is opened only from a press and dropped on release, cancel, or the 30 s cap.
//! Audio and transcript text are never logged.
//!
//! Dictation shares this worker and the one-hold rule. It never opens the bar. A press of
//! either shortcut during a hold is ignored, except the press that ends a latched dictation.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use super::capture::Capture;
use super::model;
use super::vad::{self, SpeechCursor, SpeechGate};
use super::{model_installed, model_path};
use crate::state::AppState;
use crate::voice::Engine;
use crate::{shortcut, window};

pub const SAMPLE_RATE: u32 = 16_000;
const PARTIAL_EVERY: Duration = Duration::from_millis(250);
const MIN_PARTIAL: Duration = Duration::from_millis(500);
const TAP_MAX: Duration = Duration::from_millis(300);
const HOLD_CAP: Duration = Duration::from_secs(30);
const DICTATE_CAP: Duration = Duration::from_secs(10 * 60);
/// A latched dictation finishes after this long with no speech from the gate.
const LATENT_SILENCE: Duration = Duration::from_secs(60);
/// A paste continues the previous one when it hits the same target within this long.
const CONTINUE_FOR: Duration = Duration::from_secs(2 * 60);
const IDLE_UNLOAD: Duration = Duration::from_secs(15 * 60);
const LEVEL_EVERY: Duration = Duration::from_millis(50);
const HOLD_IDLE: u8 = 0;
const HOLD_BAR: u8 = 1;
const HOLD_DICTATE: u8 = 2;

static SESSION: OnceLock<Handle> = OnceLock::new();

pub fn press(app: &AppHandle) {
    let session = handle(app);
    if !session.live.try_claim(HOLD_BAR) {
        return;
    }
    let _ = session.tx.send(Cmd::Press);
}

/// Closes the microphone on this thread, then asks the worker to finish the hold.
/// A release while dictation owns the microphone is ignored.
pub fn release() {
    let Some(session) = SESSION.get() else {
        return;
    };
    if session.live.hold() != HOLD_BAR {
        return;
    }
    let samples = session.live.request_stop();
    let _ = session.tx.send(Cmd::Release { samples });
}

/// Starts dictation, or finishes a latched one. A press during any other hold is ignored.
pub fn dictate_press(app: &AppHandle) {
    let session = handle(app);
    if session.live.take_latched() {
        let samples = session.live.request_stop();
        let _ = session.tx.send(Cmd::DictateStop { samples });
        return;
    }
    if shortcut::recording() || !session.live.try_claim(HOLD_DICTATE) {
        return;
    }
    session.live.arm_held(Instant::now());
    let _ = session.tx.send(Cmd::DictatePress);
}

/// A release before [`TAP_MAX`] latches. A longer one finishes. The release of the press
/// that ends a latch is ignored.
pub fn dictate_release() {
    let Some(session) = SESSION.get() else {
        return;
    };
    match session.live.release_held() {
        HeldRelease::Latch => {
            let _ = session.tx.send(Cmd::DictateLatch);
        }
        HeldRelease::Finish(samples) => {
            let _ = session.tx.send(Cmd::DictateRelease { samples });
        }
        HeldRelease::Ignore => {}
    }
}

/// Esc cancels a dictation and Enter finishes one that is still listening. The app in
/// front gets neither the press nor its key-up. Windows only.
#[cfg(windows)]
pub fn take_key(vk: u32, message: u32) -> bool {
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
        return SWALLOWED
            .compare_exchange(vk, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
    }
    if message != KEY_DOWN && message != SYS_DOWN {
        return false;
    }
    let action: fn() = match (vk, DICTATE_KEYS.load(Ordering::SeqCst)) {
        (VK_ESCAPE, KEYS_LISTENING | KEYS_FINISHING) => cancel,
        (VK_RETURN, KEYS_LISTENING) => finish_from_key,
        // Auto-repeat of a key already taken stays taken.
        _ => return SWALLOWED.load(Ordering::SeqCst) == vk,
    };
    // Closing the mic can take a while, and Windows drops a hook that is slow to return.
    if SWALLOWED.swap(vk, Ordering::SeqCst) != vk {
        std::thread::spawn(action);
    }
    true
}

#[cfg(windows)]
static DICTATE_KEYS: AtomicU8 = AtomicU8::new(KEYS_OFF);
/// The key whose press [`take_key`] took, so its key-up is taken too.
#[cfg(windows)]
static SWALLOWED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

const KEYS_OFF: u8 = 0;
const KEYS_LISTENING: u8 = 1;
const KEYS_FINISHING: u8 = 2;

fn set_dictate_keys(state: u8) {
    #[cfg(windows)]
    DICTATE_KEYS.store(state, Ordering::SeqCst);
    #[cfg(not(windows))]
    let _ = state;
}

/// Finishes the dictation as a press of the shortcut would, held or latched.
#[cfg(windows)]
fn finish_from_key() {
    let Some(session) = SESSION.get() else {
        return;
    };
    if session.live.hold() != HOLD_DICTATE {
        return;
    }
    session.live.clear_arm();
    session.live.set_latched(false);
    let samples = session.live.request_stop();
    let _ = session.tx.send(Cmd::DictateStop { samples });
}

pub fn cancel() {
    let Some(session) = SESSION.get() else {
        return;
    };
    // Drop the stream before the worker runs, so the mic indicator goes out immediately.
    let _ = session.live.request_stop();
    let _ = session.tx.send(Cmd::Cancel);
}

/// Drops the loaded model and waits until it has. The microphone is closed first if a hold
/// is in progress. A session that was never started has nothing to unload.
pub fn unload() {
    let Some(session) = SESSION.get() else {
        return;
    };
    let (done, wait) = mpsc::channel();
    if session.tx.send(Cmd::Unload { done }).is_err() {
        return;
    }
    let _ = wait.recv_timeout(Duration::from_secs(30));
}

pub fn samples_for(duration: Duration) -> usize {
    (u128::from(SAMPLE_RATE) * duration.as_millis() / 1_000) as usize
}

pub fn is_tap(samples: usize) -> bool {
    samples < samples_for(TAP_MAX)
}

/// A dictate release shorter than [`TAP_MAX`] latches instead of finishing.
pub fn release_latches(held: Duration) -> bool {
    held < TAP_MAX
}

/// A latched dictation finishes once the gate has gone this long without speech.
pub fn silence_finishes(since_speech: Duration) -> bool {
    since_speech >= LATENT_SILENCE
}

/// The paste continues the previous dictation when the target matches and the last
/// successful paste is still inside [`CONTINUE_FOR`].
pub fn continues_previous(same_target: bool, since_paste: Duration) -> bool {
    same_target && since_paste < CONTINUE_FOR
}

/// A partial pass runs only when the model is up, nothing else is running, `samples` is at
/// least half a second of trimmed model input, and the previous pass started at least 250 ms ago.
pub fn should_start_partial(
    model_ready: bool,
    pass_running: bool,
    samples: usize,
    since_last: Duration,
) -> bool {
    model_ready
        && !pass_running
        && samples >= samples_for(MIN_PARTIAL)
        && since_last >= PARTIAL_EVERY
}

pub fn partial_changed(previous: &str, next: &str) -> bool {
    let next = next.trim();
    next != previous.trim()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalOutcome {
    pub text: String,
    pub cancelled: bool,
}

/// Under ~0.3 s, or a blank transcript, is a tap: empty text, not cancelled. A cancel
/// discards whatever was said.
pub fn final_outcome(samples: usize, transcript: &str, cancelled: bool) -> FinalOutcome {
    if cancelled {
        return FinalOutcome {
            text: String::new(),
            cancelled: true,
        };
    }
    let text = transcript.trim();
    if is_tap(samples) || text.is_empty() {
        FinalOutcome {
            text: String::new(),
            cancelled: false,
        }
    } else {
        FinalOutcome {
            text: text.to_string(),
            cancelled: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Listening,
    Finishing,
}

enum Gate {
    Go,
    Ignore,
    NoModel,
}

enum Store {
    Kept,
    /// Release won the race and this capture was never published. The caller still has it.
    Closed(Capture),
    /// Release already took the buffer out of the slot.
    Taken,
}

enum Arm {
    Clear,
    Held { at: Instant },
    Latched,
}

enum HeldRelease {
    Latch,
    Finish(Option<Vec<f32>>),
    Ignore,
}

struct Live {
    stop: AtomicBool,
    capture: Mutex<Option<Capture>>,
    /// Which shortcut owns the microphone. Claimed on the press thread so the other
    /// shortcut's release cannot close it.
    hold: AtomicU8,
    latched: AtomicBool,
    arm: Mutex<Arm>,
}

impl Live {
    fn arm(&self) {
        self.stop.store(false, Ordering::SeqCst);
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Sets the stop flag and takes the stream, so the device closes on the calling thread.
    fn request_stop(&self) -> Option<Vec<f32>> {
        self.stop.store(true, Ordering::SeqCst);
        self.capture
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .take()
            .map(Capture::into_samples)
    }

    fn store(&self, capture: Capture) -> Store {
        if self.stopped() {
            return Store::Closed(capture);
        }
        {
            let mut slot = self.capture.lock().unwrap_or_else(|err| err.into_inner());
            if self.stopped() {
                return Store::Closed(capture);
            }
            *slot = Some(capture);
        }
        if self.stopped() {
            return match self
                .capture
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .take()
            {
                Some(capture) => Store::Closed(capture),
                None => Store::Taken,
            };
        }
        Store::Kept
    }

    fn len(&self) -> usize {
        self.capture
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .as_ref()
            .map(Capture::len)
            .unwrap_or(0)
    }

    fn snapshot(&self) -> Vec<f32> {
        self.capture
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .as_ref()
            .map(Capture::snapshot)
            .unwrap_or_default()
    }

    fn with_samples<R>(&self, body: impl FnOnce(&[f32]) -> R) -> R {
        let slot = self.capture.lock().unwrap_or_else(|err| err.into_inner());
        match slot.as_ref() {
            Some(capture) => capture.with_samples(body),
            None => body(&[]),
        }
    }

    fn level(&self) -> Option<f32> {
        self.capture
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .as_ref()
            .map(Capture::level)
    }

    fn take_error(&self) -> Option<String> {
        self.capture
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .as_ref()
            .and_then(Capture::take_error)
    }

    fn try_claim(&self, mode: u8) -> bool {
        self.hold
            .compare_exchange(HOLD_IDLE, mode, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    fn hold(&self) -> u8 {
        self.hold.load(Ordering::SeqCst)
    }

    fn release_claim(&self) {
        self.hold.store(HOLD_IDLE, Ordering::SeqCst);
    }

    fn arm_held(&self, at: Instant) {
        *self.arm.lock().unwrap_or_else(|err| err.into_inner()) = Arm::Held { at };
    }

    fn clear_arm(&self) {
        *self.arm.lock().unwrap_or_else(|err| err.into_inner()) = Arm::Clear;
    }

    fn arm_is_latched(&self) -> bool {
        matches!(
            *self.arm.lock().unwrap_or_else(|err| err.into_inner()),
            Arm::Latched
        )
    }

    fn set_latched(&self, on: bool) {
        self.latched.store(on, Ordering::SeqCst);
    }

    /// The next dictate press finishes the hold. Clears the latch either way it was set.
    fn take_latched(&self) -> bool {
        let flagged = self.latched.swap(false, Ordering::SeqCst);
        let armed = self.arm_is_latched();
        if flagged || armed {
            self.clear_arm();
            self.set_latched(false);
            true
        } else {
            false
        }
    }

    fn release_held(&self) -> HeldRelease {
        let mut arm = self.arm.lock().unwrap_or_else(|err| err.into_inner());
        match *arm {
            Arm::Held { at } if release_latches(at.elapsed()) => {
                *arm = Arm::Latched;
                HeldRelease::Latch
            }
            Arm::Held { .. } => {
                *arm = Arm::Clear;
                drop(arm);
                HeldRelease::Finish(self.request_stop())
            }
            _ => HeldRelease::Ignore,
        }
    }
}

struct Handle {
    tx: Sender<Cmd>,
    live: Arc<Live>,
}

enum Cmd {
    Press,
    Release {
        samples: Option<Vec<f32>>,
    },
    DictatePress,
    DictateRelease {
        samples: Option<Vec<f32>>,
    },
    DictateLatch,
    DictateStop {
        samples: Option<Vec<f32>>,
    },
    Cancel,
    Unload {
        done: Sender<()>,
    },
    Loaded {
        generation: u64,
        result: Result<(), String>,
    },
    Transcript {
        id: u64,
        result: Result<String, String>,
    },
    Unloaded,
}

enum EngineCmd {
    Load { generation: u64, dir: PathBuf },
    Transcribe { id: u64, samples: Vec<f32> },
    Unload,
}

struct Pending {
    samples: Vec<f32>,
    cancelled: bool,
    /// Trimmed audio for this hold, filled once the mic has closed.
    gated: Option<GatedAudio>,
}

struct GatedAudio {
    input: Vec<f32>,
    fingerprint: u64,
}

struct CompletedPartial {
    len: usize,
    fingerprint: u64,
    text: String,
}

struct InflightPass {
    len: usize,
    fingerprint: u64,
    final_pass: bool,
}

struct Worker {
    app: AppHandle,
    rx: Receiver<Cmd>,
    engine_tx: Sender<EngineCmd>,
    live: Arc<Live>,
    phase: Phase,
    model_ready: bool,
    loading: bool,
    load_gen: u64,
    pass_id: u64,
    pass_running: bool,
    final_pass: bool,
    last_partial: String,
    last_partial_at: Instant,
    last_level_at: Instant,
    hold_started: Instant,
    final_started: Instant,
    last_used: Option<Instant>,
    pending: Option<Pending>,
    unload_waiter: Option<Sender<()>>,
    gate: SpeechGate,
    /// Speech committed to the partial most recently handed to the model.
    submitted_cursor: SpeechCursor,
    completed: Option<CompletedPartial>,
    inflight: Option<InflightPass>,
    /// The partial in flight is already the final buffer. Wait for it.
    reuse_inflight: bool,
    passes_run: u32,
    passes_skipped: u32,
    final_reused: bool,
    mode: HoldMode,
    latched: bool,
    committed: String,
    window_start: usize,
    /// Raw end of a commit pass, applied when its transcript arrives.
    commit_end: Option<usize>,
    commit_pass: bool,
    /// `window_start` of the partial most recently handed to the model.
    submitted_window: usize,
    last_speech: Instant,
    target: crate::dictate_window::Anchor,
    last_paste: Option<(crate::dictate_window::Anchor, Instant)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoldMode {
    Bar,
    Dictate,
}

fn handle(app: &AppHandle) -> &'static Handle {
    SESSION.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let (engine_tx, engine_rx) = mpsc::channel();
        let to_worker = tx.clone();
        std::thread::Builder::new()
            .name("voice-model".into())
            .spawn(move || engine_thread(engine_rx, to_worker))
            .expect("voice model thread");
        let live = Arc::new(Live {
            stop: AtomicBool::new(false),
            capture: Mutex::new(None),
            hold: AtomicU8::new(HOLD_IDLE),
            latched: AtomicBool::new(false),
            arm: Mutex::new(Arm::Clear),
        });
        let worker_live = Arc::clone(&live);
        let worker_tx = engine_tx;
        let worker_app = app.clone();
        std::thread::Builder::new()
            .name("voice".into())
            .spawn(move || {
                Worker {
                    app: worker_app,
                    rx,
                    engine_tx: worker_tx,
                    live: worker_live,
                    phase: Phase::Idle,
                    model_ready: false,
                    loading: false,
                    load_gen: 0,
                    pass_id: 0,
                    pass_running: false,
                    final_pass: false,
                    last_partial: String::new(),
                    last_partial_at: Instant::now(),
                    last_level_at: Instant::now(),
                    hold_started: Instant::now(),
                    final_started: Instant::now(),
                    last_used: None,
                    pending: None,
                    unload_waiter: None,
                    gate: SpeechGate::new(),
                    submitted_cursor: SpeechCursor::default(),
                    completed: None,
                    inflight: None,
                    reuse_inflight: false,
                    passes_run: 0,
                    passes_skipped: 0,
                    final_reused: false,
                    mode: HoldMode::Bar,
                    latched: false,
                    committed: String::new(),
                    window_start: 0,
                    commit_end: None,
                    commit_pass: false,
                    submitted_window: usize::MAX,
                    last_speech: Instant::now(),
                    target: crate::dictate_window::Anchor::none(),
                    last_paste: None,
                }
                .run();
            })
            .expect("voice thread");
        Handle { tx, live }
    })
}

fn engine_thread(rx: Receiver<EngineCmd>, tx: Sender<Cmd>) {
    let mut engine: Option<Engine> = None;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            EngineCmd::Load { generation, dir } => {
                let result = if engine.is_some() {
                    Ok(())
                } else {
                    match Engine::load(&dir) {
                        Ok(loaded) => {
                            engine = Some(loaded);
                            Ok(())
                        }
                        Err(err) => Err(err),
                    }
                };
                let _ = tx.send(Cmd::Loaded { generation, result });
            }
            EngineCmd::Transcribe { id, samples } => {
                let result = match engine.as_mut() {
                    Some(engine) => engine.transcribe(&samples),
                    None => Err("speech model is not loaded".to_string()),
                };
                // `samples` drops here. The text is not logged.
                let _ = tx.send(Cmd::Transcript { id, result });
            }
            EngineCmd::Unload => {
                engine = None;
                let _ = tx.send(Cmd::Unloaded);
            }
        }
    }
}

impl Worker {
    fn run(mut self) {
        loop {
            let incoming = if self.phase == Phase::Idle && !self.model_ready && !self.loading {
                match self.rx.recv() {
                    Ok(cmd) => Some(cmd),
                    Err(_) => break,
                }
            } else {
                let wait = if self.phase == Phase::Idle {
                    Duration::from_secs(30)
                } else {
                    Duration::from_millis(50)
                };
                match self.rx.recv_timeout(wait) {
                    Ok(cmd) => Some(cmd),
                    Err(RecvTimeoutError::Timeout) => {
                        self.tick();
                        None
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            };
            if let Some(cmd) = incoming {
                self.handle(cmd);
            }
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Press => self.on_press(),
            Cmd::Release { samples } => self.on_release(samples),
            Cmd::DictatePress => self.on_dictate_press(),
            Cmd::DictateRelease { samples } => self.on_dictate_release(samples),
            Cmd::DictateLatch => self.on_dictate_latch(),
            Cmd::DictateStop { samples } => self.on_dictate_stop(samples),
            Cmd::Cancel => self.on_cancel(),
            Cmd::Unload { done } => {
                if self.phase != Phase::Idle {
                    self.on_cancel();
                }
                self.request_unload(Some(done));
            }
            Cmd::Loaded { generation, result } => self.on_loaded(generation, result),
            Cmd::Transcript { id, result } => self.on_transcript(id, result),
            Cmd::Unloaded => {
                if let Some(done) = self.unload_waiter.take() {
                    let _ = done.send(());
                }
            }
        }
    }

    fn tick(&mut self) {
        match self.phase {
            Phase::Listening => self.tick_listen(),
            Phase::Finishing => self.pump_final(),
            Phase::Idle => self.maybe_unload(),
        }
    }

    fn on_press(&mut self) {
        // Windows delivers the hotkey once, but a held key can still be reported again.
        if self.phase != Phase::Idle || shortcut::recording() {
            if self.phase == Phase::Idle {
                self.live.release_claim();
            }
            return;
        }
        self.mode = HoldMode::Bar;
        self.hold_started = Instant::now();
        match self.gate() {
            Gate::Ignore => {
                self.live.release_claim();
                return;
            }
            Gate::NoModel => {
                window::show_bar(&self.app);
                self.fail_hold("The speech model isn't installed.".to_string());
                return;
            }
            Gate::Go => {}
        }
        self.live.arm();
        self.phase = Phase::Listening;
        self.last_partial_at = self.hold_started;
        self.last_level_at = self
            .hold_started
            .checked_sub(LEVEL_EVERY)
            .unwrap_or(self.hold_started);
        self.last_partial.clear();
        self.pass_running = false;
        self.final_pass = false;
        self.gate = SpeechGate::new();
        self.submitted_cursor = SpeechCursor::default();
        self.completed = None;
        self.inflight = None;
        self.reuse_inflight = false;
        self.passes_run = 0;
        self.passes_skipped = 0;
        self.final_reused = false;
        window::show_bar(&self.app);
        if self.live.stopped() {
            self.begin_finish(Vec::new(), false);
            return;
        }
        if !self.model_ready && !self.loading {
            self.start_load();
            if self.phase != Phase::Listening {
                return;
            }
        }
        // After the bar's own show event, so a remembered view is replaced by search. A
        // second listening event during the hold only says the model finished loading.
        self.emit_state("listening");
        log::info!(
            "voice listening, model {}",
            if self.model_ready { "ready" } else { "loading" }
        );
        let capture = match Capture::open(HOLD_CAP) {
            Ok(capture) => capture,
            Err(message) => {
                self.fail_hold(message);
                return;
            }
        };
        match self.live.store(capture) {
            Store::Kept => {}
            Store::Closed(capture) => self.begin_finish(capture.into_samples(), false),
            Store::Taken => {}
        }
    }

    fn on_release(&mut self, samples: Option<Vec<f32>>) {
        if self.phase != Phase::Listening {
            return;
        }
        let samples = samples.unwrap_or_else(|| self.live.request_stop().unwrap_or_default());
        log::info!("voice key released, {} samples", samples.len());
        self.begin_finish(samples, false);
    }

    fn on_cancel(&mut self) {
        if self.phase == Phase::Idle {
            return;
        }
        if self.mode == HoldMode::Dictate {
            self.cancel_dictate();
            return;
        }
        let _ = self.live.request_stop();
        self.pass_id = self.pass_id.wrapping_add(1);
        self.pass_running = false;
        self.final_pass = false;
        self.inflight = None;
        self.reuse_inflight = false;
        self.pending = None;
        log::info!(
            "voice hold cancelled after {} ms",
            self.hold_started.elapsed().as_millis()
        );
        self.emit_state("finishing");
        self.phase = Phase::Idle;
        self.live.release_claim();
        self.last_used = Some(Instant::now());
        self.emit_final("", true);
        self.emit_state("idle");
    }

    fn tick_listen(&mut self) {
        if let Some(err) = self.live.take_error() {
            self.fail_hold(err);
            return;
        }
        self.observe_live();
        if self.last_level_at.elapsed() >= LEVEL_EVERY {
            self.last_level_at = Instant::now();
            if let Some(level) = self.live.level() {
                self.emit_level(level);
            }
        }
        let cap = if self.mode == HoldMode::Dictate {
            DICTATE_CAP
        } else {
            HOLD_CAP
        };
        if self.hold_started.elapsed() >= cap {
            if self.mode == HoldMode::Dictate {
                log::info!("dictate hold capped at 10 min");
            } else {
                log::info!("voice hold capped at 30 s");
            }
            let samples = self.live.request_stop().unwrap_or_default();
            self.begin_finish(samples, false);
            return;
        }
        if self.mode == HoldMode::Dictate {
            if self.gate.cursor().open {
                self.last_speech = Instant::now();
            } else if self.latched && silence_finishes(self.last_speech.elapsed()) {
                log::info!("dictate ended after 60 s without speech");
                let samples = self.live.request_stop().unwrap_or_default();
                self.begin_finish(samples, false);
                return;
            }
        }
        self.maybe_partial();
    }

    fn observe_live(&mut self) {
        let live = Arc::clone(&self.live);
        live.with_samples(|audio| self.gate.observe(audio));
    }

    fn maybe_partial(&mut self) {
        if self.mode == HoldMode::Dictate {
            self.maybe_dictate_partial();
            return;
        }
        let input_len = self.gate.model_input_len(self.live.len());
        if !should_start_partial(
            self.model_ready,
            self.pass_running,
            input_len,
            self.last_partial_at.elapsed(),
        ) {
            return;
        }
        // Trailing silence only moves the cursor once, when the segment closes with
        // its pad full. That pass sees what the final would, so release can reuse it.
        if self.gate.cursor() == self.submitted_cursor {
            self.passes_skipped = self.passes_skipped.saturating_add(1);
            self.last_partial_at = Instant::now();
            return;
        }
        let audio = self.live.snapshot();
        self.gate.observe(&audio);
        let input = self.gate.model_input(&audio);
        if input.len() < samples_for(MIN_PARTIAL) {
            return;
        }
        if self.gate.cursor() == self.submitted_cursor {
            self.passes_skipped = self.passes_skipped.saturating_add(1);
            self.last_partial_at = Instant::now();
            return;
        }
        self.submitted_cursor = self.gate.cursor();
        self.last_partial_at = Instant::now();
        self.start_transcribe(input, false);
    }

    fn begin_finish(&mut self, mut samples: Vec<f32>, cancelled: bool) {
        if self.phase == Phase::Idle {
            return;
        }
        if self.mode == HoldMode::Dictate {
            set_dictate_keys(KEYS_FINISHING);
        }
        if let Some(taken) = self.live.request_stop()
            && samples.is_empty()
        {
            samples = taken;
        }
        if !cancelled {
            self.gate.observe(&samples);
        }
        self.final_reused = false;
        self.phase = Phase::Finishing;
        self.final_started = Instant::now();
        self.emit_state("finishing");
        self.pending = Some(Pending {
            samples,
            cancelled,
            gated: None,
        });
        self.pump_final();
    }

    fn pump_final(&mut self) {
        if self.mode == HoldMode::Dictate {
            self.pump_dictate_final();
            return;
        }
        let Some((cancelled, count)) = self
            .pending
            .as_ref()
            .map(|pending| (pending.cancelled, pending.samples.len()))
        else {
            return;
        };
        if cancelled {
            self.finish(final_outcome(0, "", true));
            return;
        }
        if is_tap(count) {
            log::info!("voice tap, {count} samples");
            self.finish(final_outcome(count, "", false));
            return;
        }
        self.ensure_gated();
        let Some((empty, fingerprint, len)) = self.pending.as_ref().and_then(|pending| {
            pending
                .gated
                .as_ref()
                .map(|gated| (gated.input.is_empty(), gated.fingerprint, gated.input.len()))
        }) else {
            return;
        };
        if empty {
            // No speech at all: same result as a tap, and the model is not called.
            log::info!("voice final skipped, no speech, {count} samples");
            self.finish(final_outcome(count, "", false));
            return;
        }
        if !self.model_ready {
            if !self.loading {
                self.start_load();
            }
            return;
        }
        // A pass already running has to finish before a new one starts. If it is
        // already this exact buffer, its text becomes the final.
        if self.pass_running {
            if self.inflight.as_ref().is_some_and(|pass| {
                !pass.final_pass && pass.fingerprint == fingerprint && pass.len == len
            }) {
                self.reuse_inflight = true;
            }
            return;
        }
        if let Some(text) = self.completed.as_ref().and_then(|done| {
            (done.fingerprint == fingerprint && done.len == len).then(|| done.text.clone())
        }) {
            self.final_reused = true;
            log::info!(
                "voice final reused partial, {} ms, {count} samples",
                self.final_started.elapsed().as_millis()
            );
            self.finish(final_outcome(count, &text, false));
            return;
        }
        let input = self
            .pending
            .as_ref()
            .and_then(|pending| pending.gated.as_ref().map(|gated| gated.input.clone()))
            .unwrap_or_default();
        self.start_transcribe(input, true);
    }

    fn ensure_gated(&mut self) {
        let needs = self.pending.as_ref().is_some_and(|pending| {
            pending.gated.is_none() && !pending.cancelled && !pending.samples.is_empty()
        });
        if !needs {
            return;
        }
        let samples = self
            .pending
            .as_mut()
            .map(|pending| std::mem::take(&mut pending.samples))
            .unwrap_or_default();
        self.gate.observe(&samples);
        let input = self.gate.model_input(&samples);
        let fingerprint = vad::fingerprint(&input);
        if let Some(pending) = self.pending.as_mut() {
            pending.samples = samples;
            pending.gated = Some(GatedAudio { input, fingerprint });
        }
    }

    fn start_transcribe(&mut self, samples: Vec<f32>, final_pass: bool) {
        self.pass_id = self.pass_id.wrapping_add(1);
        self.pass_running = true;
        self.final_pass = final_pass;
        self.commit_pass = false;
        let id = self.pass_id;
        let count = samples.len();
        self.inflight = Some(InflightPass {
            len: count,
            fingerprint: vad::fingerprint(&samples),
            final_pass,
        });
        log::debug!(
            "voice queued {} pass, {count} samples",
            if final_pass { "final" } else { "partial" }
        );
        if self
            .engine_tx
            .send(EngineCmd::Transcribe { id, samples })
            .is_err()
        {
            self.pass_running = false;
            self.inflight = None;
            self.fail_hold("Speech model stopped.".to_string());
            return;
        }
        self.passes_run = self.passes_run.saturating_add(1);
    }

    fn on_transcript(&mut self, id: u64, result: Result<String, String>) {
        if id != self.pass_id {
            return;
        }
        let final_pass = self.final_pass;
        let commit = self.commit_pass;
        let reuse = self.reuse_inflight;
        self.pass_running = false;
        self.final_pass = false;
        self.commit_pass = false;
        self.reuse_inflight = false;
        if self.mode == HoldMode::Dictate {
            self.on_dictate_transcript(final_pass, commit, reuse, result);
            return;
        }
        match result {
            Ok(text) => {
                let trimmed = text.trim().to_string();
                if let Some(pass) = self.inflight.take()
                    && !pass.final_pass
                {
                    self.completed = Some(CompletedPartial {
                        len: pass.len,
                        fingerprint: pass.fingerprint,
                        text: trimmed.clone(),
                    });
                }
                let count = self
                    .pending
                    .as_ref()
                    .map(|pending| pending.samples.len())
                    .unwrap_or(0);
                if final_pass {
                    log::info!(
                        "voice final pass {} ms, {count} samples",
                        self.final_started.elapsed().as_millis()
                    );
                    self.finish(final_outcome(count, &trimmed, false));
                } else if reuse {
                    self.final_reused = true;
                    log::info!(
                        "voice final reused partial, {} ms, {count} samples",
                        self.final_started.elapsed().as_millis()
                    );
                    self.finish(final_outcome(count, &trimmed, false));
                } else if self.phase == Phase::Listening
                    && partial_changed(&self.last_partial, &trimmed)
                {
                    self.last_partial = trimmed;
                    self.emit_partial(&self.last_partial);
                } else if self.phase == Phase::Finishing {
                    self.pump_final();
                }
            }
            Err(err) => {
                self.inflight = None;
                log::error!("voice transcribe failed: {err}");
                if final_pass || reuse || self.phase == Phase::Finishing {
                    self.fail_hold(err);
                }
            }
        }
    }

    fn on_loaded(&mut self, generation: u64, result: Result<(), String>) {
        if generation != self.load_gen {
            return;
        }
        self.loading = false;
        match result {
            Ok(()) => {
                self.model_ready = true;
                log::info!("voice model ready");
                if self.phase == Phase::Listening {
                    self.emit_state("listening");
                }
                self.pump_final();
            }
            Err(err) => {
                log::error!("voice model failed to load: {err}");
                self.model_ready = false;
                if self.phase != Phase::Idle {
                    self.fail_hold(err);
                }
            }
        }
    }

    fn finish(&mut self, outcome: FinalOutcome) {
        if self.mode == HoldMode::Dictate {
            self.finish_dictate(outcome);
            return;
        }
        // A pass still inside the model belongs to this hold. Forget it so the
        // transcript cannot be applied after the microphone has already closed.
        if self.pass_running {
            self.pass_id = self.pass_id.wrapping_add(1);
            self.pass_running = false;
            self.final_pass = false;
            self.inflight = None;
            self.reuse_inflight = false;
        }
        let count = self
            .pending
            .as_ref()
            .map(|pending| pending.samples.len())
            .unwrap_or(0);
        if !outcome.cancelled {
            let gated_len = self
                .pending
                .as_ref()
                .and_then(|pending| pending.gated.as_ref().map(|gated| gated.input.len()));
            let model_samples = gated_len.unwrap_or_else(|| self.gate.model_input_len(count));
            log::info!(
                "voice gate: raw {count} samples, model input {model_samples} samples, {} speech segments, passes run {} skipped {}, final reused {}",
                self.gate.segment_count(),
                self.passes_run,
                self.passes_skipped,
                self.final_reused
            );
        }
        log::info!(
            "voice hold ended after {} ms, {count} samples, cancelled {}",
            self.hold_started.elapsed().as_millis(),
            outcome.cancelled
        );
        self.pending = None;
        self.pass_running = false;
        self.final_pass = false;
        self.phase = Phase::Idle;
        self.live.release_claim();
        self.last_used = Some(Instant::now());
        self.emit_final(&outcome.text, outcome.cancelled);
        self.emit_state("idle");
    }

    fn fail_hold(&mut self, message: String) {
        if self.mode == HoldMode::Dictate {
            self.fail_dictate(message);
            return;
        }
        let _ = self.live.request_stop();
        self.pass_id = self.pass_id.wrapping_add(1);
        self.pass_running = false;
        self.final_pass = false;
        self.inflight = None;
        self.reuse_inflight = false;
        self.pending = None;
        log::error!("voice hold failed: {message}");
        self.emit_error(&message);
        log::info!(
            "voice hold ended after {} ms, cancelled true",
            self.hold_started.elapsed().as_millis()
        );
        self.phase = Phase::Idle;
        self.live.release_claim();
        self.last_used = Some(Instant::now());
        self.emit_final("", true);
        self.emit_state("idle");
    }

    fn start_load(&mut self) {
        let dir = match model_path() {
            Ok(dir) if model::installed(&dir) => dir,
            Ok(_) => {
                self.fail_hold("The speech model isn't installed.".to_string());
                return;
            }
            Err(err) => {
                self.fail_hold(err);
                return;
            }
        };
        self.load_gen = self.load_gen.wrapping_add(1);
        self.loading = true;
        let generation = self.load_gen;
        if self
            .engine_tx
            .send(EngineCmd::Load { generation, dir })
            .is_err()
        {
            self.loading = false;
            self.fail_hold("Speech model stopped.".to_string());
        }
    }

    fn maybe_unload(&mut self) {
        let Some(last) = self.last_used else {
            return;
        };
        if self.model_ready && last.elapsed() >= IDLE_UNLOAD {
            log::info!(
                "voice model unloaded after {} minutes idle",
                last.elapsed().as_secs() / 60
            );
            self.request_unload(None);
        }
    }

    fn request_unload(&mut self, waiter: Option<Sender<()>>) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.loading = false;
        self.model_ready = false;
        if self.engine_tx.send(EngineCmd::Unload).is_err() {
            if let Some(waiter) = waiter {
                let _ = waiter.send(());
            }
            return;
        }
        if let Some(waiter) = waiter {
            self.unload_waiter = Some(waiter);
        }
    }

    fn gate(&self) -> Gate {
        let Ok(snapshot) = self.app.state::<AppState>().snapshot() else {
            return Gate::Ignore;
        };
        if !snapshot.voice.enabled {
            return Gate::Ignore;
        }
        if model_installed() {
            Gate::Go
        } else {
            Gate::NoModel
        }
    }

    fn on_dictate_press(&mut self) {
        if self.phase != Phase::Idle || shortcut::recording() {
            if self.phase == Phase::Idle {
                self.live.release_claim();
                self.live.clear_arm();
            }
            return;
        }
        self.begin_dictate();
        match self.gate() {
            Gate::Ignore => {
                self.live.release_claim();
                self.live.clear_arm();
                self.mode = HoldMode::Bar;
                return;
            }
            Gate::NoModel => {
                crate::dictate_window::show(&self.app, self.target);
                self.fail_hold("The speech model isn't installed.".to_string());
                return;
            }
            Gate::Go => {}
        }
        #[cfg(windows)]
        crate::keyhook::install();
        set_dictate_keys(KEYS_LISTENING);
        crate::dictate_window::show(&self.app, self.target);
        self.live.arm();
        self.phase = Phase::Listening;
        self.prepare_listen();
        if self.live.arm_is_latched() {
            self.latched = true;
            self.live.set_latched(true);
        }
        if self.live.stopped() {
            self.begin_finish(Vec::new(), false);
            return;
        }
        if !self.model_ready && !self.loading {
            self.start_load();
            if self.phase != Phase::Listening {
                return;
            }
        }
        self.emit_state("listening");
        log::info!(
            "dictate listening, model {}, latched {}",
            if self.model_ready { "ready" } else { "loading" },
            self.latched
        );
        let capture = match Capture::open(DICTATE_CAP) {
            Ok(capture) => capture,
            Err(message) => {
                self.fail_hold(message);
                return;
            }
        };
        match self.live.store(capture) {
            Store::Kept => {}
            Store::Closed(capture) => self.begin_finish(capture.into_samples(), false),
            Store::Taken => {}
        }
    }

    fn begin_dictate(&mut self) {
        self.mode = HoldMode::Dictate;
        self.hold_started = Instant::now();
        self.last_speech = self.hold_started;
        self.latched = false;
        self.committed.clear();
        self.window_start = 0;
        self.commit_end = None;
        self.commit_pass = false;
        self.submitted_window = usize::MAX;
        self.target = crate::dictate_window::Anchor::current();
    }

    /// The partial bookkeeping `on_press` resets. Dictation starts from the same place.
    fn prepare_listen(&mut self) {
        self.last_partial_at = self.hold_started;
        self.last_level_at = self
            .hold_started
            .checked_sub(LEVEL_EVERY)
            .unwrap_or(self.hold_started);
        self.last_partial.clear();
        self.pass_running = false;
        self.final_pass = false;
        self.gate = SpeechGate::new();
        self.submitted_cursor = SpeechCursor::default();
        self.completed = None;
        self.inflight = None;
        self.reuse_inflight = false;
        self.passes_run = 0;
        self.passes_skipped = 0;
        self.final_reused = false;
    }

    fn on_dictate_release(&mut self, samples: Option<Vec<f32>>) {
        if self.phase != Phase::Listening || self.mode != HoldMode::Dictate || self.latched {
            return;
        }
        let samples = samples.unwrap_or_else(|| self.live.request_stop().unwrap_or_default());
        log::info!("dictate key released, {} samples", samples.len());
        self.begin_finish(samples, false);
    }

    fn on_dictate_latch(&mut self) {
        if self.phase != Phase::Listening || self.mode != HoldMode::Dictate {
            return;
        }
        self.latched = true;
        self.live.set_latched(true);
        log::info!("dictate latched");
        self.emit_state("listening");
    }

    fn on_dictate_stop(&mut self, samples: Option<Vec<f32>>) {
        if self.mode != HoldMode::Dictate || self.phase != Phase::Listening {
            return;
        }
        let samples = samples.unwrap_or_else(|| self.live.request_stop().unwrap_or_default());
        log::info!("dictate stop, {} samples", samples.len());
        self.begin_finish(samples, false);
    }

    fn maybe_dictate_partial(&mut self) {
        if self.try_commit() {
            return;
        }
        let input_len = self.window_input_len();
        if !should_start_partial(
            self.model_ready,
            self.pass_running,
            input_len,
            self.last_partial_at.elapsed(),
        ) {
            return;
        }
        if self.gate.cursor() == self.submitted_cursor && self.submitted_window == self.window_start
        {
            self.passes_skipped = self.passes_skipped.saturating_add(1);
            self.last_partial_at = Instant::now();
            return;
        }
        // Only the open window is copied; the hold can run to ten minutes.
        let live = Arc::clone(&self.live);
        let input = live.with_samples(|audio| {
            self.gate.observe(audio);
            vad::model_input_span(audio, &self.gate.segments(), self.window_start, audio.len())
        });
        if input.len() < samples_for(MIN_PARTIAL) {
            return;
        }
        if self.gate.cursor() == self.submitted_cursor && self.submitted_window == self.window_start
        {
            self.passes_skipped = self.passes_skipped.saturating_add(1);
            self.last_partial_at = Instant::now();
            return;
        }
        self.submitted_cursor = self.gate.cursor();
        self.submitted_window = self.window_start;
        self.last_partial_at = Instant::now();
        self.start_transcribe(input, false);
    }

    fn window_input_len(&self) -> usize {
        let len = self.live.len();
        vad::model_input_span_len(len, &self.gate.segments(), self.window_start, len)
    }

    /// Starts a commit pass when the open window should close. True when one was queued
    /// or the hold already failed while queueing it.
    fn try_commit(&mut self) -> bool {
        if self.pass_running || !self.model_ready {
            return false;
        }
        let live = Arc::clone(&self.live);
        let window_start = self.window_start;
        let gate = &self.gate;
        let Some((cut, input)) = live.with_samples(|audio| {
            let cut = vad::commit_point(audio, window_start, gate.closed(), gate.open())?;
            (cut.end > window_start).then(|| {
                let input = vad::model_input_span(audio, &gate.segments(), window_start, cut.end);
                (cut, input)
            })
        }) else {
            return false;
        };
        if input.is_empty() {
            return false;
        }
        let count = input.len();
        let forced = cut.forced;
        self.commit_end = Some(cut.end);
        self.start_transcribe(input, false);
        if self.phase == Phase::Idle {
            return true;
        }
        self.commit_pass = true;
        log::info!("dictate commit queued, {count} samples, forced {forced}");
        true
    }

    fn on_dictate_transcript(
        &mut self,
        final_pass: bool,
        commit: bool,
        reuse: bool,
        result: Result<String, String>,
    ) {
        match result {
            Ok(text) => {
                let trimmed = text.trim().to_string();
                if let Some(pass) = self.inflight.take()
                    && !pass.final_pass
                    && !commit
                {
                    self.completed = Some(CompletedPartial {
                        len: pass.len,
                        fingerprint: pass.fingerprint,
                        text: trimmed.clone(),
                    });
                } else {
                    self.inflight = None;
                }
                if commit {
                    self.apply_commit(&trimmed);
                    return;
                }
                let joined = self.joined(&trimmed);
                if final_pass || reuse {
                    self.final_reused = reuse;
                    log::info!(
                        "dictate final {} ms, reused {reuse}",
                        self.final_started.elapsed().as_millis()
                    );
                    self.finish(FinalOutcome {
                        text: joined,
                        cancelled: false,
                    });
                } else if self.phase == Phase::Listening {
                    let shown = super::dictation_text::apply_spoken_commands(&joined);
                    if partial_changed(&self.last_partial, &shown) {
                        self.last_partial = shown;
                        self.emit_partial(&self.last_partial);
                    }
                } else if self.phase == Phase::Finishing {
                    self.pump_final();
                }
            }
            Err(err) => {
                self.inflight = None;
                log::error!("dictate transcribe failed: {err}");
                if final_pass || commit || reuse || self.phase == Phase::Finishing {
                    self.fail_hold(err);
                }
            }
        }
    }

    fn joined(&self, window: &str) -> String {
        if window.is_empty() {
            self.committed.clone()
        } else {
            super::dictation_text::join(&self.committed, window)
        }
    }

    fn apply_commit(&mut self, chunk: &str) {
        let end = self.commit_end.take().unwrap_or(self.window_start);
        self.committed = if chunk.is_empty() {
            self.committed.clone()
        } else {
            super::dictation_text::join(&self.committed, chunk)
        };
        self.window_start = end.max(self.window_start);
        self.completed = None;
        self.submitted_window = usize::MAX;
        // A final buffer gated before the commit still holds the committed audio.
        if let Some(pending) = self.pending.as_mut() {
            pending.gated = None;
        }
        log::info!("dictate committed, window at {} samples", self.window_start);
        // The pill keeps the last partial, which already covers this chunk; showing only
        // the committed text would shrink it until the next partial.
        if self.phase == Phase::Finishing {
            self.pump_final();
        }
    }

    fn pump_dictate_final(&mut self) {
        let Some((cancelled, count)) = self
            .pending
            .as_ref()
            .map(|pending| (pending.cancelled, pending.samples.len()))
        else {
            return;
        };
        if cancelled {
            self.finish(FinalOutcome {
                text: String::new(),
                cancelled: true,
            });
            return;
        }
        // The window moves when the commit lands; `apply_commit` pumps again.
        if self.pass_running && self.commit_pass {
            return;
        }
        self.ensure_dictate_window();
        let Some((empty, fingerprint, len)) = self.pending.as_ref().and_then(|pending| {
            pending
                .gated
                .as_ref()
                .map(|gated| (gated.input.is_empty(), gated.fingerprint, gated.input.len()))
        }) else {
            return;
        };
        if empty {
            log::info!("dictate final has no speech left, {count} samples");
            let text = self.committed.clone();
            self.finish(FinalOutcome {
                text,
                cancelled: false,
            });
            return;
        }
        if !self.model_ready {
            if !self.loading {
                self.start_load();
            }
            return;
        }
        if self.pass_running {
            if self.inflight.as_ref().is_some_and(|pass| {
                !pass.final_pass
                    && !self.commit_pass
                    && pass.fingerprint == fingerprint
                    && pass.len == len
            }) {
                self.reuse_inflight = true;
            }
            return;
        }
        if let Some(text) = self.completed.as_ref().and_then(|done| {
            (done.fingerprint == fingerprint && done.len == len).then(|| done.text.clone())
        }) {
            self.final_reused = true;
            log::info!(
                "dictate final reused partial, {} ms, {count} samples",
                self.final_started.elapsed().as_millis()
            );
            self.finish(FinalOutcome {
                text: self.joined(&text),
                cancelled: false,
            });
            return;
        }
        let input = self
            .pending
            .as_ref()
            .and_then(|pending| pending.gated.as_ref().map(|gated| gated.input.clone()))
            .unwrap_or_default();
        self.start_transcribe(input, true);
    }

    fn ensure_dictate_window(&mut self) {
        let needs = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.gated.is_none() && !pending.cancelled);
        if !needs {
            return;
        }
        let samples = self
            .pending
            .as_mut()
            .map(|pending| std::mem::take(&mut pending.samples))
            .unwrap_or_default();
        self.gate.observe(&samples);
        let input = vad::model_input_span(
            &samples,
            &self.gate.segments(),
            self.window_start,
            samples.len(),
        );
        let fingerprint = vad::fingerprint(&input);
        if let Some(pending) = self.pending.as_mut() {
            pending.samples = samples;
            pending.gated = Some(GatedAudio { input, fingerprint });
        }
    }

    fn finish_dictate(&mut self, outcome: FinalOutcome) {
        if self.pass_running {
            self.pass_id = self.pass_id.wrapping_add(1);
            self.pass_running = false;
            self.final_pass = false;
            self.commit_pass = false;
            self.inflight = None;
            self.reuse_inflight = false;
        }
        let count = self
            .pending
            .as_ref()
            .map(|pending| pending.samples.len())
            .unwrap_or(0);
        log::info!(
            "dictate hold ended after {} ms, {count} samples, cancelled {}",
            self.hold_started.elapsed().as_millis(),
            outcome.cancelled
        );
        self.pending = None;
        self.phase = Phase::Idle;
        self.last_used = Some(Instant::now());
        self.release_dictate();
        self.insert_dictation(&outcome);
        self.emit_state("idle");
        self.mode = HoldMode::Bar;
    }

    fn fail_dictate(&mut self, message: String) {
        let _ = self.live.request_stop();
        self.pass_id = self.pass_id.wrapping_add(1);
        self.pass_running = false;
        self.final_pass = false;
        self.commit_pass = false;
        self.inflight = None;
        self.reuse_inflight = false;
        self.pending = None;
        log::error!("dictate hold failed: {message}");
        log::info!(
            "dictate hold ended after {} ms, cancelled true",
            self.hold_started.elapsed().as_millis()
        );
        self.phase = Phase::Idle;
        self.last_used = Some(Instant::now());
        self.release_dictate();
        self.emit_done("error", Some(message));
        crate::dictate_window::hide_later(&self.app);
        self.emit_state("idle");
        self.mode = HoldMode::Bar;
    }

    fn cancel_dictate(&mut self) {
        let _ = self.live.request_stop();
        self.pass_id = self.pass_id.wrapping_add(1);
        self.pass_running = false;
        self.final_pass = false;
        self.commit_pass = false;
        self.inflight = None;
        self.reuse_inflight = false;
        self.pending = None;
        log::info!(
            "dictate cancelled after {} ms",
            self.hold_started.elapsed().as_millis()
        );
        self.phase = Phase::Idle;
        self.last_used = Some(Instant::now());
        self.release_dictate();
        self.emit_done("cancelled", None);
        crate::dictate_window::hide_now(&self.app);
        self.emit_state("idle");
        self.mode = HoldMode::Bar;
    }

    fn release_dictate(&mut self) {
        self.live.release_claim();
        self.live.set_latched(false);
        self.live.clear_arm();
        set_dictate_keys(KEYS_OFF);
        self.latched = false;
    }

    fn insert_dictation(&mut self, outcome: &FinalOutcome) {
        if outcome.cancelled {
            self.emit_done("cancelled", None);
            crate::dictate_window::hide_now(&self.app);
            return;
        }
        let spoken = super::dictation_text::apply_spoken_commands(&outcome.text);
        let continues = self.last_paste.as_ref().is_some_and(|(target, at)| {
            continues_previous(target.same_as(&self.target), at.elapsed())
        });
        let text = super::dictation_text::for_paste(&spoken, continues);
        // A spoken "new line" on its own is a line break to insert, not an empty hold.
        if text.trim().is_empty() && !text.contains('\n') {
            self.emit_done("empty", None);
            crate::dictate_window::hide_now(&self.app);
            return;
        }
        if self
            .target
            .same_as(&crate::dictate_window::Anchor::current())
        {
            match crate::clipboard::paste_dictation(&text) {
                Ok(crate::clipboard::PasteOutcome::Pasted) => {
                    self.last_paste = Some((self.target, Instant::now()));
                    log::info!("dictate pasted");
                    self.emit_done("pasted", None);
                    crate::dictate_window::hide_later(&self.app);
                }
                Ok(crate::clipboard::PasteOutcome::NeedsPermission) => {
                    log::info!("dictate needs permission");
                    self.emit_done("needsPermission", None);
                    crate::dictate_window::hide_later(&self.app);
                }
                Err(err) => {
                    log::error!("dictate paste failed: {err}");
                    self.emit_done("error", Some(err));
                    crate::dictate_window::hide_later(&self.app);
                }
            }
        } else {
            match crate::clipboard::copy_text(&text) {
                Ok(()) => {
                    log::info!("dictate copied");
                    self.emit_done("copied", None);
                    crate::dictate_window::hide_later(&self.app);
                }
                Err(err) => {
                    log::error!("dictate copy failed: {err}");
                    self.emit_done("error", Some(err));
                    crate::dictate_window::hide_later(&self.app);
                }
            }
        }
    }

    fn emit_state(&self, state: &'static str) {
        if self.mode == HoldMode::Dictate {
            emit_pill(
                &self.app,
                "dictate-state",
                DictateStateEvent {
                    state,
                    latched: self.latched,
                    model_ready: self.model_ready,
                },
            );
            return;
        }
        emit(
            &self.app,
            "voice-state",
            StateEvent {
                state,
                model_ready: self.model_ready,
            },
        );
    }

    fn emit_level(&self, level: f32) {
        if self.mode == HoldMode::Dictate {
            emit_pill(&self.app, "dictate-level", LevelEvent { level });
            return;
        }
        emit(&self.app, "voice-level", LevelEvent { level });
    }

    fn emit_partial(&self, text: &str) {
        if self.mode == HoldMode::Dictate {
            emit_pill(
                &self.app,
                "dictate-partial",
                TextEvent {
                    text: text.to_string(),
                },
            );
            return;
        }
        emit(
            &self.app,
            "voice-partial",
            TextEvent {
                text: text.to_string(),
            },
        );
    }

    fn emit_done(&self, outcome: &'static str, message: Option<String>) {
        emit_pill(&self.app, "dictate-done", DoneEvent { outcome, message });
    }

    fn emit_final(&self, text: &str, cancelled: bool) {
        emit(
            &self.app,
            "voice-final",
            FinalEvent {
                text: text.to_string(),
                cancelled,
            },
        );
    }

    fn emit_error(&self, message: &str) {
        emit(
            &self.app,
            "voice-error",
            ErrorEvent {
                message: message.to_string(),
            },
        );
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partials_wait_for_audio_a_free_model_and_a_quarter_second() {
        let half = samples_for(MIN_PARTIAL);
        assert!(!should_start_partial(true, false, half - 1, PARTIAL_EVERY));
        assert!(!should_start_partial(false, false, half, PARTIAL_EVERY));
        assert!(!should_start_partial(true, true, half, PARTIAL_EVERY));
        assert!(!should_start_partial(
            true,
            false,
            half,
            PARTIAL_EVERY - Duration::from_millis(1)
        ));
        assert!(should_start_partial(true, false, half, PARTIAL_EVERY));
    }

    #[test]
    fn a_tap_or_blank_transcript_is_an_empty_final_and_cancel_discards_it() {
        assert!(is_tap(samples_for(TAP_MAX) - 1));
        assert!(!is_tap(samples_for(TAP_MAX)));
        assert_eq!(
            final_outcome(100, "open mail", false),
            FinalOutcome {
                text: String::new(),
                cancelled: false,
            }
        );
        assert_eq!(
            final_outcome(samples_for(Duration::from_secs(2)), "  ", false),
            FinalOutcome {
                text: String::new(),
                cancelled: false,
            }
        );
        assert_eq!(
            final_outcome(samples_for(Duration::from_secs(2)), "  notes  ", false),
            FinalOutcome {
                text: "notes".to_string(),
                cancelled: false,
            }
        );
        assert_eq!(
            final_outcome(samples_for(Duration::from_secs(2)), "notes", true),
            FinalOutcome {
                text: String::new(),
                cancelled: true,
            }
        );
    }

    #[test]
    fn partials_emit_only_when_the_text_changes() {
        assert!(!partial_changed("", ""));
        assert!(!partial_changed("notes", " notes "));
        assert!(partial_changed("", "notes"));
        assert!(partial_changed("note", "notes"));
        assert!(partial_changed("notes", ""));
    }

    #[test]
    fn a_short_dictate_release_latches_and_the_longer_caps_hold() {
        assert!(release_latches(TAP_MAX - Duration::from_millis(1)));
        assert!(!release_latches(TAP_MAX));
        assert!(silence_finishes(LATENT_SILENCE));
        assert!(!silence_finishes(LATENT_SILENCE - Duration::from_millis(1)));
        assert!(continues_previous(
            true,
            CONTINUE_FOR - Duration::from_millis(1)
        ));
        assert!(!continues_previous(true, CONTINUE_FOR));
        assert!(!continues_previous(false, Duration::from_secs(1)));
        assert_eq!(DICTATE_CAP, Duration::from_secs(10 * 60));
        assert_eq!(samples_for(DICTATE_CAP), SAMPLE_RATE as usize * 600);
    }

    #[test]
    fn the_hold_cap_is_thirty_seconds_and_a_partial_needs_half_a_second() {
        assert_eq!(samples_for(HOLD_CAP), SAMPLE_RATE as usize * 30);
        assert_eq!(samples_for(MIN_PARTIAL), SAMPLE_RATE as usize / 2);
        assert_eq!(samples_for(TAP_MAX), (SAMPLE_RATE as usize * 3) / 10);
        assert!(HOLD_CAP.as_secs() == 30);
        assert!(IDLE_UNLOAD.as_secs() == 15 * 60);
    }
}
