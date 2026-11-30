//! Runs a [`Hold`] against a microphone and a speech model.
//!
//! Any thread may feed an event. The hold takes them one at a time, under one lock, and
//! what it asks for is kept in order. A microphone close is applied at once, on the thread
//! whose event asked for it, so the device stops the moment the key comes up. Everything
//! else waits for [`Driver::drain`], which one thread calls: it opens the microphone, sends
//! the model its requests, and hands the rest to the caller.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::hold::{Ask, Effect, Event, Hold, Out};
use super::ports::{Mic, Reply, Speech};

pub(super) struct Driver<M, S> {
    core: Mutex<Core>,
    mic: M,
    speech: S,
}

struct Core {
    hold: Hold,
    /// What the hold has asked for and nobody has applied yet, oldest first.
    queue: VecDeque<Out>,
}

/// Where what follows from an event goes in the queue.
#[derive(Clone, Copy)]
enum Place {
    /// After everything already waiting.
    Back,
    /// Before it: this is the answer to something just applied.
    Front,
}

impl<M: Mic, S: Speech> Driver<M, S> {
    pub(super) fn new(mic: M, speech: S, now: Instant) -> Self {
        Self {
            core: Mutex::new(Core {
                hold: Hold::new(now),
                queue: VecDeque::new(),
            }),
            mic,
            speech,
        }
    }

    /// Hands the hold an event. If the event ends the listening, the microphone is closed
    /// here, on the calling thread, before this returns.
    pub(super) fn feed(&self, event: Event, now: Instant) {
        self.step(event, now, Place::Back);
    }

    /// Lets time pass for the hold. While it listens, this is when it reads the microphone.
    pub(super) fn tick(&self, now: Instant) {
        let mut core = self.lock();
        let out = core.hold.tick(&self.mic, now);
        self.settle(&mut core, out, now, Place::Back);
    }

    /// How long to wait for an event before the next [`Self::tick`], once nothing is left
    /// to drain. Nothing while there is no reason to tick at all.
    pub(super) fn pause(&self) -> Option<Duration> {
        self.lock().hold.pause()
    }

    /// Applies what is waiting, oldest first, on the calling thread. Requests for the
    /// microphone and the model go to them here. Each [`Effect`] goes to `surface`, and an
    /// event it returns is the answer, handled before anything queued behind the question.
    pub(super) fn drain(
        &self,
        clock: impl Fn() -> Instant,
        mut surface: impl FnMut(Effect) -> Option<Event>,
    ) {
        loop {
            let next = self.lock().queue.pop_front();
            let Some(next) = next else {
                return;
            };
            match next {
                Out::Ask(Ask::OpenMic(longest_hold)) => {
                    let opened = match self.mic.open(longest_hold) {
                        Ok(()) => Event::MicOpened,
                        Err(message) => Event::MicFailed(message),
                    };
                    self.step(opened, clock(), Place::Front);
                }
                // A request the model's thread did not take is answered here, like any
                // other answer from the model: after what is already waiting.
                Out::Ask(Ask::Load { generation }) => {
                    if let Err(message) = self.speech.load(generation) {
                        let result = Err(message);
                        let failed = Event::Speech(Reply::Loaded { generation, result });
                        self.step(failed, clock(), Place::Back);
                    }
                }
                Out::Ask(Ask::Transcribe { id, samples }) => {
                    if let Err(message) = self.speech.transcribe(id, samples) {
                        self.step(Event::SpeechStopped(message), clock(), Place::Back);
                    }
                }
                Out::Ask(Ask::Unload) => {
                    if self.speech.unload().is_err() {
                        self.step(Event::Speech(Reply::Unloaded), clock(), Place::Back);
                    }
                }
                Out::Effect(effect) => {
                    if let Some(answer) = surface(effect) {
                        self.step(answer, clock(), Place::Front);
                    }
                }
                Out::Resume => self.step(Event::Resume, clock(), Place::Front),
                // Closes are applied when they are asked for and never wait here.
                Out::CloseMic { .. } => {}
            }
        }
    }

    fn step(&self, event: Event, now: Instant, place: Place) {
        let mut core = self.lock();
        let out = core.hold.handle(event, now);
        self.settle(&mut core, out, now, place);
    }

    /// Closes the microphone where the hold asked for that, and queues the rest. The lock
    /// stays held while the device stops, so nothing else reaches the hold between the
    /// close and the audio it hands back.
    fn settle(&self, core: &mut Core, out: Vec<Out>, now: Instant, place: Place) {
        let mut todo: VecDeque<Out> = out.into();
        let mut waiting = Vec::new();
        while let Some(next) = todo.pop_front() {
            match next {
                Out::CloseMic { keep } => {
                    let samples = self.mic.close();
                    if keep {
                        let captured = Event::Captured(samples.unwrap_or_default());
                        let more = core.hold.handle(captured, now);
                        for out in more.into_iter().rev() {
                            todo.push_front(out);
                        }
                    }
                }
                other => waiting.push(other),
            }
        }
        match place {
            Place::Back => core.queue.extend(waiting),
            Place::Front => {
                for out in waiting.into_iter().rev() {
                    core.queue.push_front(out);
                }
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|err| err.into_inner())
    }
}
