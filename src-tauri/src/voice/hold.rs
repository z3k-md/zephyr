//! One use of voice, as a state machine.
//!
//! A hold is the voice shortcut held to talk into the bar. [`Hold`] is told what happens:
//! keys, what the microphone recorded, what the model answered, the time. It answers with
//! what to do about it: [`Ask`]s for the microphone and the model, and [`Effect`]s for the
//! rest of the app. It reads the microphone it was told is open, and otherwise touches no
//! device, window or thread, so a whole hold can be played in a test.
//!
//! Partials and the final pass see the speech gate's trimmed buffer, not the raw hold.
//! A partial runs only when that buffer gains speech; trailing silence does not start one.
//! If the final buffer is the one a partial already transcribed, that text is reused.
//!
//! Audio and transcript text are never logged.

use std::time::{Duration, Instant};

use super::ports::{Mic, NOT_INSTALLED, Reply};
use super::vad::{self, SpeechCursor, SpeechGate};

pub(super) const SAMPLE_RATE: u32 = 16_000;
const PARTIAL_EVERY: Duration = Duration::from_millis(250);
const MIN_PARTIAL: Duration = Duration::from_millis(500);
/// A hold shorter than this is a tap: nothing was said.
const TAP_MAX: Duration = Duration::from_millis(300);
const HOLD_CAP: Duration = Duration::from_secs(30);
const IDLE_UNLOAD: Duration = Duration::from_secs(15 * 60);
const LEVEL_EVERY: Duration = Duration::from_millis(50);

pub(super) fn samples_for(duration: Duration) -> usize {
    (u128::from(SAMPLE_RATE) * duration.as_millis() / 1_000) as usize
}

/// What a hold is for. The shared machine asks its policy wherever the two differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Policy {
    /// The voice shortcut, held to talk into the bar.
    Bar,
}

impl Policy {
    /// The longest a hold may run. The hold stops itself here, and the microphone is
    /// opened with room for exactly this much.
    pub(super) fn longest_hold(self) -> Duration {
        match self {
            Policy::Bar => HOLD_CAP,
        }
    }

    /// Whether a hold shorter than [`TAP_MAX`] ends empty without asking the model.
    fn taps(self) -> bool {
        match self {
            Policy::Bar => true,
        }
    }

    fn show(self) -> Effect {
        match self {
            Policy::Bar => Effect::ShowBar,
        }
    }

    fn state(self, stage: Stage, model_ready: bool) -> Effect {
        match self {
            Policy::Bar => Effect::Bar(BarEvent::State { stage, model_ready }),
        }
    }

    fn level(self, level: f32) -> Effect {
        match self {
            Policy::Bar => Effect::Bar(BarEvent::Level(level)),
        }
    }

    fn partial(self, text: String) -> Effect {
        match self {
            Policy::Bar => Effect::Bar(BarEvent::Partial(text)),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Policy::Bar => "voice",
        }
    }
}

/// A key the hold answers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    BarDown,
    BarUp,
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
    Speech(Reply),
    /// The model's thread has gone away; nothing will be answered.
    SpeechStopped(String),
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
}

/// What the hold wants done, in order.
#[derive(Debug)]
pub(super) enum Out {
    /// Close the microphone now, on the thread that is asking. With `keep`, what it
    /// recorded comes back as [`Event::Captured`]; without, the audio is dropped.
    CloseMic {
        keep: bool,
    },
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

/// Something for the rest of the app: a window to show, an event for a page.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Effect {
    /// Look at the app for the hold that was just claimed. Answered with [`Event::Began`].
    Begin(Policy),
    ShowBar,
    Bar(BarEvent),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Listening,
    Finishing,
    Idle,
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
    /// Where the audio still to be transcribed starts in the hold's buffer.
    window_start: usize,
    passes_run: u32,
    passes_skipped: u32,
    final_reused: bool,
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
            Event::Speech(Reply::Loaded { generation, result }) => {
                self.on_loaded(generation, result);
            }
            Event::Speech(Reply::Transcript { id, result }) => self.on_transcript(id, result),
            Event::Speech(Reply::Unloaded) => self.say(Effect::Unloaded),
            Event::SpeechStopped(message) => self.on_speech_stopped(message),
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
        let state = self.policy.state(stage, self.model.ready);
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
        }
    }

    fn claim(&mut self, policy: Policy) {
        self.phase = Phase::Claimed;
        self.policy = policy;
        self.early = Early::Nothing;
        self.say(Effect::Begin(policy));
    }

    fn on_began(&mut self, scene: Scene) {
        if self.phase != Phase::Claimed {
            return;
        }
        if scene.recording || !scene.enabled {
            self.phase = Phase::Idle;
            return;
        }
        self.started = self.now;
        if !scene.installed {
            let show = self.policy.show();
            self.say(show);
            self.fail(NOT_INSTALLED.to_string());
            return;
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
        let show = self.policy.show();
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
        self.maybe_partial(mic);
    }

    /// A partial pass runs only when the model is up, nothing else is running, the window
    /// holds at least half a second of trimmed audio, the previous pass started at least
    /// 250 ms ago, and the window has gained speech since.
    fn maybe_partial(&mut self, mic: &impl Mic) {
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
        // Only the open window is copied, and the fingerprint is taken after the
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
        self.gate.observe(&samples);
        self.final_reused = false;
        self.phase = Phase::Finishing;
        self.final_started = self.now;
        self.say_state(Stage::Finishing);
        self.pending = Some(Pending {
            samples,
            gated: None,
        });
        self.pump_final();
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
        let Some((empty, fingerprint, len)) = self.gated() else {
            return;
        };
        if empty {
            // No speech left: the model is not called.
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
    /// fingerprint and its length. Worked out once the microphone has closed.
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
                    if text.trim() != self.last_partial.trim() {
                        self.last_partial = text;
                        let partial = self.policy.partial(self.last_partial.clone());
                        self.say(partial);
                    }
                } else if self.phase == Phase::Finishing {
                    self.pump_final();
                }
            }
        }
    }

    /// Ends the hold with the model's text for the window that was still open.
    fn finish(&mut self, window: &str) {
        let count = self
            .pending
            .as_ref()
            .map(|pending| pending.samples.len())
            .unwrap_or(0);
        let model_samples = self
            .pending
            .as_ref()
            .and_then(|pending| pending.gated.as_ref().map(|gated| gated.input.len()))
            .unwrap_or_else(|| self.gate.model_input_len(count));
        log::info!(
            "{} gate: raw {count} samples, model input {model_samples} samples, {} speech segments, passes run {} skipped {}, final reused {}",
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
        self.end(Ending::Said(window.trim().to_string()));
    }

    fn fail(&mut self, message: String) {
        log::error!("{} hold failed: {message}", self.policy.name());
        self.end(Ending::Failed(message));
    }

    /// The one way a hold ends. The microphone closes if it was still open, a pass still
    /// inside the model is forgotten so its transcript cannot land on a later hold, and
    /// the next press can start a new one.
    fn end(&mut self, ending: Ending) {
        match self.mic {
            MicState::Open => self.out.push(Out::CloseMic { keep: false }),
            // A device still starting is closed when it reports open.
            MicState::Opening { .. } | MicState::Closing | MicState::Closed => {}
        }
        self.mic = MicState::Closed;
        self.pass = None;
        self.pending = None;
        self.phase = Phase::Idle;
        self.last_used = Some(self.now);
        match self.policy {
            Policy::Bar => self.end_bar(ending),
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
}
