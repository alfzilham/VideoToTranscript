mod common;
use std::{path::Path, sync::Arc};

use common::*;
use vtt_backend::{
    models::{
        job::{JobStatus, Payload},
        store::JobStore,
    },
    services::queue::{CancelResult, Queue},
};

fn setup(mode: Mode) -> (Arc<JobStore>, Queue, std::path::PathBuf) {
    let dir = temp_dir();
    let store = Arc::new(JobStore::open(&dir.join("jobs.sqlite3")).unwrap());
    let queue = Queue::start(store.clone(), FakeEngine::new(mode));
    (store, queue, dir)
}

fn upload(root: &Path) -> Payload {
    let workdir = root.join(format!("vtt-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&workdir).unwrap();
    let source = workdir.join("source.wav");
    std::fs::write(&source, b"x").unwrap();
    Payload {
        workdir,
        source: Some(source),
        model: "small".into(),
        title: "talk.wav".into(),
        ..Payload::default()
    }
}

#[test]
fn finishes_with_transcript_and_removes_work_folder() {
    let (store, queue, dir) = setup(Mode::Succeed);
    let payload = Payload {
        word_timestamps: true,
        start_seconds: Some(10.0),
        end_seconds: Some(20.0),
        ..upload(&dir)
    };
    let workdir = payload.workdir.clone();
    let id = queue.submit(payload).unwrap();
    let job = wait_for(&store, &id, JobStatus::Done);
    assert_eq!(job.transcript.as_deref(), Some("[00:00:11] Hello world."));
    assert_eq!(job.filename_suggestion.as_deref(), Some("talk.txt"));
    assert_eq!(job.words.unwrap()[0].start, 11.0);
    wait_removed(&workdir);
}

#[test]
fn url_job_takes_its_name_from_the_download_and_omits_words() {
    let (store, queue, dir) = setup(Mode::Succeed);
    let payload = Payload {
        source: None,
        url: Some("https://youtu.be/a".into()),
        ..upload(&dir)
    };
    let id = queue.submit(payload).unwrap();
    let job = wait_for(&store, &id, JobStatus::Done);
    assert_eq!(job.filename_suggestion.as_deref(), Some("A video.txt"));
    assert!(job.words.is_none());
}

#[test]
fn engine_errors_are_reported() {
    let (store, queue, dir) = setup(Mode::Fail);
    let id = queue.submit(upload(&dir)).unwrap();
    let job = wait_for(&store, &id, JobStatus::Error);
    assert_eq!(
        job.error_message.as_deref(),
        Some("Transkripsi gagal: boom")
    );
}

#[test]
fn cancel_while_transcribing_is_cancelled_not_error() {
    let (store, queue, dir) = setup(Mode::HangTranscribing);
    let payload = upload(&dir);
    let workdir = payload.workdir.clone();
    let id = queue.submit(payload).unwrap();
    wait_for(&store, &id, JobStatus::Transcribing);
    assert_eq!(queue.cancel(&id).unwrap(), CancelResult::Cancelling);
    wait_for(&store, &id, JobStatus::Cancelled);
    wait_removed(&workdir);
}

#[test]
fn cancel_while_downloading_is_cancelled_not_error() {
    let (store, queue, dir) = setup(Mode::HangDownloading);
    let payload = Payload {
        source: None,
        url: Some("https://youtu.be/a".into()),
        ..upload(&dir)
    };
    let id = queue.submit(payload).unwrap();
    wait_for(&store, &id, JobStatus::Downloading);
    queue.cancel(&id).unwrap();
    wait_for(&store, &id, JobStatus::Cancelled);
}

#[test]
fn queued_job_is_cancelled_at_once_and_the_next_one_still_runs() {
    let dir = temp_dir();
    let store = Arc::new(JobStore::open(&dir.join("jobs.sqlite3")).unwrap());
    let engine = FakeEngine::new(Mode::HangTranscribing);
    let queue = Queue::start(store.clone(), engine.clone());
    let first = queue.submit(upload(&dir)).unwrap();
    wait_for(&store, &first, JobStatus::Transcribing);
    let waiting = upload(&dir);
    let waiting_dir = waiting.workdir.clone();
    let second = queue.submit(waiting).unwrap();
    let third = queue.submit(upload(&dir)).unwrap();
    assert_eq!(queue.cancel(&second).unwrap(), CancelResult::Cancelled);
    assert!(!waiting_dir.exists());
    *engine.0.lock().unwrap() = Mode::Succeed;
    queue.cancel(&first).unwrap();
    wait_for(&store, &third, JobStatus::Done);
    assert_eq!(queue.cancel(&third).unwrap(), CancelResult::Finished);
    assert_eq!(queue.cancel("missing").unwrap(), CancelResult::Unknown);
}
