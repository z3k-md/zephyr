//! What a hold needs from outside the process: a microphone and a speech model.
//!
//! The app runs [`super::capture::Microphone`] and [`super::engine::SpeechThread`]. Tests
//! run scripted ones, so a hold can be played without a device or the model files.

use std::time::Duration;

/// What a hold is told when the model's thread has gone away.
pub(super) const SPEECH_STOPPED: &str = "Speech model stopped.";
pub(super) const NOT_INSTALLED: &str = "The speech model isn't installed.";

/// The microphone. At most one capture is open at a time.
pub(super) trait Mic {
    /// Opens the default input and starts recording. The buffer keeps a hold of up to
    /// `longest_hold` whole. Slow: the device can take a while to start.
    fn open(&self, longest_hold: Duration) -> Result<(), String>;

    /// Closes the device on the calling thread and returns what it recorded. Nothing when
    /// it was not open, or another thread closed it first.
    fn close(&self) -> Option<Vec<f32>>;

    /// A device error since the last call, as a message for the user.
    fn take_error(&self) -> Option<String>;

    /// The meter reading, 0 to 1. Nothing while the microphone is closed.
    fn level(&self) -> Option<f32>;

    /// Borrows what has been recorded so far, 16 kHz mono. Empty while the microphone is
    /// closed. Recording waits while `body` runs, so it should be quick.
    fn with_samples<R>(&self, body: impl FnOnce(&[f32]) -> R) -> R;
}

/// The speech model. A request returns at once and its [`Reply`] arrives later. An `Err`
/// is a message for the user: the request was not taken.
pub(super) trait Speech {
    /// Loads the model unless it is already loaded. Answered with [`Reply::Loaded`].
    fn load(&self, generation: u64) -> Result<(), String>;

    /// Transcribes 16 kHz mono audio. Answered with [`Reply::Transcript`].
    fn transcribe(&self, id: u64, samples: Vec<f32>) -> Result<(), String>;

    /// Drops the loaded model. Answered with [`Reply::Unloaded`].
    fn unload(&self) -> Result<(), String>;
}

/// What the speech model answers. `generation` and `id` are the ones the request carried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Reply {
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
