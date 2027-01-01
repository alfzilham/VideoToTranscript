//! The real engine: yt-dlp, ffmpeg and whisper.cpp.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    components::Components,
    engine::{CancelToken, Engine, Progress, TranscribeOptions},
    ffmpeg::extract_audio,
    formatter::Segment,
    settings::Settings,
    whisper::Whisper,
    ytdlp::{fetch_audio, fetch_subtitles},
};
use crate::config::Config;

pub struct SystemEngine {
    config: Arc<Config>,
    components: Arc<Components>,
    settings: Arc<Settings>,
    whisper: Whisper,
}

impl SystemEngine {
    pub fn new(config: Arc<Config>, components: Arc<Components>, settings: Arc<Settings>) -> Self {
        Self {
            config,
            components,
            settings,
            whisper: Whisper::default(),
        }
    }

    fn model_keys(model: &str, vad: bool) -> Vec<String> {
        let mut keys = vec![format!("model-{model}")];
        if vad {
            keys.push("model-vad".into());
        }
        keys
    }

    /// A missing program is fetched before the tool that needs it runs.
    fn need(&self, keys: &[&str], cancel: &CancelToken) -> Result<(), String> {
        keys.iter()
            .try_for_each(|key| self.components.ensure(key, cancel, &mut |_| {}))
    }
}

impl Engine for SystemEngine {
    fn needs_download(&self, model: &str, vad: bool) -> bool {
        Self::model_keys(model, vad)
            .iter()
            .any(|key| !self.components.present(key))
    }

    fn prepare(
        &self,
        model: &str,
        vad: bool,
        cancel: &CancelToken,
        progress: &Progress,
    ) -> Result<(), String> {
        Self::model_keys(model, vad)
            .iter()
            .try_for_each(|key| self.components.ensure(key, cancel, &mut |p| progress(p)))
    }

    fn subtitles(
        &self,
        url: &str,
        dir: &Path,
        language: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Option<(Vec<Segment>, String)>, String> {
        self.need(&["yt-dlp", "deno"], cancel)?;
        fetch_subtitles(&self.config.ytdlp, url, dir, language, cancel)
    }

    fn fetch(
        &self,
        url: &str,
        dir: &Path,
        cancel: &CancelToken,
        progress: &Progress,
    ) -> Result<(PathBuf, String), String> {
        self.need(&["yt-dlp", "deno", "ffmpeg"], cancel)?;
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
        self.need(&["ffmpeg"], cancel)?;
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
        self.whisper.transcribe(
            &model,
            audio,
            options,
            self.settings.gpu(),
            cancel,
            progress,
        )
    }
}
