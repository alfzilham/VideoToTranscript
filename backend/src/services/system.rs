//! The real engine: yt-dlp, ffmpeg and whisper.cpp.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    engine::{CancelToken, Engine, Progress, TranscribeOptions},
    ffmpeg::extract_audio,
    formatter::Segment,
    whisper::Whisper,
    ytdlp::{fetch_audio, fetch_subtitles},
};
use crate::config::Config;

pub struct SystemEngine {
    config: Arc<Config>,
    whisper: Whisper,
}

impl SystemEngine {
    pub fn new(config: Arc<Config>) -> Self {
        Self {
            config,
            whisper: Whisper::default(),
        }
    }
}

impl Engine for SystemEngine {
    fn subtitles(
        &self,
        url: &str,
        dir: &Path,
        language: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Option<(Vec<Segment>, String)>, String> {
        fetch_subtitles(&self.config.ytdlp, url, dir, language, cancel)
    }

    fn fetch(
        &self,
        url: &str,
        dir: &Path,
        cancel: &CancelToken,
        progress: &Progress,
    ) -> Result<(PathBuf, String), String> {
        fetch_audio(
            &self.config.ytdlp,
            url,
            dir,
            self.config.max_upload_bytes,
            cancel,
            progress,
        )
    }

    fn extract(
        &self,
        source: &Path,
        dest: &Path,
        clip: Option<(f64, f64)>,
        cancel: &CancelToken,
    ) -> Result<(), String> {
        extract_audio(&self.config.ffmpeg, source, dest, clip, cancel)
    }

    fn transcribe(
        &self,
        audio: &Path,
        options: &TranscribeOptions,
        cancel: &CancelToken,
        progress: Arc<Progress>,
    ) -> Result<Vec<Segment>, String> {
        let model = self
            .config
            .models_dir
            .join(format!("ggml-{}.bin", options.model));
        self.whisper
            .transcribe(&model, audio, options, cancel, progress)
    }
}
