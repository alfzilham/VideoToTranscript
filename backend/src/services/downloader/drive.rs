//! Google Drive: the original blob through the Drive API, with the user's own OAuth token.
use std::path::{Path, PathBuf};

use reqwest::{
    header::{HeaderMap, HeaderValue, AUTHORIZATION},
    Method,
};
use serde_json::Value;
use url::Url;

use super::{
    direct,
    naming::{safe_media_filename, split_name},
    net::Fetcher,
    DownloadError, FormatInfo, Plan, Report, Source,
};
use crate::services::engine::CancelToken;

pub const API: &str = "https://www.googleapis.com/drive/v3";
const VIDEO_SUFFIXES: [&str; 8] = [
    ".mp4", ".mov", ".mkv", ".webm", ".avi", ".mpeg", ".mpg", ".m4v",
];

#[derive(Clone, Debug)]
pub struct Drive {
    pub api: String,
    pub client_file: Option<PathBuf>,
    pub token_file: PathBuf,
}

impl Drive {
    pub fn from_env() -> Self {
        let var = |name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        Self {
            api: API.into(),
            client_file: var("VTT_GOOGLE_DRIVE_OAUTH_CLIENT_FILE"),
            token_file: var("VTT_GOOGLE_DRIVE_TOKEN_FILE")
                .unwrap_or_else(|| super::twitch::secrets_dir().join("google-drive-token.json")),
        }
    }
}

fn unavailable(message: impl Into<String>) -> DownloadError {
    DownloadError::new("SOURCE_UNAVAILABLE", message)
}

pub fn file_id(url: &str) -> Result<String, DownloadError> {
    let bad = |message: &str| DownloadError::new("UNSUPPORTED_PLATFORM", message);
    let url = Url::parse(url.trim()).map_err(|_| bad("URL bukan tautan file Google Drive."))?;
    if !matches!(url.host_str(), Some("drive.google.com" | "docs.google.com")) {
        return Err(bad("URL bukan tautan file Google Drive."));
    }
    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();
    let from_path = segments
        .iter()
        .position(|s| *s == "d")
        .and_then(|i| segments.get(i + 1))
        .map(|s| s.to_string());
    let candidate = from_path.or_else(|| {
        url.query_pairs()
            .find(|(k, _)| k == "id")
            .map(|(_, v)| v.into_owned())
    });
    candidate
        .filter(|id| {
            (10..=200).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .ok_or_else(|| bad("ID file Google Drive tidak ditemukan pada URL."))
}

/// A fresh access token from the stored authorization.
fn access_token(
    fetcher: &Fetcher,
    drive: &Drive,
    cancel: &CancelToken,
) -> Result<String, DownloadError> {
    const AUTHORIZE: &str = "jalankan `vtt-backend auth google-drive`.";
    match &drive.client_file {
        None => return Err(unavailable(format!(
            "Tetapkan VTT_GOOGLE_DRIVE_OAUTH_CLIENT_FILE ke file OAuth Desktop milik proyek Google Cloud, lalu {AUTHORIZE}"
        ))),
        Some(file) if !file.is_file() => {
            return Err(unavailable(format!("File OAuth Desktop tidak ditemukan: {}", file.display())))
        }
        Some(_) => {}
    }
    let token: Value = std::fs::read(&drive.token_file)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .ok_or_else(|| {
            unavailable(format!(
                "Token Google Drive belum ada di {}; {AUTHORIZE}",
                drive.token_file.display()
            ))
        })?;
    let field = |name: &str| token[name].as_str().unwrap_or_default();
    let refused = || {
        unavailable(format!(
            "Token Google Drive tidak dapat diperbarui; {AUTHORIZE}"
        ))
    };
    if field("refresh_token").is_empty() {
        return Err(refused());
    }
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", field("refresh_token")),
        ("client_id", field("client_id")),
        ("client_secret", field("client_secret")),
    ];
    let response = fetcher.send(
        Method::POST,
        field("token_uri"),
        HeaderMap::new(),
        Some(&form),
        cancel,
    )?;
    let ok = response.status() == 200;
    let reply: Value =
        serde_json::from_slice(&response.body(64 * 1024, cancel)?).unwrap_or_default();
    match reply["access_token"].as_str() {
        Some(access) if ok => Ok(access.to_string()),
        _ => Err(refused()),
    }
}

fn authorization(token: &str) -> Result<HeaderMap, DownloadError> {
    let value = HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|_| unavailable("Token tidak valid."))?;
    Ok(HeaderMap::from_iter([(AUTHORIZATION, value)]))
}

pub fn inspect(fetcher: &Fetcher, drive: &Drive, url: &str) -> Result<Source, DownloadError> {
    let file_id = file_id(url)?;
    let cancel = CancelToken::default();
    let token = access_token(fetcher, drive, &cancel)?;
    let query = "supportsAllDrives=true&fields=id,name,mimeType,size,capabilities(canDownload),videoMediaMetadata";
    let response = fetcher.open(
        Method::GET,
        &format!("{}/files/{file_id}?{query}", drive.api),
        authorization(&token)?,
        &cancel,
    )?;
    if response.status() != 200 {
        return Err(unavailable(format!(
            "Google Drive tidak dapat mengambil metadata file: HTTP {}",
            response.status()
        )));
    }
    let data: Value =
        serde_json::from_slice(&response.body(256 * 1024, &cancel)?).unwrap_or_default();
    if data["capabilities"]["canDownload"] != true {
        return Err(unavailable(
            "Google Drive melaporkan file ini tidak dapat diunduh untuk akun yang terotorisasi.",
        ));
    }
    let mime = data["mimeType"].as_str().unwrap_or_default().to_lowercase();
    let name = data["name"].as_str().unwrap_or("drive-video");
    let (stem, suffix) = split_name(name);
    let suffix = suffix.to_lowercase();
    if !(mime.starts_with("video/") || VIDEO_SUFFIXES.contains(&suffix.as_str())) {
        let mime = if mime.is_empty() {
            "MIME tidak diketahui"
        } else {
            &mime
        };
        return Err(unavailable(format!(
            "File Drive bukan media video yang didukung ({mime})."
        )));
    }
    // The API sends 64-bit numbers as strings.
    let number = |v: &Value| {
        v.as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .or_else(|| v.as_u64())
    };
    let media = &data["videoMediaMetadata"];
    let size = number(&data["size"]);
    Ok(Source {
        platform: "google_drive",
        url: url.to_string(),
        title: Some(stem.to_string()),
        duration_seconds: number(&media["durationMillis"]).map(|ms| ms as f64 / 1000.0),
        thumbnail_url: None,
        formats: vec![FormatInfo {
            format_id: "original".into(),
            label: format!(
                "Original Drive file · {}",
                if mime.is_empty() { "video" } else { &mime }
            ),
            width: number(&media["width"]).map(|v| v as u32),
            height: number(&media["height"]).map(|v| v as u32),
            container: (!suffix.is_empty()).then(|| suffix[1..].to_string()),
            estimated_size_bytes: size,
            native_original: true,
            ..FormatInfo::default()
        }],
        message: Some("File diambil dari blob asli Drive API tanpa ekspor/re-encoding.".into()),
        filename: safe_media_filename(name),
        size_bytes: size,
        plan: Plan::Drive { file_id },
    })
}

#[allow(clippy::too_many_arguments)]
pub fn download(
    fetcher: &Fetcher,
    drive: &Drive,
    file_id: &str,
    size: Option<u64>,
    destination: &Path,
    report: &mut dyn Report,
    cancel: &CancelToken,
) -> Result<(), DownloadError> {
    let token = access_token(fetcher, drive, cancel)?;
    let url = format!(
        "{}/files/{file_id}?alt=media&supportsAllDrives=true",
        drive.api
    );
    direct::download(
        fetcher,
        &url,
        size,
        authorization(&token)?,
        destination,
        report,
        cancel,
    )
}
