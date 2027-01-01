//! JSON shapes for jobs, queue status and results.
use serde_json::{json, Value};

use crate::models::job::{Job, Word};

const PIPELINE: &str = "transcription";

/// Entry in the job list and in the worker status.
pub fn summary(job: &Job) -> Value {
    json!({
        "job_id": job.id, "status": job.status, "stage": job.stage, "progress": job.progress,
        "queue_position": job.queue_position, "created_at": job.created_at, "updated_at": job.updated_at,
        "error_message": job.error_message, "pipeline": PIPELINE,
    })
}

pub fn status(job: &Job, worker_available: bool) -> Value {
    json!({
        "job_id": job.id, "status": job.status, "progress": job.progress, "error_message": job.error_message,
        "pipeline": PIPELINE, "stage": job.stage, "queue_position": job.queue_position,
        "worker_available": worker_available, "updated_at": job.updated_at,
    })
}

pub fn detail(job: &Job, worker_available: bool) -> Value {
    let mut value = status(job, worker_available);
    value["created_at"] = json!(job.created_at);
    value
}

pub fn worker(pipeline: &str, active: Option<&Job>, queue: &[Job]) -> Value {
    json!({
        "pipeline": pipeline, "concurrency": 1, "worker_available": active.is_none(),
        "active_job": active.map(summary), "queue": queue.iter().map(summary).collect::<Vec<_>>(),
        "queue_length": queue.len(),
    })
}

/// Reports odd alignments without altering timestamps.
fn warnings(words: &[Word]) -> Value {
    json!({
        "non_positive_duration": words.iter().filter(|w| w.end <= w.start).count(),
        "duration_over_2_seconds": words.iter().filter(|w| w.end - w.start > 2.0).count(),
    })
}

pub fn result(job: &Job, transcript: &str, filename: &str) -> Value {
    let words = job.words.as_deref().unwrap_or_default();
    json!({
        "transcript": transcript, "filename_suggestion": filename,
        "word_timestamps_enabled": job.words.is_some(), "words": words,
        "word_timestamp_warnings": warnings(words),
    })
}

/// Structured export for external clipping agents.
pub fn export(job: &Job, transcript: &str, filename: &str) -> Value {
    let mut value = result(job, transcript, filename);
    value["job_id"] = json!(job.id);
    value["status"] = json!(job.status);
    value
}

/// A finished transcript in the history list.
pub fn history(job: &Job, model: &str) -> Value {
    json!({
        "job_id": job.id, "filename_suggestion": job.filename_suggestion, "model": model,
        "created_at": job.created_at, "updated_at": job.updated_at,
    })
}
