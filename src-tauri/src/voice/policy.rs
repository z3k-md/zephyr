//! What a hold is for: talking into the bar, or dictating into the app in front.
//!
//! The two share one machine ([`super::hold::Hold`]). This is where they differ in a fact:
//! how long a hold may run, whether a tap counts, which window shows the words and which
//! page hears about them.

use std::time::Duration;

use super::hold::{BarEvent, Effect, PillEvent, Stage};
use super::target::Target;

/// The longest a bar hold runs before it stops itself.
const BAR_CAP: Duration = Duration::from_secs(30);
/// The longest a dictation runs before it stops itself.
const DICTATE_CAP: Duration = Duration::from_secs(10 * 60);
/// A tapped dictation finishes after this long with no speech.
const LATCHED_SILENCE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Policy {
    /// The voice shortcut, held to talk into the bar.
    Bar,
    /// The dictate shortcut, held or tapped to type into the app in front.
    Dictate,
}

impl Policy {
    /// The longest a hold may run. The hold stops itself here, and the microphone is
    /// opened with room for exactly this much, so the two cannot disagree.
    pub(super) fn longest_hold(self) -> Duration {
        match self {
            Policy::Bar => BAR_CAP,
            Policy::Dictate => DICTATE_CAP,
        }
    }

    /// Whether a hold too short to hold a word ends empty without asking the model.
    pub(super) fn taps(self) -> bool {
        match self {
            Policy::Bar => true,
            Policy::Dictate => false,
        }
    }

    /// Whether a long hold is transcribed a window at a time, each window's text kept
    /// once its pause comes, so no pass grows with the hold.
    pub(super) fn commits(self) -> bool {
        match self {
            Policy::Bar => false,
            Policy::Dictate => true,
        }
    }

    /// How long a hold left listening with the key up goes on without speech.
    pub(super) fn latched_silence(self) -> Duration {
        LATCHED_SILENCE
    }

    /// The window that shows the words. The pill goes to the screen `target` is on.
    pub(super) fn show(self, target: Target) -> Effect {
        match self {
            Policy::Bar => Effect::ShowBar,
            Policy::Dictate => Effect::ShowPill(target),
        }
    }

    pub(super) fn state(self, stage: Stage, latched: bool, model_ready: bool) -> Effect {
        match self {
            Policy::Bar => Effect::Bar(BarEvent::State { stage, model_ready }),
            Policy::Dictate => Effect::Pill(PillEvent::State {
                stage,
                latched,
                model_ready,
            }),
        }
    }

    pub(super) fn level(self, level: f32) -> Effect {
        match self {
            Policy::Bar => Effect::Bar(BarEvent::Level(level)),
            Policy::Dictate => Effect::Pill(PillEvent::Level(level)),
        }
    }

    pub(super) fn partial(self, text: String) -> Effect {
        match self {
            Policy::Bar => Effect::Bar(BarEvent::Partial(text)),
            Policy::Dictate => Effect::Pill(PillEvent::Partial(text)),
        }
    }

    /// The word log lines start with.
    pub(super) fn name(self) -> &'static str {
        match self {
            Policy::Bar => "voice",
            Policy::Dictate => "dictate",
        }
    }
}
