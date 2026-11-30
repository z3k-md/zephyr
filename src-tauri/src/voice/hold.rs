//! One use of voice, as a state machine.
//!
//! A hold is the voice shortcut held to talk into the bar, or the dictate shortcut held
//! (or tapped, to keep listening) to type into the app in front. [`Hold`] is told what
//! happens: keys, what the microphone recorded, what the model answered, the time. It
//! answers with what to do about it: [`Ask`]s for the microphone and the model, and
//! [`Effect`]s for the rest of the app. It reads the microphone it was told is open, and
//! otherwise touches no device, window or thread, so a whole hold can be played in a test.
//!
//! There is one hold at a time. A press of either shortcut during a hold is ignored,
//! except the press that ends a tapped dictation. The two kinds of hold share everything
//! here but what [`Policy`] answers and the few places marked as dictation's own.
//!
//! Partials and the final pass see the speech gate's trimmed buffer, not the raw hold.
//! A partial runs only when that buffer gains speech; trailing silence does not start one.
//! If the final buffer is the one a partial already transcribed, that text is reused.
//!
//! Audio and transcript text are never logged.

use std::time::{Duration, Instant};

use super::dictation_text;
pub(super) use super::policy::Policy;
use super::ports::{Mic, NOT_INSTALLED, Reply};
use super::target::Target;
use super::vad::{self, SpeechCursor, SpeechGate};

pub(super) const SAMPLE_RATE: u32 = 16_000;
const PARTIAL_EVERY: Duration = Duration::from_millis(250);
const MIN_PARTIAL: Duration = Duration::from_millis(500);
/// A bar hold with less audio than this is a tap: nothing was said. A dictate key let go
/// sooner than this is a tap too, and leaves the dictation listening.
const TAP_MAX: Duration = Duration::from_millis(300);
/// A paste continues the previous one when it hits the same target within this long.
const CONTINUE_FOR: Duration = Duration::from_secs(2 * 60);
const IDLE_UNLOAD: Duration = Duration::from_secs(15 * 60);
const LEVEL_EVERY: Duration = Duration::from_millis(50);

pub(super) fn samples_for(duration: Duration) -> usize {
    (u128::from(SAMPLE_RATE) * duration.as_millis() / 1_000) as usize
}

/// A key the hold answers to. Enter and Esc come from the keyboard hook, which only
/// Windows has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) enum Key {
    BarDown,
    BarUp,
    DictateDown,
    DictateUp,
    /// Enter, taken from the app in front while a dictation listens.
    Enter,
    /// Esc, taken from the app in front while a dictation runs.
    Escape,
}

/// Something that happened.
#[derive(Debug)]
pub(super) enum Event {
    Key(Key),
    /// The bar's Esc, or anything else that drops the hold and what was said.
    Cancel,
    /// Drop the model. A hold in progress is cancelled first.
    Unload,
    /// The answer to [`Effect::Begin`].
    Began(Scene),
    /// The answer to [`Ask::OpenMic`]: the microphone is recording.
    MicOpened,
    /// The answer to [`Ask::OpenMic`] when the device would not open.
    MicFailed(String),
    /// The answer to [`Out::CloseMic`] with `keep`: everything the microphone recorded.
    Captured(Vec<f32>),
    /// The answer to [`Out::Resume`].
    Resume,
    Speech(Reply),
    /// The model's thread has gone away; nothing will be answered.
    SpeechStopped(String),
    /// The answer to [`Effect::Aim`]: what is in front now.
    Front(Target),
    /// The answer to [`Effect::Paste`] or [`Effect::Copy`].
    Placed(Placed),
}

/// What the outer part saw when it looked at the app for a hold that was just claimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Scene {
    /// Settings is recording a shortcut, so the keys are not a press.
    pub recording: bool,
    /// Voice input is turned on.
    pub enabled: bool,
    /// The speech model is on disk.
    pub installed: bool,
    /// What is in front, for a dictation to aim at.
    pub front: Target,
}

/// How putting a dictation's words into the target went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Placed {
    Pasted,
    /// On the clipboard, but keystrokes can't be sent yet.
    NeedsPermission,
    Copied,
    Failed(String),
}

/// What the hold wants done, in order.
#[derive(Debug)]
pub(super) enum Out {
    /// Close the microphone now, on the thread that is asking. With `keep`, what it
    /// recorded comes back as [`Event::Captured`]; without, the audio is dropped.
    CloseMic {
        keep: bool,
    },
    /// Come back with [`Event::Resume`] from the thread that does the hold's work. The
    /// key that closed the microphone arrived on a thread that should not be kept.
    Resume,
    Ask(Ask),
    Effect(Effect),
}

/// A request to the microphone or the model.
pub(super) enum Ask {
    /// Open the microphone for a hold of up to this long. Answered with
    /// [`Event::MicOpened`] or [`Event::MicFailed`].
    OpenMic(Duration),
    Load {
        generation: u64,
    },
    Transcribe {
        id: u64,
        samples: Vec<f32>,
    },
    Unload,
}

impl std::fmt::Debug for Ask {
    /// Sample counts only. Audio is never printed.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ask::OpenMic(longest) => write!(out, "OpenMic({longest:?})"),
            Ask::Load { generation } => write!(out, "Load({generation})"),
            Ask::Transcribe { id, samples } => {
                write!(out, "Transcribe({id}, {} samples)", samples.len())
            }
            Ask::Unload => write!(out, "Unload"),
        }
    }
}

/// Something for the rest of the app: a window to show, an event for a page, words to
/// put somewhere.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Effect {
    /// Look at the app for the hold that was just claimed. Answered with [`Event::Began`].
    Begin(Policy),
    ShowBar,
    /// Show the dictation pill on the screen this target is on.
    ShowPill(Target),
    HidePill(Hide),
    /// Which keys to keep from the app in front from now on.
    TakeKeys(Taking),
    Bar(BarEvent),
    Pill(PillEvent),
    /// Say what is in front now. Answered with [`Event::Front`].
    Aim,
    /// Paste these words into the app in front. Answered with [`Event::Placed`].
    Paste(String),
    /// Leave these words on the clipboard. Answered with [`Event::Placed`].
    Copy(String),
    /// The model is out of memory, for whoever asked for that.
    Unloaded,
}

/// An event for the bar's page.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum BarEvent {
    State { stage: Stage, model_ready: bool },
    Level(f32),
    Partial(String),
    Final { text: String, cancelled: bool },
    Error(String),
}

/// An event for the dictation pill's page.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum PillEvent {
    State {
        stage: Stage,
        latched: bool,
        model_ready: bool,
    },
    Level(f32),
    Partial(String),
    Done {
        outcome: Outcome,
        message: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Listening,
    Finishing,
    Idle,
}

/// How a dictation ended, for the pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Pasted,
    Copied,
    NeedsPermission,
    Empty,
    Cancelled,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hide {
    /// At once: an empty or cancelled dictation has nothing to leave on screen.
    Now,
    /// After the outcome has been up long enough to read.
    Later,
}

/// Which keys the keyboard hook keeps from the app in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Taking {
    Nothing,
    /// A dictation is listening: Esc cancels it and Enter finishes it.
    EscAndEnter,
    /// A dictation is finishing: Esc still cancels it.
    Esc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    /// A key claimed the hold. Nothing else can start one, and the outer part has been
    /// asked to look at the app.
    Claimed,
    Listening,
    Finishing,
}

/// What the hold believes about the microphone. Only [`Ask::OpenMic`] and
/// [`Out::CloseMic`] change the real one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MicState {
    Closed,
    /// Asked to open. `stop` is a release that landed before the device was up.
    Opening {
        stop: bool,
    },
    Open,
    /// Asked to close and hand back its audio.
    Closing,
}

/// What landed on a hold between its claim and its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Early {
    Nothing,
    Released,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PassKind {
    Partial,
    /// A dictation window that has reached its pause. Its text is kept and the window
    /// moves to `end`, a sample of the hold's buffer.
    Commit {
        end: usize,
    },
    Final,
}

/// The one buffer inside the model.
struct Pass {
    id: u64,
    kind: PassKind,
    len: usize,
    fingerprint: u64,
    /// This partial is already the final buffer. Its text ends the hold.
    reuse: bool,
}

/// A partial the model has answered, kept in case the final buffer is the same one.
struct Transcribed {
    len: usize,
    fingerprint: u64,
    text: String,
}

/// What the microphone recorded, once it has closed.
struct Pending {
    samples: Vec<f32>,
    /// The trimmed audio the final pass sees.
    gated: Option<Gated>,
}

struct Gated {
    input: Vec<f32>,
    fingerprint: u64,
}

struct Model {
    ready: bool,
    loading: bool,
    generation: u64,
}

/// What only a dictation keeps.
struct Dictation {
    /// When the dictate key went down, while it is still down.
    held_since: Option<Instant>,
    /// A tap left the dictation listening with the key up. The next press ends it.
    latched: bool,
    /// The text of the windows already closed.
    committed: String,
    last_speech: Instant,
    /// What was in front when the dictation began.
    target: Target,
}

/// A finished dictation's words on their way into its target.
struct Placing {
    /// The words, until they are handed over to be pasted or copied.
    text: Option<String>,
    target: Target,
}

/// How a hold ends.
enum Ending {
    Said(String),
    Cancelled,
    Failed(String),
}

pub(super) struct Hold {
    /// The time of the event being handled.
    now: Instant,
    out: Vec<Out>,
    phase: Phase,
    policy: Policy,
    mic: MicState,
    early: Early,
    model: Model,
    gate: SpeechGate,
    pass: Option<Pass>,
    passes: u64,
    transcribed: Option<Transcribed>,
    /// The speech and the window of the partial most recently handed to the model.
    submitted: Option<(SpeechCursor, usize)>,
    last_partial: String,
    last_partial_at: Instant,
    last_level_at: Instant,
    started: Instant,
    final_started: Instant,
    last_used: Option<Instant>,
    pending: Option<Pending>,
    /// Where the audio still to be transcribed starts in the hold's buffer. A dictation
    /// moves it on with each commit.
    window_start: usize,
    passes_run: u32,
    passes_skipped: u32,
    final_reused: bool,
    dictation: Dictation,
    placing: Option<Placing>,
    /// Where the last dictation was pasted, and when.
    last_paste: Option<(Target, Instant)>,
}

impl Hold {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            now,
            out: Vec::new(),
            phase: Phase::Idle,
            policy: Policy::Bar,
            mic: MicState::Closed,
            early: Early::Nothing,
            model: Model {
                ready: false,
                loading: false,
                generation: 0,
            },
            gate: SpeechGate::new(),
            pass: None,
            passes: 0,
            transcribed: None,
            submitted: None,
            last_partial: String::new(),
            last_partial_at: now,
            last_level_at: now,
            started: now,
            final_started: now,
            last_used: None,
            pending: None,
            window_start: 0,
            passes_run: 0,
            passes_skipped: 0,
            final_reused: false,
            dictation: Dictation {
                held_since: None,
                latched: false,
                committed: String::new(),
                last_speech: now,
                target: Target::none(),
            },
            placing: None,
            last_paste: None,
        }
    }

    /// Takes one event and returns what to do about it, in order.
    pub(super) fn handle(&mut self, event: Event, now: Instant) -> Vec<Out> {
        self.now = now;
        match event {
            Event::Key(key) => self.on_key(key),
            Event::Cancel => self.on_cancel(),
            Event::Unload => self.on_unload(),
            Event::Began(scene) => self.on_began(scene),
            Event::MicOpened => self.on_mic_opened(),
            Event::MicFailed(message) => self.on_mic_failed(message),
            Event::Captured(samples) => self.on_captured(samples),
            Event::Resume => self.pump_final(),
            Event::Speech(Reply::Loaded { generation, result }) => {
                self.on_loaded(generation, result);
            }
            Event::Speech(Reply::Transcript { id, result }) => self.on_transcript(id, result),
            Event::Speech(Reply::Unloaded) => self.say(Effect::Unloaded),
            Event::SpeechStopped(message) => self.on_speech_stopped(message),
            Event::Front(front) => self.on_front(front),
            Event::Placed(placed) => self.on_placed(placed),
        }
        std::mem::take(&mut self.out)
    }

    /// Lets time pass. While listening this reads what `mic` has recorded so far.
    pub(super) fn tick(&mut self, mic: &impl Mic, now: Instant) -> Vec<Out> {
        self.now = now;
        match self.phase {
            Phase::Listening if self.mic == MicState::Open => self.listen(mic),
            Phase::Listening | Phase::Claimed => {}
            Phase::Finishing => self.pump_final(),
            Phase::Idle => self.maybe_unload(),
        }
        std::mem::take(&mut self.out)
    }

    /// How long to wait for an event before the next [`Self::tick`]. Nothing while there
    /// is no hold and no model to unload.
    pub(super) fn pause(&self) -> Option<Duration> {
        match self.phase {
            Phase::Idle if !self.model.ready && !self.model.loading => None,
            Phase::Idle => Some(Duration::from_secs(30)),
            _ => Some(Duration::from_millis(50)),
        }
    }

    fn say(&mut self, effect: Effect) {
        self.out.push(Out::Effect(effect));
    }

    fn ask(&mut self, ask: Ask) {
        self.out.push(Out::Ask(ask));
    }

    fn since(&self, earlier: Instant) -> Duration {
        self.now.saturating_duration_since(earlier)
    }

    fn say_state(&mut self, stage: Stage) {
        let state = self
            .policy
            .state(stage, self.dictation.latched, self.model.ready);
        self.say(state);
    }

    fn on_key(&mut self, key: Key) {
        match key {
            // A press during a hold is ignored: one hold at a time.
            Key::BarDown => {
                if self.phase == Phase::Idle {
                    self.claim(Policy::Bar);
                }
            }
            Key::BarUp => {
                if self.policy == Policy::Bar {
                    self.stop_listening();
                }
            }
            Key::DictateDown => {
                if self.phase == Phase::Idle {
                    self.claim(Policy::Dictate);
                } else if self.policy == Policy::Dictate && self.dictation.latched {
                    // The press that ends a tapped dictation.
                    self.stop_listening();
                }
            }
            Key::DictateUp => self.on_dictate_up(),
            // Finishes the dictation as a press of the shortcut would, held or tapped.
            // The key coming up afterwards has nothing left to end.
            Key::Enter => {
                if self.policy == Policy::Dictate && self.phase != Phase::Idle {
                    self.dictation.held_since = None;
                    self.stop_listening();
                }
            }
            Key::Escape => self.on_cancel(),
        }
    }

    /// Dictation's own: a release before [`TAP_MAX`] leaves it listening, a longer one
    /// finishes it. The release of the press that ended a tapped dictation is ignored.
    fn on_dictate_up(&mut self) {
        let Some(down_at) = self.dictation.held_since.take() else {
            return;
        };
        if self.since(down_at) >= TAP_MAX {
            self.stop_listening();
            return;
        }
        self.dictation.latched = true;
        if self.phase == Phase::Listening {
            log::info!("dictate latched");
            self.say_state(Stage::Listening);
        }
    }

    fn claim(&mut self, policy: Policy) {
        self.phase = Phase::Claimed;
        self.policy = policy;
        self.early = Early::Nothing;
        self.dictation.held_since = (policy == Policy::Dictate).then_some(self.now);
        self.dictation.latched = false;
        self.say(Effect::Begin(policy));
    }

    fn on_began(&mut self, scene: Scene) {
        if self.phase != Phase::Claimed {
            return;
        }
        if scene.recording || !scene.enabled {
            self.phase = Phase::Idle;
            self.dictation.held_since = None;
            self.dictation.latched = false;
            return;
        }
        self.started = self.now;
        self.dictation.target = scene.front;
        self.dictation.last_speech = self.started;
        self.dictation.committed.clear();
        let show = self.policy.show(self.dictation.target);
        if !scene.installed {
            self.say(show);
            self.fail(NOT_INSTALLED.to_string());
            return;
        }
        if self.policy == Policy::Dictate {
            self.say(Effect::TakeKeys(Taking::EscAndEnter));
        }
        self.phase = Phase::Listening;
        self.last_partial_at = self.started;
        self.last_level_at = self
            .started
            .checked_sub(LEVEL_EVERY)
            .unwrap_or(self.started);
        self.last_partial.clear();
        self.gate = SpeechGate::new();
        self.pass = None;
        self.transcribed = None;
        self.submitted = None;
        self.window_start = 0;
        self.passes_run = 0;
        self.passes_skipped = 0;
        self.final_reused = false;
        self.say(show);
        match self.early {
            // The key was already up: there is nothing to record.
            Early::Released => {
                self.begin_finish(Vec::new());
                return;
            }
            Early::Cancelled => {
                self.cancel();
                return;
            }
            Early::Nothing => {}
        }
        if !self.model.ready && !self.model.loading {
            self.start_load();
        }
        // After the bar's own show event, so a remembered view is replaced by search. A
        // second listening event during the hold only says the model finished loading.
        self.say_state(Stage::Listening);
        log::info!(
            "{} listening, model {}",
            self.policy.name(),
            if self.model.ready { "ready" } else { "loading" }
        );
        self.mic = MicState::Opening { stop: false };
        self.ask(Ask::OpenMic(self.policy.longest_hold()));
    }

    /// The key came up, or the hold ran out: close the microphone and finish with what
    /// it recorded.
    fn stop_listening(&mut self) {
        match (self.phase, self.mic) {
            (Phase::Claimed, _) => {
                if self.early == Early::Nothing {
                    self.early = Early::Released;
                }
            }
            (Phase::Listening, MicState::Open) => {
                self.mic = MicState::Closing;
                self.out.push(Out::CloseMic { keep: true });
            }
            // It closes as soon as it reports open.
            (Phase::Listening, MicState::Opening { .. }) => {
                self.mic = MicState::Opening { stop: true };
            }
            _ => {}
        }
    }

    fn on_cancel(&mut self) {
        match self.phase {
            Phase::Idle => {}
            Phase::Claimed => self.early = Early::Cancelled,
            // A cancel while the device is still starting ends the hold as a release
            // does: empty, not cancelled.
            Phase::Listening if matches!(self.mic, MicState::Opening { .. }) => {
                self.mic = MicState::Opening { stop: true };
            }
            Phase::Listening | Phase::Finishing => self.cancel(),
        }
    }

    fn cancel(&mut self) {
        log::info!(
            "{} hold cancelled after {} ms",
            self.policy.name(),
            self.since(self.started).as_millis()
        );
        self.end(Ending::Cancelled);
    }

    fn on_unload(&mut self) {
        match self.phase {
            Phase::Idle => {}
            Phase::Claimed => self.early = Early::Cancelled,
            Phase::Listening | Phase::Finishing => self.cancel(),
        }
        self.unload();
    }

    fn unload(&mut self) {
        self.model.generation = self.model.generation.wrapping_add(1);
        self.model.loading = false;
        self.model.ready = false;
        self.ask(Ask::Unload);
    }

    fn maybe_unload(&mut self) {
        let Some(last) = self.last_used else {
            return;
        };
        if self.model.ready && self.since(last) >= IDLE_UNLOAD {
            log::info!(
                "voice model unloaded after {} minutes idle",
                self.since(last).as_secs() / 60
            );
            self.unload();
        }
    }

    fn start_load(&mut self) {
        self.model.generation = self.model.generation.wrapping_add(1);
        self.model.loading = true;
        self.ask(Ask::Load {
            generation: self.model.generation,
        });
    }

    fn on_loaded(&mut self, generation: u64, result: Result<(), String>) {
        if generation != self.model.generation {
            return;
        }
        self.model.loading = false;
        match result {
            Ok(()) => {
                self.model.ready = true;
                log::info!("voice model ready");
                match self.phase {
                    Phase::Listening => self.say_state(Stage::Listening),
                    Phase::Finishing => self.pump_final(),
                    Phase::Idle | Phase::Claimed => {}
                }
            }
            Err(err) => {
                log::error!("voice model failed to load: {err}");
                self.model.ready = false;
                if self.in_progress() {
                    self.fail(err);
                }
            }
        }
    }

    fn on_speech_stopped(&mut self, message: String) {
        self.pass = None;
        if self.in_progress() {
            self.fail(message);
        }
    }

    /// Listening or finishing: past the claim and not yet over.
    fn in_progress(&self) -> bool {
        matches!(self.phase, Phase::Listening | Phase::Finishing)
    }

    fn on_mic_opened(&mut self) {
        match self.mic {
            MicState::Opening { stop: false } => self.mic = MicState::Open,
            MicState::Opening { stop: true } => {
                self.mic = MicState::Closing;
                self.out.push(Out::CloseMic { keep: true });
            }
            // The hold ended while the device was starting.
            _ => self.out.push(Out::CloseMic { keep: false }),
        }
    }

    fn on_mic_failed(&mut self, message: String) {
        if matches!(self.mic, MicState::Opening { .. }) {
            self.mic = MicState::Closed;
            self.fail(message);
        }
    }

    fn on_captured(&mut self, samples: Vec<f32>) {
        if self.mic != MicState::Closing {
            return;
        }
        self.mic = MicState::Closed;
        if self.phase == Phase::Listening {
            log::info!(
                "{} microphone closed, {} samples",
                self.policy.name(),
                samples.len()
            );
            self.begin_finish(samples);
        }
    }

    fn listen(&mut self, mic: &impl Mic) {
        if let Some(err) = mic.take_error() {
            self.fail(err);
            return;
        }
        mic.with_samples(|audio| self.gate.observe(audio));
        if self.since(self.last_level_at) >= LEVEL_EVERY {
            self.last_level_at = self.now;
            if let Some(level) = mic.level() {
                let level = self.policy.level(level);
                self.say(level);
            }
        }
        let longest = self.policy.longest_hold();
        if self.since(self.started) >= longest {
            log::info!(
                "{} hold capped at {} s",
                self.policy.name(),
                longest.as_secs()
            );
            self.stop_listening();
            return;
        }
        // Dictation's own: with the key up, a long silence is the end of it.
        if self.gate.cursor().open {
            self.dictation.last_speech = self.now;
        } else if self.dictation.latched
            && self.since(self.dictation.last_speech) >= self.policy.latched_silence()
        {
            log::info!("dictate ended after a silence");
            self.stop_listening();
            return;
        }
        self.maybe_partial(mic);
    }

    /// A partial pass runs only when the model is up, nothing else is running, the window
    /// holds at least half a second of trimmed audio, the previous pass started at least
    /// 250 ms ago, and the window has gained speech since.
    fn maybe_partial(&mut self, mic: &impl Mic) {
        if self.policy.commits() && self.try_commit(mic) {
            return;
        }
        let len = mic.with_samples(<[f32]>::len);
        let input_len =
            vad::model_input_span_len(len, &self.gate.segments(), self.window_start, len);
        if !self.model.ready
            || self.pass.is_some()
            || input_len < samples_for(MIN_PARTIAL)
            || self.since(self.last_partial_at) < PARTIAL_EVERY
        {
            return;
        }
        // Trailing silence only moves the cursor once, when the segment closes with
        // its pad full. That pass sees what the final would, so release can reuse it.
        if self.submitted == Some((self.gate.cursor(), self.window_start)) {
            self.passes_skipped = self.passes_skipped.saturating_add(1);
            self.last_partial_at = self.now;
            return;
        }
        // Only the open window is copied, and its fingerprint is taken after the
        // microphone's buffer is let go.
        let window_start = self.window_start;
        let gate = &mut self.gate;
        let input = mic.with_samples(|audio| {
            gate.observe(audio);
            vad::model_input_span(audio, &gate.segments(), window_start, audio.len())
        });
        if input.len() < samples_for(MIN_PARTIAL) {
            return;
        }
        if self.submitted == Some((self.gate.cursor(), self.window_start)) {
            self.passes_skipped = self.passes_skipped.saturating_add(1);
            self.last_partial_at = self.now;
            return;
        }
        self.submitted = Some((self.gate.cursor(), self.window_start));
        self.last_partial_at = self.now;
        self.start_pass(input, PassKind::Partial);
    }

    /// Dictation's own: starts a commit pass when the open window should close. True when
    /// one was started.
    fn try_commit(&mut self, mic: &impl Mic) -> bool {
        if self.pass.is_some() || !self.model.ready {
            return false;
        }
        let window_start = self.window_start;
        let gate = &self.gate;
        let Some((cut, input)) = mic.with_samples(|audio| {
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
        log::info!(
            "dictate commit queued, {} samples, forced {}",
            input.len(),
            cut.forced
        );
        self.start_pass(input, PassKind::Commit { end: cut.end });
        true
    }

    fn start_pass(&mut self, samples: Vec<f32>, kind: PassKind) {
        self.passes = self.passes.wrapping_add(1);
        let pass = Pass {
            id: self.passes,
            kind,
            len: samples.len(),
            fingerprint: vad::fingerprint(&samples),
            reuse: false,
        };
        log::debug!("voice queued {kind:?} pass, {} samples", pass.len);
        self.ask(Ask::Transcribe {
            id: pass.id,
            samples,
        });
        self.pass = Some(pass);
        self.passes_run = self.passes_run.saturating_add(1);
    }

    fn begin_finish(&mut self, samples: Vec<f32>) {
        if self.policy == Policy::Dictate {
            self.say(Effect::TakeKeys(Taking::Esc));
        }
        self.gate.observe(&samples);
        self.final_reused = false;
        self.phase = Phase::Finishing;
        self.final_started = self.now;
        self.say_state(Stage::Finishing);
        self.pending = Some(Pending {
            samples,
            gated: None,
        });
        // Trimming the audio and starting the final pass wait for the hold's own thread.
        self.out.push(Out::Resume);
    }

    /// Moves a finishing hold along: ends it if the text is already known, or starts the
    /// final pass once the model is free.
    fn pump_final(&mut self) {
        let Some(count) = self.pending.as_ref().map(|pending| pending.samples.len()) else {
            return;
        };
        if self.policy.taps() && count < samples_for(TAP_MAX) {
            log::info!("{} tap, {count} samples", self.policy.name());
            self.finish("");
            return;
        }
        // The window moves when a commit lands, and that pumps again.
        if matches!(
            self.pass,
            Some(Pass {
                kind: PassKind::Commit { .. },
                ..
            })
        ) {
            return;
        }
        let Some((empty, fingerprint, len)) = self.gated() else {
            return;
        };
        if empty {
            // No speech left in the window: the model is not called.
            log::info!(
                "{} final skipped, no speech, {count} samples",
                self.policy.name()
            );
            self.finish("");
            return;
        }
        if !self.model.ready {
            if !self.model.loading {
                self.start_load();
            }
            return;
        }
        // A pass already running has to finish before a new one starts. If it is
        // already this exact buffer, its text becomes the final.
        if let Some(pass) = self.pass.as_mut() {
            if pass.kind == PassKind::Partial && pass.fingerprint == fingerprint && pass.len == len
            {
                pass.reuse = true;
            }
            return;
        }
        if let Some(text) = self.transcribed.as_ref().and_then(|done| {
            (done.fingerprint == fingerprint && done.len == len).then(|| done.text.clone())
        }) {
            self.final_reused = true;
            log::info!(
                "{} final reused partial, {} ms, {count} samples",
                self.policy.name(),
                self.since(self.final_started).as_millis()
            );
            self.finish(&text);
            return;
        }
        let input = self
            .pending
            .as_ref()
            .and_then(|pending| pending.gated.as_ref().map(|gated| gated.input.clone()))
            .unwrap_or_default();
        self.start_pass(input, PassKind::Final);
    }

    /// The trimmed audio of the window still to be transcribed: whether it is empty, its
    /// fingerprint and its length. Worked out once the microphone has closed, and again
    /// after a commit moves the window.
    fn gated(&mut self) -> Option<(bool, u64, usize)> {
        let pending = self.pending.as_mut()?;
        if pending.gated.is_none() {
            self.gate.observe(&pending.samples);
            let input = vad::model_input_span(
                &pending.samples,
                &self.gate.segments(),
                self.window_start,
                pending.samples.len(),
            );
            let fingerprint = vad::fingerprint(&input);
            pending.gated = Some(Gated { input, fingerprint });
        }
        pending
            .gated
            .as_ref()
            .map(|gated| (gated.input.is_empty(), gated.fingerprint, gated.input.len()))
    }

    fn on_transcript(&mut self, id: u64, result: Result<String, String>) {
        // A transcript for a pass that was forgotten belongs to a hold that is over.
        let Some(pass) = self.pass.take_if(|pass| pass.id == id) else {
            return;
        };
        let text = match result {
            Ok(text) => text.trim().to_string(),
            Err(err) => {
                log::error!("{} transcribe failed: {err}", self.policy.name());
                if pass.kind != PassKind::Partial || pass.reuse || self.phase == Phase::Finishing {
                    self.fail(err);
                }
                return;
            }
        };
        match pass.kind {
            PassKind::Commit { end } => self.commit(end, &text),
            PassKind::Final => {
                log::info!(
                    "{} final pass {} ms",
                    self.policy.name(),
                    self.since(self.final_started).as_millis()
                );
                self.finish(&text);
            }
            PassKind::Partial => {
                self.transcribed = Some(Transcribed {
                    len: pass.len,
                    fingerprint: pass.fingerprint,
                    text: text.clone(),
                });
                if pass.reuse {
                    self.final_reused = true;
                    log::info!(
                        "{} final reused partial, {} ms",
                        self.policy.name(),
                        self.since(self.final_started).as_millis()
                    );
                    self.finish(&text);
                } else if self.phase == Phase::Listening {
                    // Told only when the words changed.
                    let shown = self.shown(&text);
                    if shown.trim() != self.last_partial.trim() {
                        self.last_partial = shown;
                        let partial = self.policy.partial(self.last_partial.clone());
                        self.say(partial);
                    }
                } else if self.phase == Phase::Finishing {
                    self.pump_final();
                }
            }
        }
    }

    /// Dictation's own: keeps a closed window's text and moves the window past it.
    fn commit(&mut self, end: usize, chunk: &str) {
        if !chunk.is_empty() {
            self.dictation.committed = dictation_text::join(&self.dictation.committed, chunk);
        }
        self.window_start = end.max(self.window_start);
        self.transcribed = None;
        self.submitted = None;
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

    /// The whole hold's text, given the model's text for the window still open. The bar
    /// has one window. A dictation has the windows it committed before it.
    fn whole(&self, window: &str) -> String {
        match self.policy {
            Policy::Bar => window.trim().to_string(),
            Policy::Dictate if window.is_empty() => self.dictation.committed.clone(),
            Policy::Dictate => dictation_text::join(&self.dictation.committed, window),
        }
    }

    /// What a partial shows. The pill shows spoken line breaks as breaks.
    fn shown(&self, window: &str) -> String {
        match self.policy {
            Policy::Bar => window.to_string(),
            Policy::Dictate => dictation_text::apply_spoken_commands(&self.whole(window)),
        }
    }

    /// Ends the hold with the model's text for the window that was still open.
    fn finish(&mut self, window: &str) {
        let count = self
            .pending
            .as_ref()
            .map(|pending| pending.samples.len())
            .unwrap_or(0);
        log::info!(
            "{} gate: raw {count} samples, {} speech segments, passes run {} skipped {}, final reused {}",
            self.policy.name(),
            self.gate.segment_count(),
            self.passes_run,
            self.passes_skipped,
            self.final_reused
        );
        log::info!(
            "{} hold ended after {} ms, {count} samples",
            self.policy.name(),
            self.since(self.started).as_millis()
        );
        let text = self.whole(window);
        self.end(Ending::Said(text));
    }

    fn fail(&mut self, message: String) {
        log::error!("{} hold failed: {message}", self.policy.name());
        self.end(Ending::Failed(message));
    }

    /// The one way a hold ends. The microphone closes if it was still open, a pass still
    /// inside the model is forgotten so its transcript cannot land on a later hold, and
    /// the next press can start a new one.
    fn end(&mut self, ending: Ending) {
        // A device still starting is closed when it reports open.
        if self.mic == MicState::Open {
            self.out.push(Out::CloseMic { keep: false });
        }
        self.mic = MicState::Closed;
        self.pass = None;
        self.pending = None;
        self.phase = Phase::Idle;
        self.last_used = Some(self.now);
        self.dictation.held_since = None;
        self.dictation.latched = false;
        match self.policy {
            Policy::Bar => self.end_bar(ending),
            Policy::Dictate => self.end_dictation(ending),
        }
    }

    fn end_bar(&mut self, ending: Ending) {
        let (text, cancelled) = match ending {
            Ending::Said(text) => (text, false),
            Ending::Cancelled => {
                self.say_state(Stage::Finishing);
                (String::new(), true)
            }
            Ending::Failed(message) => {
                self.say(Effect::Bar(BarEvent::Error(message)));
                (String::new(), true)
            }
        };
        self.say(Effect::Bar(BarEvent::Final { text, cancelled }));
        self.say_state(Stage::Idle);
    }

    fn end_dictation(&mut self, ending: Ending) {
        self.say(Effect::TakeKeys(Taking::Nothing));
        match ending {
            Ending::Said(text) => self.place(&text),
            Ending::Cancelled => self.pill_done(Outcome::Cancelled, None, Hide::Now),
            Ending::Failed(message) => self.pill_done(Outcome::Error, Some(message), Hide::Later),
        }
    }

    /// Starts putting a dictation's words into its target. A dictation into the same
    /// target soon after the last one continues it, so its words follow a space.
    fn place(&mut self, said: &str) {
        let spoken = dictation_text::apply_spoken_commands(said);
        let target = self.dictation.target;
        let continues = self.last_paste.is_some_and(|(pasted_into, at)| {
            pasted_into.same_as(&target) && self.since(at) < CONTINUE_FOR
        });
        let text = dictation_text::for_paste(&spoken, continues);
        // A spoken "new line" on its own is a line break to insert, not an empty hold.
        if text.trim().is_empty() && !text.contains('\n') {
            self.pill_done(Outcome::Empty, None, Hide::Now);
            return;
        }
        self.placing = Some(Placing {
            text: Some(text),
            target,
        });
        self.say(Effect::Aim);
    }

    /// The words are pasted only if what they were aimed at is still in front. Anything
    /// else in front gets them on the clipboard instead.
    fn on_front(&mut self, front: Target) {
        let Some(placing) = self.placing.as_mut() else {
            return;
        };
        let Some(text) = placing.text.take() else {
            return;
        };
        if placing.target.same_as(&front) {
            self.say(Effect::Paste(text));
        } else {
            self.say(Effect::Copy(text));
        }
    }

    fn on_placed(&mut self, placed: Placed) {
        let Some(placing) = self.placing.take() else {
            return;
        };
        let (outcome, message) = match placed {
            Placed::Pasted => {
                self.last_paste = Some((placing.target, self.now));
                (Outcome::Pasted, None)
            }
            Placed::NeedsPermission => (Outcome::NeedsPermission, None),
            Placed::Copied => (Outcome::Copied, None),
            Placed::Failed(message) => (Outcome::Error, Some(message)),
        };
        log::info!("dictate {outcome:?}");
        self.pill_done(outcome, message, Hide::Later);
    }

    /// Tells the pill how the dictation ended, hides it, and says the hold is over.
    fn pill_done(&mut self, outcome: Outcome, message: Option<String>, hide: Hide) {
        self.say(Effect::Pill(PillEvent::Done { outcome, message }));
        self.say(Effect::HidePill(hide));
        self.say(Effect::Pill(PillEvent::State {
            stage: Stage::Idle,
            latched: false,
            model_ready: self.model.ready,
        }));
    }
}
