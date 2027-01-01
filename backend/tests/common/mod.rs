//! A scripted engine so queue and HTTP tests need no models or media tools.
#![allow(dead_code)]
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use vtt_backend::{
    models::{
        job::{Job, JobStatus, Word},
        store::JobStore,
    },
    services::{
        engine::{CancelToken, Engine, Progress, TranscribeOptions},
        formatter::Segment,
    },
};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Succeed,
    Fail,
    HangDownloading,
    HangTranscribing,
}

/// The second field is what the video offers as subtitles.
pub struct FakeEngine(pub Mutex<Mode>, pub Mutex<Option<Vec<Segment>>>);

impl FakeEngine {
    pub fn new(mode: Mode) -> Arc<Self> {
        Arc::new(Self(Mutex::new(mode), Mutex::new(None)))
    }
    fn mode(&self) -> Mode {
        *self.0.lock().unwrap()
    }
}

/// Like the real tools: on cancel they stop and report an ordinary error.
fn hang(cancel: &CancelToken) -> String {
    let started = Instant::now();
    while !cancel.is_cancelled() && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(5));
    }
    "process killed".into()
}

impl Engine for FakeEngine {
    fn subtitles(
        &self,
        _url: &str,
        _dir: &Path,
        _language: Option<&str>,
        _cancel: &CancelToken,
    ) -> Result<Option<(Vec<Segment>, String)>, String> {
        Ok(self
            .1
            .lock()
            .unwrap()
            .clone()
            .map(|s| (s, "A video".into())))
    }

    fn fetch(
        &self,
        _url: &str,
        dir: &Path,
        cancel: &CancelToken,
        progress: &Progress,
    ) -> Result<(PathBuf, String), String> {
        if self.mode() == Mode::HangDownloading {
            return Err(hang(cancel));
        }
        progress(29);
        let path = dir.join("source.webm");
        std::fs::write(&path, b"x").unwrap();
        Ok((path, "A video".into()))
    }

    fn extract(
        &self,
        _source: &Path,
        dest: &Path,
        _clip: Option<(f64, f64)>,
        _cancel: &CancelToken,
    ) -> Result<(), String> {
        std::fs::write(dest, b"wav").map_err(|e| e.to_string())
    }

    fn transcribe(
        &self,
        _audio: &Path,
        _options: &TranscribeOptions,
        cancel: &CancelToken,
        progress: Arc<Progress>,
    ) -> Result<Vec<Segment>, String> {
        match self.mode() {
            Mode::Fail => Err("Transkripsi gagal: boom".into()),
            Mode::HangTranscribing => {
                progress(55);
                Err(hang(cancel))
            }
            _ => Ok(vec![Segment {
                start: 1.0,
                end: 2.0,
                text: " Hello world.".into(),
                words: vec![Word {
                    word: " Hello".into(),
                    start: 1.0,
                    end: 1.5,
                    probability: 0.9,
                }],
            }]),
        }
    }
}

pub fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vtt-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn wait_for(store: &JobStore, id: &str, status: JobStatus) -> Job {
    let started = Instant::now();
    loop {
        let job = store.get(id).unwrap().unwrap();
        if job.status == status {
            return job;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "job stayed {:?}, wanted {status:?}",
            job.status
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The worker removes the work folder just after publishing the terminal state.
pub fn wait_removed(path: &Path) {
    let started = Instant::now();
    while path.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "work folder left behind: {path:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
