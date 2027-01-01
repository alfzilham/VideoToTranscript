//! Status, list, cancel and result endpoints.
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde_json::{json, Value};

use crate::{
    models::job::{Job, JobStatus},
    routes::AppState,
    services::queue::CancelResult,
    views::{error::ApiError, job as view},
};

type Reply = Result<Json<Value>, ApiError>;

const GONE: &str = "Job tidak ditemukan (server mungkin telah restart).";
const MISSING: &str = "Job tidak ditemukan.";

fn find(state: &AppState, id: &str, missing: &str) -> Result<Job, ApiError> {
    state
        .store
        .get(id)?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, missing))
}

pub async fn status(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    let job = find(&state, &id, GONE)?;
    Ok(Json(view::status(&job, state.store.active()?.is_none())))
}

pub async fn detail(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    let job = find(&state, &id, GONE)?;
    Ok(Json(view::detail(&job, state.store.active()?.is_none())))
}

pub async fn list(State(state): State<AppState>) -> Reply {
    Ok(Json(Value::Array(
        state.store.list()?.iter().map(view::summary).collect(),
    )))
}

pub async fn worker_status(State(state): State<AppState>) -> Reply {
    let active = state.store.active()?;
    Ok(Json(json!({
        "transcription": view::worker("transcription", active.as_ref(), &state.store.queued()?),
        // The downloader queue arrives with the downloader routes.
        "download": view::worker("download", None, &[]),
    })))
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let status = match state.queue.cancel(&id)? {
        CancelResult::Cancelled => JobStatus::Cancelled,
        CancelResult::Cancelling => JobStatus::Cancelling,
        CancelResult::Unknown => return Err(ApiError::new(StatusCode::NOT_FOUND, MISSING)),
        CancelResult::Finished => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "Job sudah berstatus terminal dan tidak dapat dibatalkan.",
            ))
        }
    };
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "job_id": id, "status": status })),
    ))
}

/// A finished job with its transcript and file name.
fn finished(state: &AppState, id: &str, missing: &str) -> Result<(Job, String, String), ApiError> {
    let job = find(state, id, missing)?;
    match (
        job.status,
        job.transcript.clone(),
        job.filename_suggestion.clone(),
    ) {
        (JobStatus::Done, Some(transcript), Some(filename)) => Ok((job, transcript, filename)),
        _ => Err(ApiError::new(
            StatusCode::CONFLICT,
            "Transcript belum siap.",
        )),
    }
}

pub async fn result(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    let (job, transcript, filename) = finished(&state, &id, GONE)?;
    Ok(Json(view::result(&job, &transcript, &filename)))
}

pub async fn export(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    let (job, transcript, filename) = finished(&state, &id, MISSING)?;
    Ok(Json(view::export(&job, &transcript, &filename)))
}
