//! Start transcription jobs from an upload or a YouTube URL.
use std::path::{Path, PathBuf};

use axum::{
    body::Bytes,
    extract::{multipart::MultipartError, Multipart, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

use crate::{
    models::job::Payload,
    routes::AppState,
    services::{language::normalize_language, security::is_youtube_url},
    views::error::ApiError,
};

pub type Accepted = Result<(StatusCode, Json<Value>), ApiError>;

const EXTENSIONS: [&str; 6] = ["mp4", "mkv", "mov", "webm", "mp3", "wav"];

/// A job work folder that is removed unless the job takes it over.
struct WorkDir(Option<PathBuf>);

impl WorkDir {
    fn create(root: &Path) -> Result<Self, ApiError> {
        let path = root.join(format!("vtt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path)
            .map_err(|e| ApiError::internal(format!("Gagal menyiapkan folder sementara: {e}")))?;
        Ok(Self(Some(path)))
    }
    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            if let Err(error) = std::fs::remove_dir_all(path) {
                eprintln!("could not remove {}: {error}", path.display());
            }
        }
    }
}

/// Options shared by every way of starting a job.
pub struct Options {
    vad: bool,
    subtitles: bool,
    model: String,
    language: Option<String>,
    word_timestamps: bool,
    start_seconds: Option<f64>,
    end_seconds: Option<f64>,
}

impl Options {
    pub fn validate(mut self) -> Result<Self, ApiError> {
        if !matches!(self.model.as_str(), "small" | "medium") {
            return Err(ApiError::invalid("Model harus 'small' atau 'medium'."));
        }
        self.language = normalize_language(self.language.as_deref())
            .map_err(|_| ApiError::invalid("Kode bahasa tidak didukung oleh Whisper."))?;
        let valid = |v: Option<f64>| v.is_none_or(|n| n.is_finite() && n >= 0.0);
        if !valid(self.start_seconds) || !valid(self.end_seconds) {
            return Err(ApiError::invalid(
                "start_seconds dan end_seconds tidak boleh negatif.",
            ));
        }
        match (self.start_seconds, self.end_seconds) {
            (Some(start), Some(end)) if end <= start => Err(ApiError::invalid(
                "end_seconds harus lebih besar daripada start_seconds.",
            )),
            (Some(_), None) | (None, Some(_)) => Err(ApiError::invalid(
                "start_seconds dan end_seconds harus diisi bersama-sama.",
            )),
            _ => Ok(self),
        }
    }

    fn payload(
        self,
        workdir: &Path,
        source: Option<PathBuf>,
        url: Option<String>,
        title: String,
    ) -> Payload {
        Payload {
            workdir: workdir.to_path_buf(),
            source,
            url,
            title,
            model: self.model,
            language: self.language,
            word_timestamps: self.word_timestamps,
            start_seconds: self.start_seconds,
            end_seconds: self.end_seconds,
            vad: self.vad,
            subtitles: self.subtitles,
        }
    }
}

fn submit(state: &AppState, mut workdir: WorkDir, payload: Payload) -> Accepted {
    let id = state.queue.submit(payload)?;
    workdir.0 = None;
    Ok((StatusCode::ACCEPTED, Json(json!({ "job_id": id }))))
}

/// The options of a JSON request.
#[derive(Deserialize)]
pub struct Request {
    #[serde(default = "default_model")]
    model: String,
    language: Option<String>,
    #[serde(default)]
    word_timestamps: bool,
    start_seconds: Option<f64>,
    end_seconds: Option<f64>,
    #[serde(default)]
    vad: bool,
    #[serde(default)]
    subtitles: bool,
}

impl Request {
    pub fn into_options(self) -> Options {
        Options {
            model: self.model,
            language: self.language,
            word_timestamps: self.word_timestamps,
            start_seconds: self.start_seconds,
            end_seconds: self.end_seconds,
            vad: self.vad,
            subtitles: self.subtitles,
        }
    }
}

#[derive(Deserialize)]
struct UrlRequest {
    url: String,
    #[serde(flatten)]
    options: Request,
}

fn default_model() -> String {
    "small".into()
}

/// Queue the transcription of a file this program keeps; only the work folder is removed after.
pub fn submit_file(state: &AppState, options: Options, source: PathBuf, title: String) -> Accepted {
    let workdir = WorkDir::create(&state.config.work_root)?;
    let payload = options.payload(workdir.path(), Some(source), None, title);
    submit(state, workdir, payload)
}

pub async fn url(State(state): State<AppState>, body: Bytes) -> Accepted {
    let request: UrlRequest = serde_json::from_slice(&body)
        .map_err(|e| ApiError::invalid(format!("Permintaan tidak valid: {e}")))?;
    let options = request.options.into_options().validate()?;
    let address = request.url.trim();
    if address.len() > 2048 || !is_youtube_url(address) {
        return Err(ApiError::invalid(
            "URL tidak valid. Gunakan URL youtube.com atau youtu.be.",
        ));
    }
    let workdir = WorkDir::create(&state.config.work_root)?;
    let payload = options.payload(
        workdir.path(),
        None,
        Some(address.to_string()),
        "youtube-video".into(),
    );
    submit(&state, workdir, payload)
}

fn unreadable(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(format!("Gagal membaca file upload: {error}"))
}

fn bad_form(error: MultipartError) -> ApiError {
    ApiError::new(
        error.status(),
        format!("Gagal membaca file upload: {}", error.body_text()),
    )
}

struct Upload {
    name: String,
    extension: String,
    source: Option<PathBuf>,
    size: u64,
}

pub async fn upload(State(state): State<AppState>, mut form: Multipart) -> Accepted {
    let workdir = WorkDir::create(&state.config.work_root)?;
    let mut options = Options {
        model: default_model(),
        language: None,
        word_timestamps: false,
        start_seconds: None,
        end_seconds: None,
        vad: false,
        subtitles: false,
    };
    let mut upload: Option<Upload> = None;

    while let Some(mut field) = form.next_field().await.map_err(bad_form)? {
        let name = field.name().unwrap_or_default().to_string();
        if name == "file" {
            let filename = field.file_name().unwrap_or_default().replace('\\', "/");
            let filename = filename.rsplit('/').next().unwrap_or_default().to_string();
            let extension = Path::new(&filename)
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            // Unsupported types are still read so the client receives the reply, but never stored.
            let source = EXTENSIONS
                .contains(&extension.as_str())
                .then(|| workdir.path().join(format!("source.{extension}")));
            let mut output = match &source {
                Some(path) => Some(tokio::fs::File::create(path).await.map_err(unreadable)?),
                None => None,
            };
            let mut size = 0u64;
            while let Some(chunk) = field.chunk().await.map_err(bad_form)? {
                size += chunk.len() as u64;
                if size <= state.config.max_upload_bytes {
                    if let Some(file) = output.as_mut() {
                        file.write_all(&chunk).await.map_err(unreadable)?;
                    }
                }
            }
            if let Some(mut file) = output {
                file.flush().await.map_err(unreadable)?;
            }
            upload = Some(Upload {
                name: filename,
                extension,
                source,
                size,
            });
            continue;
        }
        let value = field.text().await.map_err(bad_form)?;
        let number = |v: &str| -> Result<Option<f64>, ApiError> {
            if v.trim().is_empty() {
                return Ok(None);
            }
            v.trim()
                .parse()
                .map(Some)
                .map_err(|_| ApiError::invalid(format!("{name} harus berupa angka.")))
        };
        match name.as_str() {
            "model" => options.model = value,
            "language" => options.language = Some(value),
            "vad" => {
                options.vad = matches!(
                    value.to_ascii_lowercase().as_str(),
                    "true" | "1" | "on" | "yes"
                )
            }
            "word_timestamps" => {
                options.word_timestamps = match value.to_ascii_lowercase().as_str() {
                    "true" | "1" | "on" | "yes" => true,
                    "false" | "0" | "off" | "no" | "" => false,
                    _ => return Err(ApiError::invalid("word_timestamps harus true atau false.")),
                }
            }
            "start_seconds" => options.start_seconds = number(&value)?,
            "end_seconds" => options.end_seconds = number(&value)?,
            _ => {}
        }
    }

    let upload = upload.ok_or_else(|| ApiError::invalid("Field file wajib diisi."))?;
    let options = options.validate()?;
    if upload.source.is_none() || !EXTENSIONS.contains(&upload.extension.as_str()) {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Format tidak didukung. Gunakan MP4, MKV, MOV, WEBM, MP3, atau WAV.",
        ));
    }
    if upload.size > state.config.max_upload_bytes {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "Ukuran file melebihi batas {} MB.",
                state.config.max_upload_bytes / (1024 * 1024)
            ),
        ));
    }
    if upload.size == 0 {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "File upload kosong.",
        ));
    }
    let payload = options.payload(workdir.path(), upload.source, None, upload.name);
    submit(&state, workdir, payload)
}
