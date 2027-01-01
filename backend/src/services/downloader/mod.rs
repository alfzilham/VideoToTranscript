//! The video downloader: one adapter per kind of source, and the download queue.
pub mod auth;
pub mod direct;
pub mod drive;
pub mod jobs;
pub mod manifest;
pub mod naming;
pub mod net;
pub mod storage;
pub mod system;
pub mod twitch;
pub mod validator;
pub mod youtube;

use std::{collections::HashMap, path::Path};

use serde::Serialize;

use super::engine::CancelToken;

#[derive(Clone, Debug, Default, Serialize)]
pub struct FormatInfo {
    pub format_id: String,
    pub label: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub video_bitrate_bps: Option<u64>,
    pub manifest_bandwidth_bps: Option<u64>,
    pub audio_codec: Option<String>,
    pub container: Option<String>,
    pub estimated_size_bytes: Option<u64>,
    pub native_original: bool,
}

/// What an adapter needs to fetch the chosen format.
#[derive(Clone, Debug)]
pub enum Plan {
    Direct,
    Manifest(HashMap<String, manifest::StreamChoice>),
    /// format_id -> yt-dlp `-f` selector.
    YouTube(HashMap<String, String>),
    Drive {
        file_id: String,
    },
    /// format_id -> the direct source of that rendition.
    Twitch(HashMap<String, direct::Rendition>),
}

/// A source that was inspected and can be downloaded.
#[derive(Clone, Debug)]
pub struct Source {
    pub platform: &'static str,
    pub url: String,
    pub title: Option<String>,
    pub duration_seconds: Option<f64>,
    pub thumbnail_url: Option<String>,
    pub formats: Vec<FormatInfo>,
    pub message: Option<String>,
    pub filename: String,
    pub size_bytes: Option<u64>,
    pub plan: Plan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadError {
    /// The API error code, for example `INVALID_URL` or `FILE_TOO_LARGE`.
    pub code: &'static str,
    pub message: String,
}

impl DownloadError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new("DOWNLOAD_FAILED", message)
    }
    pub fn cancelled() -> Self {
        Self::new("CANCELLED", "Unduhan dibatalkan.")
    }
    pub fn too_large() -> Self {
        Self::new(
            "FILE_TOO_LARGE",
            "File melebihi batas ukuran unduhan yang dikonfigurasi.",
        )
    }
    pub fn disk_full() -> Self {
        Self::new(
            "INSUFFICIENT_DISK_SPACE",
            "Ruang disk tidak cukup untuk menyimpan file dan memvalidasinya.",
        )
    }
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Where an adapter reports what it is doing. `progress` fails when the download must stop.
pub trait Report {
    fn progress(&mut self, downloaded: u64, total: Option<u64>) -> Result<(), DownloadError>;
    fn stage(&mut self, stage: &'static str);
    fn stage_progress(&mut self, percent: u8);
}

pub trait Downloader: Send + Sync {
    fn inspect(&self, url: &str) -> Result<Source, DownloadError>;
    /// Write the chosen format of `source` to `destination`.
    fn download(
        &self,
        source: &Source,
        format_id: &str,
        destination: &Path,
        report: &mut dyn Report,
        cancel: &CancelToken,
    ) -> Result<(), DownloadError>;
}
