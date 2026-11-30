//! Whole holds, played against a scripted microphone, model and clock.
//!
//! The scripted microphone records what a test says into it, one 50 ms step at a time.
//! Each word is a steady tone at its own level, and the scripted model reads the words
//! back out of whatever audio it is handed, so the text a hold ends with says exactly
//! which audio reached the model, and how often.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::capture::buffer_limit;
use super::driver::Driver;
use super::hold::{BarEvent, Effect, Event, Key, SAMPLE_RATE, Scene, Stage, samples_for};
use super::ports::{Mic, NOT_INSTALLED, Reply, SPEECH_STOPPED, Speech};

const STEP: Duration = Duration::from_millis(50);
/// The level of the first word. Each later word is one notch louder.
const FIRST_WORD: f32 = 0.05;
const NOTCH: f32 = 0.01;

#[derive(Default)]
struct MicScript {
    /// What the open microphone has recorded. Nothing while it is closed.
    recording: Option<Vec<f32>>,
    limit: usize,
    /// The next open fails with this.
    refuses: Option<String>,
    error: Option<String>,
    opened_for: Vec<Duration>,
    /// Runs while the device is starting, for what lands in the meantime.
    while_opening: Option<Box<dyn FnOnce()>>,
}

#[derive(Clone, Default)]
struct ScriptedMic(Rc<RefCell<MicScript>>);

impl ScriptedMic {
    /// Records like the real callback: only while open, and never past the buffer's limit.
    fn record(&self, samples: &[f32]) {
        let mut script = self.0.borrow_mut();
        let limit = script.limit;
        if let Some(recording) = script.recording.as_mut() {
            let room = limit.saturating_sub(recording.len());
            recording.extend(samples.iter().copied().take(room));
        }
    }

    fn is_open(&self) -> bool {
        self.0.borrow().recording.is_some()
    }

    fn opened_for(&self) -> Vec<Duration> {
        self.0.borrow().opened_for.clone()
    }
}

impl Mic for ScriptedMic {
    fn open(&self, longest_hold: Duration) -> Result<(), String> {
        let meanwhile = self.0.borrow_mut().while_opening.take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        let mut script = self.0.borrow_mut();
        script.opened_for.push(longest_hold);
        if let Some(message) = script.refuses.take() {
            return Err(message);
        }
        script.limit = buffer_limit(longest_hold);
        script.recording = Some(Vec::new());
        Ok(())
    }

    fn close(&self) -> Option<Vec<f32>> {
        self.0.borrow_mut().recording.take()
    }

    fn take_error(&self) -> Option<String> {
        self.0.borrow_mut().error.take()
    }

    fn level(&self) -> Option<f32> {
        self.0.borrow().recording.as_ref().map(|_| 0.5)
    }

    fn with_samples<R>(&self, body: impl FnOnce(&[f32]) -> R) -> R {
        match self.0.borrow().recording.as_ref() {
            Some(recording) => body(recording),
            None => body(&[]),
        }
    }
}

enum Asked {
    Load(u64),
    Transcribe { id: u64, samples: Vec<f32> },
    Unload,
}

#[derive(Default)]
struct SpeechScript {
    asked: VecDeque<Asked>,
    /// The model's thread is gone: every request is refused.
    stopped: bool,
    transcribes: usize,
}

#[derive(Clone, Default)]
struct ScriptedSpeech(Rc<RefCell<SpeechScript>>);

impl ScriptedSpeech {
    fn ask(&self, asked: Asked) -> Result<(), String> {
        let mut script = self.0.borrow_mut();
        if script.stopped {
            return Err(SPEECH_STOPPED.to_string());
        }
        if matches!(asked, Asked::Transcribe { .. }) {
            script.transcribes += 1;
        }
        script.asked.push_back(asked);
        Ok(())
    }

    /// How many buffers the model has been handed.
    fn transcribes(&self) -> usize {
        self.0.borrow().transcribes
    }
}

impl Speech for ScriptedSpeech {
    fn load(&self, generation: u64) -> Result<(), String> {
        self.ask(Asked::Load(generation))
    }

    fn transcribe(&self, id: u64, samples: Vec<f32>) -> Result<(), String> {
        self.ask(Asked::Transcribe { id, samples })
    }

    fn unload(&self) -> Result<(), String> {
        self.ask(Asked::Unload)
    }
}

struct Rig {
    driver: Rc<Driver<ScriptedMic, ScriptedSpeech>>,
    mic: ScriptedMic,
    speech: ScriptedSpeech,
    clock: Rc<Cell<Instant>>,
    /// What the app looks like to a hold that begins.
    scene: Scene,
    /// The model answers as soon as it is asked. Off, a test answers with [`Rig::answer`].
    model_answers: bool,
    load_fails: Option<String>,
    /// The words said so far. A word's place here sets its level.
    words: Vec<&'static str>,
    seen: Vec<Effect>,
    levels: usize,
}

impl Rig {
    fn new() -> Self {
        let mic = ScriptedMic::default();
        let speech = ScriptedSpeech::default();
        let clock = Rc::new(Cell::new(Instant::now()));
        let driver = Rc::new(Driver::new(mic.clone(), speech.clone(), clock.get()));
        Self {
            driver,
            mic,
            speech,
            clock,
            scene: Scene {
                recording: false,
                enabled: true,
                installed: true,
            },
            model_answers: true,
            load_fails: None,
            words: Vec::new(),
            seen: Vec::new(),
            levels: 0,
        }
    }

    fn now(&self) -> Instant {
        self.clock.get()
    }

    /// Feeds an event and nothing more: what it asked for is still waiting.
    fn feed(&self, event: Event) {
        self.driver.feed(event, self.now());
    }

    fn key(&mut self, key: Key) {
        self.feed(Event::Key(key));
        self.settle();
    }

    fn send(&mut self, event: Event) {
        self.feed(event);
        self.settle();
    }

    /// Does everything the hold is waiting on, as the app's voice thread would.
    fn settle(&mut self) {
        loop {
            let clock = Rc::clone(&self.clock);
            let scene = self.scene;
            let seen = &mut self.seen;
            let levels = &mut self.levels;
            self.driver.drain(
                || clock.get(),
                |effect| match effect {
                    Effect::Begin(_) => Some(Event::Began(scene)),
                    Effect::Bar(BarEvent::Level(_)) => {
                        *levels += 1;
                        None
                    }
                    other => {
                        seen.push(other);
                        None
                    }
                },
            );
            if !self.model_answers || !self.answer() {
                return;
            }
        }
    }

    /// The model answers everything it has been asked, oldest first. False when it had
    /// nothing to answer.
    fn answer(&mut self) -> bool {
        let asked: Vec<Asked> = self.speech.0.borrow_mut().asked.drain(..).collect();
        let any = !asked.is_empty();
        for asked in asked {
            let reply = match asked {
                Asked::Load(generation) => Reply::Loaded {
                    generation,
                    result: self.load_fails.clone().map_or(Ok(()), Err),
                },
                Asked::Transcribe { id, samples } => Reply::Transcript {
                    id,
                    result: Ok(self.read(&samples)),
                },
                Asked::Unload => Reply::Unloaded,
            };
            self.feed(Event::Speech(reply));
        }
        any
    }

    /// The model's answers, then everything that follows from them.
    fn answer_and_settle(&mut self) {
        self.answer();
        self.settle();
    }

    /// The words in `samples`, in order: one for each stretch of one word's tone.
    fn read(&self, samples: &[f32]) -> String {
        let mut text: Vec<&str> = Vec::new();
        let mut last = None;
        for sample in samples {
            let word = (*sample >= FIRST_WORD / 2.0)
                .then(|| ((*sample - FIRST_WORD) / NOTCH).round() as usize);
            if word != last
                && let Some(word) = word
            {
                text.push(self.words[word]);
            }
            last = word;
        }
        text.join(" ")
    }

    /// Time passes in 50 ms steps. An open microphone records `level` the whole while.
    fn hear(&mut self, level: f32, duration: Duration) {
        let step = vec![level; samples_for(STEP)];
        for _ in 0..duration.as_millis() / STEP.as_millis() {
            self.mic.record(&step);
            self.clock.set(self.now() + STEP);
            self.driver.tick(self.now());
            self.settle();
        }
    }

    fn say(&mut self, word: &'static str, duration: Duration) {
        let place = match self.words.iter().position(|known| *known == word) {
            Some(place) => place,
            None => {
                self.words.push(word);
                self.words.len() - 1
            }
        };
        self.hear(FIRST_WORD + NOTCH * place as f32, duration);
    }

    /// Time passes with nothing said.
    fn quiet(&mut self, duration: Duration) {
        self.hear(0.0, duration);
    }

    /// What the app was told to do since the last call, meter readings left out.
    fn take(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.seen)
    }

    /// Runs `event` while the microphone is starting, as a key on another thread would.
    fn while_opening(&mut self, event: Event) {
        let driver = Rc::clone(&self.driver);
        let clock = Rc::clone(&self.clock);
        self.mic.0.borrow_mut().while_opening =
            Some(Box::new(move || driver.feed(event, clock.get())));
    }

    /// A hold that has started, with the model loaded and the microphone open.
    fn holding() -> Self {
        let mut rig = Self::new();
        rig.key(Key::BarDown);
        rig.take();
        rig
    }
}

fn secs(seconds: f32) -> Duration {
    Duration::from_millis((seconds * 1000.0) as u64)
}

fn state(stage: Stage, model_ready: bool) -> Effect {
    Effect::Bar(BarEvent::State { stage, model_ready })
}

fn partial(text: &str) -> Effect {
    Effect::Bar(BarEvent::Partial(text.to_string()))
}

fn said(text: &str) -> Effect {
    Effect::Bar(BarEvent::Final {
        text: text.to_string(),
        cancelled: false,
    })
}

fn dropped() -> Effect {
    Effect::Bar(BarEvent::Final {
        text: String::new(),
        cancelled: true,
    })
}

fn error(message: &str) -> Effect {
    Effect::Bar(BarEvent::Error(message.to_string()))
}

#[test]
fn a_held_sentence_shows_as_it_is_said_and_lands_in_the_bar_on_release() {
    let mut rig = Rig::new();
    rig.key(Key::BarDown);
    // The bar is up and the microphone open before the model has loaded.
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Listening, false),
            state(Stage::Listening, true),
        ]
    );
    assert!(rig.mic.is_open());
    assert_eq!(rig.mic.opened_for(), [Duration::from_secs(30)]);

    rig.say("open", secs(1.0));
    rig.say("mail", secs(1.0));
    // Told once per change, however many passes ran.
    assert_eq!(rig.take(), [partial("open"), partial("open mail")]);
    assert!(rig.levels > 30);

    rig.key(Key::BarUp);
    assert!(!rig.mic.is_open());
    assert_eq!(
        rig.take(),
        [
            state(Stage::Finishing, true),
            said("open mail"),
            state(Stage::Idle, true),
        ]
    );
}

#[test]
fn the_microphone_closes_on_the_key_up_itself() {
    let mut rig = Rig::holding();
    rig.say("notes", secs(1.0));
    // Nothing has been drained: the close did not wait for the voice thread.
    rig.feed(Event::Key(Key::BarUp));
    assert!(!rig.mic.is_open());
    rig.settle();
    assert_eq!(rig.take().last(), Some(&state(Stage::Idle, true)));
}

#[test]
fn a_tap_ends_empty_without_the_model() {
    let mut rig = Rig::holding();
    rig.say("oops", secs(0.25));
    rig.key(Key::BarUp);
    assert_eq!(
        rig.take(),
        [
            state(Stage::Finishing, true),
            said(""),
            state(Stage::Idle, true)
        ]
    );
    assert_eq!(rig.speech.transcribes(), 0);
}

#[test]
fn a_hold_with_no_speech_ends_empty_without_the_model() {
    let mut rig = Rig::holding();
    rig.quiet(secs(2.0));
    rig.key(Key::BarUp);
    assert_eq!(
        rig.take(),
        [
            state(Stage::Finishing, true),
            said(""),
            state(Stage::Idle, true)
        ]
    );
    assert_eq!(rig.speech.transcribes(), 0);
}

#[test]
fn a_release_while_the_microphone_is_starting_closes_it_once_it_is_up() {
    let mut rig = Rig::new();
    rig.while_opening(Event::Key(Key::BarUp));
    rig.key(Key::BarDown);
    assert!(!rig.mic.is_open());
    assert_eq!(rig.mic.opened_for().len(), 1);
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Listening, false),
            state(Stage::Finishing, false),
            said(""),
            state(Stage::Idle, false),
        ]
    );
}

#[test]
fn a_release_before_the_hold_begins_never_opens_the_microphone() {
    let mut rig = Rig::new();
    rig.feed(Event::Key(Key::BarDown));
    rig.feed(Event::Key(Key::BarUp));
    rig.settle();
    assert!(rig.mic.opened_for().is_empty());
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Finishing, false),
            said(""),
            state(Stage::Idle, false),
        ]
    );
}

#[test]
fn trailing_silence_costs_no_final_pass() {
    let mut rig = Rig::holding();
    rig.say("notes", secs(1.0));
    // The pause closes the segment, and the pass that follows sees what the final would.
    rig.quiet(secs(1.0));
    let passes = rig.speech.transcribes();
    rig.take();

    rig.key(Key::BarUp);
    assert_eq!(rig.speech.transcribes(), passes);
    assert_eq!(
        rig.take(),
        [
            state(Stage::Finishing, true),
            said("notes"),
            state(Stage::Idle, true)
        ]
    );
}

#[test]
fn a_partial_still_inside_the_model_becomes_the_final_when_it_is_the_same_audio() {
    let mut rig = Rig::holding();
    rig.say("notes", secs(1.0));
    rig.quiet(secs(0.3));
    // The pause closes the segment next, and the pass that follows is left unanswered.
    rig.model_answers = false;
    rig.quiet(secs(0.7));
    let passes = rig.speech.transcribes();
    rig.take();

    rig.key(Key::BarUp);
    assert_eq!(rig.take(), [state(Stage::Finishing, true)]);
    rig.answer_and_settle();
    assert_eq!(rig.speech.transcribes(), passes);
    assert_eq!(rig.take(), [said("notes"), state(Stage::Idle, true)]);
}

#[test]
fn a_final_waits_for_a_partial_of_older_audio_then_runs_its_own_pass() {
    let mut rig = Rig::holding();
    rig.say("open", secs(1.0));
    rig.model_answers = false;
    rig.say("mail", secs(1.0));
    let passes = rig.speech.transcribes();
    rig.take();

    rig.key(Key::BarUp);
    assert_eq!(rig.take(), [state(Stage::Finishing, true)]);
    assert_eq!(rig.speech.transcribes(), passes);
    // The partial lands, and only then is the whole hold handed over.
    rig.answer_and_settle();
    assert_eq!(rig.take(), []);
    assert_eq!(rig.speech.transcribes(), passes + 1);
    rig.answer_and_settle();
    assert_eq!(rig.take(), [said("open mail"), state(Stage::Idle, true)]);
}

#[test]
fn esc_drops_the_hold_and_closes_the_microphone_at_once() {
    let mut rig = Rig::holding();
    rig.say("never", secs(1.0));
    rig.take();
    rig.feed(Event::Cancel);
    assert!(!rig.mic.is_open());
    rig.settle();
    assert_eq!(
        rig.take(),
        [
            state(Stage::Finishing, true),
            dropped(),
            state(Stage::Idle, true)
        ]
    );
}

#[test]
fn esc_while_finishing_drops_the_words_and_a_late_transcript_changes_nothing() {
    let mut rig = Rig::holding();
    rig.model_answers = false;
    rig.say("never", secs(1.0));
    rig.key(Key::BarUp);
    rig.take();

    rig.send(Event::Cancel);
    assert_eq!(
        rig.take(),
        [
            state(Stage::Finishing, true),
            dropped(),
            state(Stage::Idle, true)
        ]
    );
    rig.answer_and_settle();
    assert_eq!(rig.take(), []);
}

#[test]
fn a_transcript_from_an_earlier_hold_is_not_taken_for_this_one() {
    let mut rig = Rig::holding();
    rig.model_answers = false;
    rig.say("stale", secs(1.0));
    rig.key(Key::BarUp);
    rig.send(Event::Cancel);
    rig.take();

    // The next hold finishes while the old pass is still inside the model.
    rig.key(Key::BarDown);
    rig.say("fresh", secs(1.0));
    rig.key(Key::BarUp);
    rig.take();
    rig.answer_and_settle();
    rig.answer_and_settle();
    assert_eq!(rig.take(), [said("fresh"), state(Stage::Idle, true)]);
}

#[test]
fn a_cancel_while_the_microphone_is_starting_ends_the_hold_empty() {
    let mut rig = Rig::new();
    rig.while_opening(Event::Cancel);
    rig.key(Key::BarDown);
    assert!(!rig.mic.is_open());
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Listening, false),
            state(Stage::Finishing, false),
            said(""),
            state(Stage::Idle, false),
        ]
    );
}

#[test]
fn a_cancel_before_the_hold_begins_shows_the_bar_and_drops_it() {
    let mut rig = Rig::new();
    rig.feed(Event::Key(Key::BarDown));
    rig.feed(Event::Cancel);
    rig.settle();
    assert!(rig.mic.opened_for().is_empty());
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Finishing, false),
            dropped(),
            state(Stage::Idle, false),
        ]
    );
}

#[test]
fn a_hold_stops_itself_at_thirty_seconds_and_keeps_what_was_said() {
    let mut rig = Rig::holding();
    rig.say("long", secs(29.9));
    assert!(rig.mic.is_open());
    rig.take();

    rig.say("long", secs(0.2));
    assert!(!rig.mic.is_open());
    assert_eq!(
        rig.take(),
        [
            state(Stage::Finishing, true),
            said("long"),
            state(Stage::Idle, true)
        ]
    );
    // The key coming up afterwards has nothing left to end.
    rig.key(Key::BarUp);
    assert_eq!(rig.take(), []);
}

#[test]
fn a_second_press_during_a_hold_is_ignored() {
    let mut rig = Rig::holding();
    rig.say("once", secs(1.0));
    rig.take();
    rig.key(Key::BarDown);
    assert_eq!(rig.take(), []);
    assert_eq!(rig.mic.opened_for().len(), 1);
    rig.key(Key::BarUp);
    assert_eq!(rig.take()[1], said("once"));
}

#[test]
fn a_press_while_a_shortcut_is_being_recorded_or_voice_is_off_does_nothing() {
    let mut rig = Rig::new();
    rig.scene.recording = true;
    rig.key(Key::BarDown);
    rig.scene.recording = false;
    rig.scene.enabled = false;
    rig.key(Key::BarDown);
    assert_eq!(rig.take(), []);
    assert!(rig.mic.opened_for().is_empty());

    // Neither press is left holding the microphone's turn.
    rig.scene.enabled = true;
    rig.key(Key::BarDown);
    assert!(rig.mic.is_open());
}

#[test]
fn a_missing_model_is_said_in_the_bar() {
    let mut rig = Rig::new();
    rig.scene.installed = false;
    rig.key(Key::BarDown);
    assert!(rig.mic.opened_for().is_empty());
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            error(NOT_INSTALLED),
            dropped(),
            state(Stage::Idle, false),
        ]
    );
}

#[test]
fn a_microphone_that_will_not_open_fails_the_hold() {
    let mut rig = Rig::new();
    rig.mic.0.borrow_mut().refuses = Some("No microphone was found.".to_string());
    rig.key(Key::BarDown);
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Listening, false),
            error("No microphone was found."),
            dropped(),
            state(Stage::Idle, false),
            // The model went on loading, and nothing is listening by the time it is up.
        ]
    );
}

#[test]
fn a_device_error_during_a_hold_fails_it_and_closes_the_microphone() {
    let mut rig = Rig::holding();
    rig.say("lost", secs(1.0));
    rig.take();
    rig.mic.0.borrow_mut().error = Some("unplugged".to_string());
    rig.quiet(secs(0.05));
    assert!(!rig.mic.is_open());
    assert_eq!(
        rig.take(),
        [error("unplugged"), dropped(), state(Stage::Idle, true)]
    );
}

#[test]
fn a_model_that_fails_to_load_fails_the_hold() {
    let mut rig = Rig::new();
    rig.load_fails = Some("Couldn't load the speech runtime".to_string());
    rig.key(Key::BarDown);
    assert!(!rig.mic.is_open());
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Listening, false),
            error("Couldn't load the speech runtime"),
            dropped(),
            state(Stage::Idle, false),
        ]
    );
}

#[test]
fn a_model_whose_thread_is_gone_fails_the_hold() {
    let mut rig = Rig::new();
    rig.speech.0.borrow_mut().stopped = true;
    rig.key(Key::BarDown);
    assert!(!rig.mic.is_open());
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Listening, false),
            error(SPEECH_STOPPED),
            dropped(),
            state(Stage::Idle, false),
        ]
    );
}

#[test]
fn the_model_is_dropped_after_fifteen_idle_minutes_and_loads_again_on_the_next_hold() {
    let mut rig = Rig::new();
    // No hold and no model: nothing to wake up for.
    assert_eq!(rig.driver.pause(), None);
    rig.key(Key::BarDown);
    assert_eq!(rig.driver.pause(), Some(STEP));
    rig.say("notes", secs(1.0));
    rig.key(Key::BarUp);
    rig.take();
    assert_eq!(rig.driver.pause(), Some(Duration::from_secs(30)));

    rig.quiet(secs(14.0 * 60.0));
    assert_eq!(rig.take(), []);
    rig.quiet(secs(61.0));
    assert_eq!(rig.take(), [Effect::Unloaded]);
    assert_eq!(rig.driver.pause(), None);

    rig.key(Key::BarDown);
    assert_eq!(
        rig.take(),
        [
            Effect::ShowBar,
            state(Stage::Listening, false),
            state(Stage::Listening, true),
        ]
    );
}

#[test]
fn unloading_the_model_drops_a_hold_in_progress() {
    let mut rig = Rig::holding();
    rig.say("gone", secs(1.0));
    rig.take();
    rig.feed(Event::Unload);
    assert!(!rig.mic.is_open());
    rig.settle();
    assert_eq!(
        rig.take(),
        [
            state(Stage::Finishing, true),
            dropped(),
            state(Stage::Idle, true),
            Effect::Unloaded,
        ]
    );
    assert_eq!(rig.driver.pause(), None);
}

#[test]
fn the_scripted_model_reads_back_the_words_it_is_handed() {
    let mut rig = Rig::new();
    rig.words = vec!["one", "two"];
    let mut audio = vec![0.0; 100];
    audio.extend(vec![FIRST_WORD; 100]);
    audio.extend(vec![0.0; 100]);
    audio.extend(vec![FIRST_WORD + NOTCH; 100]);
    audio.extend(vec![FIRST_WORD; 100]);
    assert_eq!(rig.read(&audio), "one two one");
    assert_eq!(samples_for(STEP), SAMPLE_RATE as usize / 20);
}
