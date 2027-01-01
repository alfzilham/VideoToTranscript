//! Job data shared by the store, the queue and the views.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::services::formatter::Segment;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    #[default]
    Queued,
    /// Fetching a missing model or program.
    Preparing,
    Downloading,
    Extracting,
    Transcribing,
    Cancelling,
    Done,
    Error,
    Cancelled,
    Interrupted,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Preparing => "preparing",
            Self::Downloading => "downloading",
            Self::Extracting => "extracting",
            Self::Transcribing => "transcribing",
            Self::Cancelling => "cancelling",
            Self::Done => "done",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "queued" => Self::Queued,
            "preparing" => Self::Preparing,
            "downloading" => Self::Downloading,
            "extracting" => Self::Extracting,
            "transcribing" => Self::Transcribing,
            "cancelling" => Self::Cancelling,
            "done" => Self::Done,
            "cancelled" => Self::Cancelled,
            "interrupted" => Self::Interrupted,
            _ => Self::Error,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Error | Self::Cancelled | Self::Interrupted
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub word: String,
    pub start: f64,
    pub end: f64,
    pub probability: f64,
}

/// Everything the worker needs to run one job; persisted so queued jobs survive a restart.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Payload {
    pub workdir: PathBuf,
    pub source: Option<PathBuf>,
    pub url: Option<String>,
    pub model: String,
    pub title: String,
    pub language: Option<String>,
    pub word_timestamps: bool,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
    /// Skip silence before recognition.
    pub vad: bool,
    /// Use the video's own subtitles when it has them.
    pub subtitles: bool,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub id: String,
    pub status: JobStatus,
    pub stage: String,
    pub progress: u8,
    pub error_message: Option<String>,
    pub transcript: Option<String>,
    pub words: Option<Vec<Word>>,
    pub filename_suggestion: Option<String>,
    /// Timed text for subtitle export.
    pub segments: Option<Vec<Segment>>,
    pub created_at: f64,
    pub updated_at: f64,
    /// 0 for the running job, 1.. while waiting, none once finished.
    pub queue_position: Option<i64>,
}
