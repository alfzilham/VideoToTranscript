//! The JSON shapes of the downloader endpoints.
use serde_json::{Map, Value};

fn without(value: &Value, hidden: &[&str]) -> Value {
    let mut object: Map<String, Value> = value.as_object().cloned().unwrap_or_default();
    object.retain(|key, _| !hidden.contains(&key.as_str()));
    Value::Object(object)
}

pub fn status(job: &Value) -> Value {
    without(job, &["created_at"])
}

fn entry(job: &Value) -> Value {
    match job {
        Value::Null => Value::Null,
        _ => without(
            job,
            &["speed_bytes_per_second", "eta_seconds", "worker_available"],
        ),
    }
}

/// Queue entries have never carried speed, ETA or worker state.
pub fn queue(mut worker: Value) -> Value {
    worker["active_job"] = entry(&worker["active_job"]);
    let queue = worker["queue"]
        .as_array()
        .map(|q| q.iter().map(entry).collect())
        .unwrap_or_default();
    worker["queue"] = Value::Array(queue);
    worker
}

/// A manifest as clients see it: where the file sits on disk is not their business.
pub fn manifest(manifest: &Value) -> Value {
    without(manifest, &["relative_path"])
}
