//! Status, list, cancel and result endpoints.
use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

use crate::{
    models::{
        job::{Job, JobStatus},
        store::Deletion,
    },
    routes::AppState,
    services::{
        formatter::{to_srt, to_vtt, Segment},
        queue::CancelResult,
    },
    views::{disposition, error::ApiError, job as view},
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
        "download": crate::views::download::queue(state.downloads.worker_status()),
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

pub async fn delete(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    match state.store.delete(&id)? {
        Deletion::Deleted => Ok(Json(json!({ "job_id": id, "status": "deleted" }))),
        Deletion::Unfinished => Err(ApiError::new(
            StatusCode::CONFLICT,
            "Job belum selesai; batalkan dulu sebelum menghapus.",
        )),
        Deletion::Unknown => Err(ApiError::new(StatusCode::NOT_FOUND, MISSING)),
    }
}

pub async fn history(State(state): State<AppState>) -> Reply {
    let mut items = Vec::new();
    for job in state.store.history()? {
        let payload = state.store.payload(&job.id)?.unwrap_or_default();
        items.push(view::history(&job, &payload.model));
    }
    Ok(Json(Value::Array(items)))
}

fn subtitles(
    state: &AppState,
    id: &str,
    extension: &str,
    kind: &'static str,
    format: fn(&[Segment]) -> String,
) -> Result<Response, ApiError> {
    let (job, _, filename) = finished(state, id, MISSING)?;
    let segments = job.segments.ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "Subtitle tidak tersedia untuk transkrip ini.",
        )
    })?;
    let name = format!("{}.{extension}", filename.trim_end_matches(".txt"));
    let headers = [
        (header::CONTENT_TYPE, format!("{kind}; charset=utf-8")),
        (header::CONTENT_DISPOSITION, disposition::attachment(&name)),
    ];
    Ok((headers, format(&segments)).into_response())
}

pub async fn srt(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    subtitles(&state, &id, "srt", "application/x-subrip", to_srt)
}

pub async fn vtt(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    subtitles(&state, &id, "vtt", "text/vtt", to_vtt)
}
