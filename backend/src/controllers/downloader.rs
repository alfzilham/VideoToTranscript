//! `/api/downloader/*`: inspect a source, queue a download, serve and transcribe the result.
use std::{
    collections::HashMap,
    io::SeekFrom,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};

use axum::{
    body::{Body, Bytes},
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use super::process::{self, Options};
use crate::{
    routes::AppState,
    services::downloader::{jobs::DeleteError, system, DownloadError, Source},
    views::{disposition, download as view, error::ApiError},
};

const WHOP: &str = "Whop dikenali, tetapi file Content Library memerlukan alur resmi dan otorisasi pemilik yang belum tersedia.";
const NO_JOB: &str = "Job downloader tidak ditemukan.";
const UNFINISHED: [&str; 4] = ["done", "error", "cancelled", "interrupted"];

/// An error with the `X-Error-Code` header the clients rely on.
pub struct Failure(StatusCode, &'static str, String);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let mut response = ApiError::new(self.0, self.2).into_response();
        if !self.1.is_empty() {
            response
                .headers_mut()
                .insert("x-error-code", header::HeaderValue::from_static(self.1));
        }
        response
    }
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        Self(error.0, "", error.1)
    }
}

fn fail(status: StatusCode, code: &'static str, message: impl Into<String>) -> Failure {
    Failure(status, code, message.into())
}

fn invalid(code: &'static str, message: impl Into<String>) -> Failure {
    fail(StatusCode::UNPROCESSABLE_ENTITY, code, message)
}

fn not_found(message: &str) -> Failure {
    fail(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", message)
}

type Reply<T = Json<Value>> = Result<T, Failure>;

/// An inspected source the user may still start downloading.
struct Inspection {
    expires: Instant,
    url: String,
    /// `None` for platforms that are recognised but cannot be downloaded.
    source: Option<Source>,
    message: Option<String>,
}

#[derive(Clone, Default)]
pub struct Inspections(Arc<Mutex<HashMap<String, Inspection>>>);

impl Inspections {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Inspection>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn parse<T: serde::de::DeserializeOwned>(body: &Bytes) -> Result<T, ApiError> {
    serde_json::from_slice(body)
        .map_err(|e| ApiError::invalid(format!("Permintaan tidak valid: {e}")))
}

/// Adapters block, so they run outside the async threads.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Reply<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Failure::from(ApiError::internal(format!("Pemeriksaan sumber gagal: {e}"))))
}

fn inspect_failure(error: DownloadError) -> Failure {
    match error.code {
        "INVALID_URL" | "UNSUPPORTED_PLATFORM" | "SOURCE_UNAVAILABLE" => {
            invalid(error.code, error.message)
        }
        _ => invalid(
            "SOURCE_UNAVAILABLE",
            format!("Tidak dapat memeriksa URL: {}", error.message),
        ),
    }
}

#[derive(Deserialize)]
struct InspectRequest {
    url: String,
}

pub async fn inspect(State(state): State<AppState>, body: Bytes) -> Reply {
    let request: InspectRequest = parse(&body)?;
    if request.url.len() > 4096 {
        return Err(invalid("INVALID_URL", "URL tidak valid."));
    }
    let url = request.url.trim().to_string();
    let id = uuid::Uuid::new_v4().to_string();
    // Whop is recognised so the user gets an explanation rather than a failure.
    let whop = url::Url::parse(&url).is_ok_and(|u| system::platform(&u) == "whop");
    let (source, platform, message) = if whop {
        (None, "whop", Some(WHOP.to_string()))
    } else {
        let (downloader, address) = (state.downloader.clone(), url.clone());
        let source = blocking(move || downloader.inspect(&address))
            .await?
            .map_err(inspect_failure)?;
        let (platform, message) = (source.platform, source.message.clone());
        (Some(source), platform, message)
    };
    if source
        .as_ref()
        .and_then(|s| s.size_bytes)
        .is_some_and(|s| s > state.config.download_max_bytes)
    {
        return Err(fail(
            StatusCode::PAYLOAD_TOO_LARGE,
            "FILE_TOO_LARGE",
            "Ukuran file sumber melebihi batas unduhan yang dikonfigurasi.",
        ));
    }
    let reply = json!({
        "inspection_id": id,
        "platform": platform,
        "title": source.as_ref().and_then(|s| s.title.clone()),
        "duration_seconds": source.as_ref().and_then(|s| s.duration_seconds),
        "thumbnail_url": source.as_ref().and_then(|s| s.thumbnail_url.clone()),
        "download_available": source.is_some(),
        "formats": source.as_ref().map_or_else(Vec::new, |s| s.formats.clone()),
        "recommended_format_id": source.as_ref().and_then(|s| s.formats.first()).map(|f| f.format_id.clone()),
        "message": message,
    });
    let now = Instant::now();
    let mut inspections = state.inspections.all();
    inspections.retain(|_, i| i.expires > now);
    inspections.insert(
        id,
        Inspection {
            expires: now + state.config.inspection_ttl,
            url,
            source,
            message,
        },
    );
    Ok(Json(reply))
}

#[derive(Deserialize)]
struct DownloadRequest {
    inspection_id: String,
    format_id: String,
}

pub async fn download(
    State(state): State<AppState>,
    body: Bytes,
) -> Reply<(StatusCode, Json<Value>)> {
    let request: DownloadRequest = parse(&body)?;
    let url = {
        let inspections = state.inspections.all();
        let inspection = inspections
            .get(&request.inspection_id)
            .filter(|i| i.expires > Instant::now())
            .ok_or_else(|| {
                fail(
                    StatusCode::NOT_FOUND,
                    "INSPECTION_EXPIRED",
                    "Pemeriksaan sumber tidak ditemukan atau sudah kedaluwarsa. Periksa URL lagi.",
                )
            })?;
        let Some(source) = &inspection.source else {
            let message = inspection
                .message
                .clone()
                .unwrap_or_else(|| "Unduhan tidak tersedia untuk sumber ini.".into());
            return Err(invalid("DOWNLOAD_NOT_AVAILABLE", message));
        };
        if !source
            .formats
            .iter()
            .any(|f| f.format_id == request.format_id)
        {
            return Err(invalid(
                "QUALITY_UNAVAILABLE",
                "Pilihan kualitas tidak termasuk format yang diperiksa.",
            ));
        }
        inspection.url.clone()
    };
    // Media links expire, so the source is read again just before downloading.
    let downloader = state.downloader.clone();
    let mut source = blocking(move || downloader.inspect(&url))
        .await?
        .map_err(|e| {
            invalid(
                "SOURCE_UNAVAILABLE",
                format!("Sumber tidak dapat diakses ulang: {e}"),
            )
        })?;
    if !source
        .formats
        .iter()
        .any(|f| f.format_id == request.format_id)
    {
        return Err(invalid(
            "QUALITY_UNAVAILABLE",
            "Format yang dipilih sudah tidak tersedia. Periksa ulang sumber.",
        ));
    }
    system::select(&mut source, &request.format_id);
    let id = state.downloads.start(source, &request.format_id);
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "job_id": id, "status": "queued" })),
    ))
}

pub async fn status(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    if let Some(job) = state.downloads.get(&id) {
        return Ok(Json(view::status(&job)));
    }
    let (manifest, _) = state
        .downloads
        .library()
        .read(&id)
        .ok_or_else(|| not_found(NO_JOB))?;
    let size = &manifest["file_size_bytes"];
    Ok(Json(json!({
        "job_id": id, "status": "done", "stage": "done", "progress": 100, "stage_progress": null,
        "downloaded_bytes": size, "total_bytes": size, "speed_bytes_per_second": null, "eta_seconds": 0,
        "error_code": null, "error_message": null, "queue_position": null,
        "worker_available": state.downloads.worker_status()["worker_available"],
        "updated_at": null,
    })))
}

/// The job exists and may still produce a file.
fn still_running(state: &AppState, id: &str) -> bool {
    state
        .downloads
        .get(id)
        .is_some_and(|job| !UNFINISHED.contains(&job["status"].as_str().unwrap_or_default()))
}

fn busy(message: &str) -> Failure {
    fail(StatusCode::CONFLICT, "JOB_BUSY", message)
}

pub async fn result(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    match state.downloads.library().read(&id) {
        // This endpoint has always included `relative_path` (just the file name).
        Some((manifest, _)) => Ok(Json(manifest)),
        None if still_running(&state, &id) => Err(busy("Hasil unduhan belum siap.")),
        None => Err(not_found("Hasil unduhan tidak ditemukan.")),
    }
}

fn finished_file(state: &AppState, id: &str) -> Result<(PathBuf, Value), Failure> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Err(not_found(NO_JOB));
    }
    match state.downloads.library().media(id) {
        Some(found) => Ok(found),
        None if still_running(state, id) => Err(busy("Video belum selesai divalidasi.")),
        None => Err(not_found("Video hasil tidak ditemukan.")),
    }
}

pub async fn metadata(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    let (_, manifest) = finished_file(&state, &id)?;
    Ok(Json(view::manifest(&manifest)))
}

fn media_type(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mpeg" | "mpg" => "video/mpeg",
        "ts" => "video/mp2t",
        _ => "application/octet-stream",
    }
}

/// Stream `length` bytes of the file from `start`.
async fn stream(
    path: &std::path::Path,
    start: u64,
    length: u64,
    status: StatusCode,
    mut headers: Vec<(header::HeaderName, String)>,
) -> Result<Response, Failure> {
    let unreadable = |_| not_found("File hasil tidak tersedia.");
    let mut file = tokio::fs::File::open(path).await.map_err(unreadable)?;
    file.seek(SeekFrom::Start(start))
        .await
        .map_err(unreadable)?;
    headers.push((header::CONTENT_TYPE, media_type(path).into()));
    headers.push((header::ACCEPT_RANGES, "bytes".into()));
    headers.push((header::CONTENT_LENGTH, length.to_string()));
    let mut response = Response::new(Body::from_stream(ReaderStream::new(file.take(length))));
    *response.status_mut() = status;
    for (name, value) in headers {
        if let Ok(value) = value.parse() {
            response.headers_mut().insert(name, value);
        }
    }
    Ok(response)
}

async fn size_of(path: &std::path::Path) -> Result<u64, Failure> {
    let data = tokio::fs::metadata(path).await;
    Ok(data
        .map_err(|_| not_found("File hasil tidak tersedia."))?
        .len())
}

pub async fn file(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, Failure> {
    let (path, manifest) = finished_file(&state, &id)?;
    let name = manifest["filename"].as_str().unwrap_or("video");
    let disposition = disposition::attachment(name);
    let size = size_of(&path).await?;
    stream(
        &path,
        0,
        size,
        StatusCode::OK,
        vec![(header::CONTENT_DISPOSITION, disposition)],
    )
    .await
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n`, inclusive; `None` when it cannot be served.
fn byte_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let (first, last) = value.trim().strip_prefix("bytes=")?.split_once('-')?;
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    if !digits(first) || !digits(last) || size == 0 {
        return None;
    }
    if first.is_empty() {
        let length: u64 = last.parse().ok().filter(|n| *n > 0)?;
        return Some((size.saturating_sub(length), size - 1));
    }
    let start: u64 = first.parse().ok()?;
    let end = match last {
        "" => size - 1,
        _ => last.parse::<u64>().ok()?.min(size - 1),
    };
    (start <= end && end < size).then_some((start, end))
}

pub async fn preview(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let (path, manifest) = finished_file(&state, &id)?;
    let size = size_of(&path).await?;
    let requested = headers
        .get(header::RANGE)
        .map(|v| v.to_str().ok().and_then(|v| byte_range(v, size)));
    let disposition = match manifest["filename"].as_str() {
        Some(name) => format!("inline; filename*=UTF-8''{}", disposition::encoded(name)),
        None => "inline".into(),
    };
    let mut reply = vec![(header::CONTENT_DISPOSITION, disposition)];
    match requested {
        None => stream(&path, 0, size, StatusCode::OK, reply).await,
        Some(Some((start, end))) => {
            reply.push((header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}")));
            stream(
                &path,
                start,
                end - start + 1,
                StatusCode::PARTIAL_CONTENT,
                reply,
            )
            .await
        }
        Some(None) => Ok((
            StatusCode::RANGE_NOT_SATISFIABLE,
            [(header::CONTENT_RANGE, format!("bytes */{size}"))],
            Json(json!({ "detail": "Rentang byte tidak valid." })),
        )
            .into_response()),
    }
}

pub async fn cancel(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    if !state.downloads.cancel(&id) {
        return Err(match state.downloads.get(&id) {
            Some(job) if UNFINISHED.contains(&job["status"].as_str().unwrap_or_default()) => fail(
                StatusCode::CONFLICT,
                "CANCELLED",
                "Job sudah selesai dan tidak dapat dibatalkan.",
            ),
            _ => not_found(NO_JOB),
        });
    }
    let status = state
        .downloads
        .get(&id)
        .map_or(json!("cancelled"), |job| job["status"].clone());
    Ok(Json(json!({ "job_id": id, "status": status })))
}

pub async fn history(State(state): State<AppState>) -> Json<Value> {
    Json(Value::Array(
        state
            .downloads
            .library()
            .list()
            .iter()
            .map(view::manifest)
            .collect(),
    ))
}

pub async fn queue(State(state): State<AppState>) -> Json<Value> {
    Json(view::queue(state.downloads.worker_status()))
}

pub async fn transcribe(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> Reply<(StatusCode, Json<Value>)> {
    let options: Options = parse::<process::Request>(&body)?
        .into_options()
        .validate()?;
    let missing = |message: &str| fail(StatusCode::NOT_FOUND, "", message);
    let (manifest, _) = state
        .downloads
        .library()
        .read(&id)
        .ok_or_else(|| missing("Video hasil unduhan tidak ditemukan."))?;
    let (source, _) = state
        .downloads
        .library()
        .media(&id)
        .ok_or_else(|| missing("File video hasil tidak tersedia."))?;
    let title = manifest["filename"].as_str().unwrap_or("video").to_string();
    Ok(process::submit_file(&state, options, source, title)?)
}

pub async fn delete(State(state): State<AppState>, Path(id): Path<String>) -> Reply {
    let (downloads, target) = (state.downloads.clone(), id.clone());
    match blocking(move || downloads.delete(&target)).await? {
        Ok(()) => Ok(Json(json!({ "job_id": id, "status": "deleted" }))),
        Err(DeleteError::Busy) => Err(busy(
            "Unduhan belum selesai; batalkan dulu sebelum menghapus.",
        )),
        Err(DeleteError::Unknown) => Err(not_found(NO_JOB)),
        Err(DeleteError::Failed(reason)) => {
            Err(ApiError::internal(format!("Gagal menghapus: {reason}")).into())
        }
    }
}
