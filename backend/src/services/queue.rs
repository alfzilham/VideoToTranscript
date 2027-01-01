//! One worker thread that runs queued jobs in order.
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};

use super::{
    engine::{CancelToken, Engine, Progress, TranscribeOptions},
    formatter::{format_segments, safe_filename, Segment},
};
use crate::models::{
    job::{JobStatus, Payload},
    store::{remove_workdir, JobStore, Outcome, Result},
};

#[derive(Debug, PartialEq, Eq)]
pub enum CancelResult {
    Cancelled,
    Cancelling,
    Finished,
    Unknown,
}

struct Inner {
    store: Arc<JobStore>,
    engine: Arc<dyn Engine>,
    /// The running job. Claiming, cancelling and finishing all happen under this lock.
    current: Mutex<Option<(String, CancelToken)>>,
    wake: Condvar,
}

impl Inner {
    fn current(&self) -> MutexGuard<'_, Option<(String, CancelToken)>> {
        self.current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[derive(Clone)]
pub struct Queue(Arc<Inner>);

impl Queue {
    pub fn start(store: Arc<JobStore>, engine: Arc<dyn Engine>) -> Self {
        let inner = Arc::new(Inner {
            store,
            engine,
            current: Mutex::new(None),
            wake: Condvar::new(),
        });
        let worker = inner.clone();
        std::thread::Builder::new()
            .name("vtt-worker".into())
            .spawn(move || run_queue(&worker))
            .expect("start worker thread");
        Self(inner)
    }

    pub fn submit(&self, payload: Payload) -> Result<String> {
        let _guard = self.0.current();
        let id = self.0.store.create(&payload)?;
        self.0.wake.notify_one();
        Ok(id)
    }

    pub fn cancel(&self, id: &str) -> Result<CancelResult> {
        let current = self.0.current();
        let Some(job) = self.0.store.get(id)? else {
            return Ok(CancelResult::Unknown);
        };
        if job.status.is_terminal() {
            return Ok(CancelResult::Finished);
        }
        if let Some((running, token)) = current.as_ref() {
            if running == id {
                token.cancel();
                self.0.store.mark_cancelling(id)?;
                return Ok(CancelResult::Cancelling);
            }
        }
        if self.0.store.cancel_queued(id)? {
            if let Some(payload) = self.0.store.payload(id)? {
                remove_workdir(&payload);
            }
            return Ok(CancelResult::Cancelled);
        }
        Ok(CancelResult::Finished)
    }
}

fn run_queue(inner: &Arc<Inner>) {
    loop {
        let mut current = inner.current();
        let claimed = inner.store.claim_next().unwrap_or_else(|error| {
            eprintln!("queue database error: {error}");
            None
        });
        let Some((id, payload)) = claimed else {
            // The timeout retries after a database error and picks up recovered jobs.
            drop(inner.wake.wait_timeout(current, Duration::from_secs(1)));
            continue;
        };
        let token = CancelToken::default();
        *current = Some((id.clone(), token.clone()));
        drop(current);

        let result = catch_unwind(AssertUnwindSafe(|| run_job(inner, &id, &payload, &token)))
            .unwrap_or_else(|_| Err("Proses transkripsi berhenti mendadak.".into()));

        let mut current = inner.current();
        // A cancelled tool fails in its own way; the user's intent decides the state.
        let outcome = match result {
            _ if token.is_cancelled() => Outcome::Cancelled,
            Ok(done) => done,
            Err(message) => Outcome::Error(message),
        };
        remove_workdir(&payload);
        if let Err(error) = inner.store.finish(&id, outcome) {
            eprintln!("could not save job {id}: {error}");
        }
        *current = None;
    }
}

fn run_job(
    inner: &Arc<Inner>,
    id: &str,
    payload: &Payload,
    cancel: &CancelToken,
) -> std::result::Result<Outcome, String> {
    let engine = &inner.engine;
    let stage = |status, progress| {
        inner
            .store
            .set_stage(id, status, progress)
            .map_err(|e| e.to_string())
    };
    let check = || {
        if cancel.is_cancelled() {
            Err("cancelled".to_string())
        } else {
            Ok(())
        }
    };
    let reporter = |status: JobStatus| -> Arc<Progress> {
        let (store, id) = (inner.store.clone(), id.to_string());
        Arc::new(move |progress| {
            // Progress is advisory; a failed write must not stop the job.
            let _ = store.set_stage(&id, status, progress);
        })
    };

    if engine.needs_download(&payload.model, payload.vad) {
        stage(JobStatus::Preparing, 0)?;
        engine.prepare(
            &payload.model,
            payload.vad,
            cancel,
            &*reporter(JobStatus::Preparing),
        )?;
        check()?;
    }

    // Subtitles carry no word times, so asking for those means listening.
    if let (Some(url), true, false) = (&payload.url, payload.subtitles, payload.word_timestamps) {
        stage(JobStatus::Downloading, 2)?;
        let found = engine.subtitles(url, &payload.workdir, payload.language.as_deref(), cancel)?;
        check()?;
        if let Some((mut segments, title)) = found.filter(|(segments, _)| !segments.is_empty()) {
            if let Some((start, end)) = payload.start_seconds.zip(payload.end_seconds) {
                segments.retain(|s| s.end > start && s.start < end);
            }
            return Ok(done(segments, &title, false));
        }
    }

    let (source, title) = match &payload.url {
        Some(url) => {
            stage(JobStatus::Downloading, 2)?;
            engine.fetch(
                url,
                &payload.workdir,
                cancel,
                &*reporter(JobStatus::Downloading),
            )?
        }
        None => (
            payload.source.clone().ok_or("Media tidak ditemukan.")?,
            payload.title.clone(),
        ),
    };
    check()?;
    stage(JobStatus::Extracting, 30)?;
    let audio = payload.workdir.join("audio.wav");
    engine.extract(
        &source,
        &audio,
        payload.start_seconds.zip(payload.end_seconds),
        cancel,
    )?;
    check()?;
    stage(JobStatus::Transcribing, 55)?;
    let options = TranscribeOptions {
        model: payload.model.clone(),
        language: payload.language.clone(),
        vad: payload.vad,
    };
    let mut segments =
        engine.transcribe(&audio, &options, cancel, reporter(JobStatus::Transcribing))?;
    check()?;

    let offset = payload.start_seconds.unwrap_or(0.0);
    for segment in &mut segments {
        segment.start += offset;
        segment.end += offset;
        for word in &mut segment.words {
            word.start += offset;
            word.end += offset;
        }
    }
    Ok(done(segments, &title, payload.word_timestamps))
}

fn done(segments: Vec<Segment>, title: &str, word_timestamps: bool) -> Outcome {
    let words = word_timestamps.then(|| segments.iter().flat_map(|s| s.words.clone()).collect());
    Outcome::Done {
        transcript: format_segments(&segments),
        words,
        filename: safe_filename(title),
        segments,
    }
}
