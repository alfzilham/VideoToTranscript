//! What the queue needs from the media tools and the speech model.
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use super::formatter::Segment;

#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Receives the overall job progress, 0..=100.
pub type Progress = dyn Fn(u8) + Send + Sync;

pub struct TranscribeOptions {
    pub model: String,
    pub language: Option<String>,
}

/// Errors are user-facing messages.
pub trait Engine: Send + Sync {
    /// Download the audio of `url` into `dir`; returns the file and the media title.
    fn fetch(
        &self,
        url: &str,
        dir: &Path,
        cancel: &CancelToken,
        progress: &Progress,
    ) -> Result<(PathBuf, String), String>;
    /// Write 16 kHz mono PCM WAV, optionally only `clip` (start, end) seconds.
    fn extract(
        &self,
        source: &Path,
        dest: &Path,
        clip: Option<(f64, f64)>,
        cancel: &CancelToken,
    ) -> Result<(), String>;
    fn transcribe(
        &self,
        audio: &Path,
        options: &TranscribeOptions,
        cancel: &CancelToken,
        progress: Arc<Progress>,
    ) -> Result<Vec<Segment>, String>;
}
