use vtt_backend::models::{
    job::{JobStatus, Payload},
    store::{JobStore, Outcome},
};

fn store(dir: &std::path::Path) -> JobStore {
    JobStore::open(&dir.join("jobs.sqlite3")).unwrap()
}

fn temp() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("vtt-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn payload(dir: &std::path::Path) -> Payload {
    Payload {
        workdir: dir.to_path_buf(),
        model: "small".into(),
        title: "a.wav".into(),
        ..Payload::default()
    }
}

#[test]
fn queued_jobs_are_claimed_in_fifo_order_with_queued_stage() {
    let dir = temp();
    let store = store(&dir);
    let first = store.create(&payload(&dir)).unwrap();
    let second = store.create(&payload(&dir)).unwrap();
    let job = store.get(&second).unwrap().unwrap();
    assert_eq!(
        (job.status, job.stage.as_str(), job.queue_position),
        (JobStatus::Queued, "queued", Some(2))
    );
    assert_eq!(store.claim_next().unwrap().unwrap().0, first);
    assert_eq!(store.get(&first).unwrap().unwrap().queue_position, Some(0));
    assert_eq!(store.get(&second).unwrap().unwrap().queue_position, Some(1));
}

#[test]
fn terminal_state_is_final() {
    let dir = temp();
    let store = store(&dir);
    let id = store.create(&payload(&dir)).unwrap();
    store.claim_next().unwrap();
    store.finish(&id, Outcome::Cancelled).unwrap();
    store.finish(&id, Outcome::Error("late".into())).unwrap();
    store.set_stage(&id, JobStatus::Transcribing, 55).unwrap();
    let job = store.get(&id).unwrap().unwrap();
    assert_eq!(
        (job.status, job.stage.as_str()),
        (JobStatus::Cancelled, "cancelled")
    );
    assert_eq!(job.queue_position, None);
}

#[test]
fn done_stores_transcript_and_full_progress() {
    let dir = temp();
    let store = store(&dir);
    let id = store.create(&payload(&dir)).unwrap();
    store.claim_next().unwrap();
    store
        .finish(
            &id,
            Outcome::Done {
                segments: Vec::new(),
                transcript: "[00:00:00] hi".into(),
                words: None,
                filename: "a.txt".into(),
            },
        )
        .unwrap();
    let job = store.get(&id).unwrap().unwrap();
    assert_eq!(
        (job.status, job.progress, job.transcript.as_deref()),
        (JobStatus::Done, 100, Some("[00:00:00] hi"))
    );
}

#[test]
fn restart_interrupts_active_jobs_and_keeps_recoverable_queued_jobs() {
    let dir = temp();
    let gone = dir.join("gone");
    let (active, waiting, lost);
    {
        let store = store(&dir);
        active = store.create(&payload(&dir)).unwrap();
        waiting = store.create(&payload(&dir)).unwrap();
        lost = store.create(&payload(&gone)).unwrap();
        store.claim_next().unwrap();
    }
    let store = store(&dir);
    store.recover().unwrap();
    assert_eq!(
        store.get(&active).unwrap().unwrap().status,
        JobStatus::Interrupted
    );
    assert_eq!(
        store.get(&waiting).unwrap().unwrap().status,
        JobStatus::Queued
    );
    assert_eq!(store.get(&lost).unwrap().unwrap().status, JobStatus::Error);
}

#[test]
fn active_and_queued_do_not_include_finished_jobs() {
    let dir = temp();
    let store = store(&dir);
    let old = store.create(&payload(&dir)).unwrap();
    store.claim_next().unwrap();
    store.finish(&old, Outcome::Error("x".into())).unwrap();
    assert!(store.active().unwrap().is_none());
    assert!(store.queued().unwrap().is_empty());
    let next = store.create(&payload(&dir)).unwrap();
    assert!(store.cancel_queued(&next).unwrap());
    assert!(!store.cancel_queued(&next).unwrap());
    assert_eq!(store.list().unwrap().len(), 2);
}
