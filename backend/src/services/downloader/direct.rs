//! A plain video file behind a public URL.
use std::{io::Write, path::Path};

use percent_encoding::percent_decode_str;
use reqwest::{
    header::{HeaderMap, HeaderValue, RANGE},
    Method,
};

use super::{
    naming::{join_name, split_name},
    net::Fetcher,
    DownloadError, FormatInfo, Plan, Report, Source,
};
use crate::services::engine::CancelToken;

const VIDEO_SUFFIXES: [&str; 9] = [
    ".mp4", ".m4v", ".mov", ".mkv", ".webm", ".avi", ".mpeg", ".mpg", ".ts",
];

/// One downloadable file, also used for each Twitch rendition.
#[derive(Clone, Debug)]
pub struct Rendition {
    pub url: String,
    pub filename: String,
    pub size_bytes: Option<u64>,
}

fn decode(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

/// The last path component named by a Content-Disposition header.
fn disposition_name(header: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let value = if let Some(at) = lower.find("filename*=utf-8''") {
        header[at + 17..].split(';').next()?
    } else {
        let value = &header[lower.find("filename=")? + 9..];
        value.trim_start_matches('"').split(['"', ';']).next()?
    };
    let name = decode(value.trim());
    let name = name.rsplit(['/', '\\']).next()?.to_string();
    (!name.is_empty()).then_some(name)
}

fn known(suffix: &str) -> bool {
    VIDEO_SUFFIXES.contains(&suffix.to_ascii_lowercase().as_str())
}

fn suffix_for(content_type: &str) -> &'static str {
    match content_type {
        "video/webm" => ".webm",
        "video/quicktime" => ".mov",
        "video/x-matroska" => ".mkv",
        "video/x-msvideo" => ".avi",
        "video/mpeg" => ".mpeg",
        "video/mp2t" => ".ts",
        _ => ".mp4",
    }
}

struct Probe {
    title: Option<String>,
    rendition: Rendition,
}

fn probe(fetcher: &Fetcher, url: &str, cancel: &CancelToken) -> Result<Probe, DownloadError> {
    let mut response = fetcher.open(Method::HEAD, url, HeaderMap::new(), cancel)?;
    if matches!(response.status(), 405 | 501) {
        let mut headers = HeaderMap::new();
        headers.insert(RANGE, HeaderValue::from_static("bytes=0-0"));
        response = fetcher.open(Method::GET, url, headers, cancel)?;
    }
    if !matches!(response.status(), 200 | 206) {
        return Err(DownloadError::new(
            "SOURCE_UNAVAILABLE",
            format!(
                "Tidak dapat memeriksa URL: Sumber mengembalikan HTTP {}.",
                response.status()
            ),
        ));
    }
    let content_type = response.header("content-type").unwrap_or_default();
    let content_type = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    // `bytes 0-0/1234` carries the full size of a ranged reply.
    let size = if response.status() == 206 {
        response
            .header("content-range")
            .and_then(|v| v.rsplit('/').next()?.parse().ok())
    } else {
        response
            .header("content-length")
            .and_then(|v| v.parse().ok())
    };
    let path = decode(response.url.path());
    let suggested = response
        .header("content-disposition")
        .and_then(|h| disposition_name(&h));
    let is_video = content_type.starts_with("video/")
        || known(split_name(&path).1)
        || suggested.as_deref().is_some_and(|n| known(split_name(n).1));
    if !is_video {
        return Err(DownloadError::new(
            "UNSUPPORTED_PLATFORM",
            "URL ini tidak menunjuk ke file video langsung yang dikenali.",
        ));
    }
    let name = suggested.unwrap_or_else(|| path.rsplit('/').next().unwrap_or_default().to_string());
    let (stem, suffix) = split_name(&name);
    let suffix = if known(suffix) {
        suffix.to_lowercase()
    } else {
        suffix_for(&content_type).to_string()
    };
    Ok(Probe {
        title: (!stem.is_empty()).then(|| stem.to_string()),
        rendition: Rendition {
            url: url.to_string(),
            filename: join_name(stem, &suffix),
            size_bytes: size,
        },
    })
}

pub fn rendition(
    fetcher: &Fetcher,
    url: &str,
    cancel: &CancelToken,
) -> Result<Rendition, DownloadError> {
    Ok(probe(fetcher, url, cancel)?.rendition)
}

pub fn inspect(fetcher: &Fetcher, url: &str) -> Result<Source, DownloadError> {
    let Probe { title, rendition } = probe(fetcher, url, &CancelToken::default())?;
    Ok(Source {
        platform: "direct",
        url: url.to_string(),
        title,
        duration_seconds: None,
        thumbnail_url: None,
        formats: vec![FormatInfo {
            format_id: "original".into(),
            label: "Original file (metadata diperiksa setelah unduhan)".into(),
            estimated_size_bytes: rendition.size_bytes,
            native_original: true,
            ..FormatInfo::default()
        }],
        message: Some("Detail codec, resolusi, dan frame rate belum diketahui sampai file asli diunduh dan diperiksa.".into()),
        filename: rendition.filename,
        size_bytes: rendition.size_bytes,
        plan: Plan::Direct,
    })
}

/// Stream `url` into `output`; `done` is what was already downloaded for this job.
#[allow(clippy::too_many_arguments)]
pub fn append(
    fetcher: &Fetcher,
    url: &str,
    headers: HeaderMap,
    output: &mut impl Write,
    done: &mut u64,
    total: Option<u64>,
    report: &mut dyn Report,
    cancel: &CancelToken,
) -> Result<(), DownloadError> {
    let mut response = fetcher.open(Method::GET, url, headers, cancel)?;
    if !matches!(response.status(), 200 | 206) {
        return Err(DownloadError::failed(format!(
            "Sumber tidak lagi tersedia (HTTP {}).",
            response.status()
        )));
    }
    let expected: Option<u64> = response
        .header("content-length")
        .and_then(|v| v.parse().ok());
    let total = total.or(expected);
    let mut received = 0u64;
    while let Some(chunk) = response.chunk(cancel)? {
        output
            .write_all(&chunk)
            .map_err(|e| DownloadError::failed(e.to_string()))?;
        received += chunk.len() as u64;
        *done += chunk.len() as u64;
        report.progress(*done, total)?;
    }
    if expected.is_some_and(|e| e != received) {
        return Err(DownloadError::failed(
            "Unduhan tidak lengkap; ukuran file berbeda dari sumber.",
        ));
    }
    Ok(())
}

pub fn download(
    fetcher: &Fetcher,
    url: &str,
    size: Option<u64>,
    headers: HeaderMap,
    destination: &Path,
    report: &mut dyn Report,
    cancel: &CancelToken,
) -> Result<(), DownloadError> {
    let mut output =
        std::fs::File::create(destination).map_err(|e| DownloadError::failed(e.to_string()))?;
    let mut done = 0;
    append(
        fetcher,
        url,
        headers,
        &mut output,
        &mut done,
        size,
        report,
        cancel,
    )?;
    if done == 0 {
        return Err(DownloadError::failed(
            "Unduhan tidak lengkap; ukuran file berbeda dari sumber.",
        ));
    }
    Ok(())
}
