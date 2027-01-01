//! Twitch Clips through the official Helix downloads endpoint, with the user's own app.
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use reqwest::{
    header::{HeaderMap, HeaderValue, AUTHORIZATION},
    Method,
};
use serde_json::{json, Value};
use url::Url;

use super::{
    direct,
    naming::{clean_stem, join_name, split_name},
    net::Fetcher,
    storage::write_json,
    DownloadError, FormatInfo, Plan, Source,
};
use crate::services::engine::CancelToken;

pub const API: &str = "https://api.twitch.tv/helix";
pub const ID: &str = "https://id.twitch.tv/oauth2";

/// Tokens stay where the Python backend kept them.
pub fn secrets_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    PathBuf::from(home.unwrap_or_else(|| ".".into())).join(".video-to-transcript")
}

#[derive(Clone, Debug)]
pub struct Twitch {
    pub api: String,
    pub id: String,
    pub client_id: String,
    pub access_token: String,
    pub token_file: PathBuf,
}

impl Twitch {
    pub fn from_env() -> Self {
        let var = |name| std::env::var(name).unwrap_or_default().trim().to_string();
        let file = var("VTT_TWITCH_TOKEN_FILE");
        Self {
            api: API.into(),
            id: ID.into(),
            client_id: var("VTT_TWITCH_CLIENT_ID"),
            access_token: var("VTT_TWITCH_ACCESS_TOKEN"),
            token_file: if file.is_empty() {
                secrets_dir().join("twitch-token.json")
            } else {
                file.into()
            },
        }
    }
}

fn unavailable(message: impl Into<String>) -> DownloadError {
    DownloadError::new("SOURCE_UNAVAILABLE", message)
}

fn epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub fn clip_slug(url: &str) -> Result<String, DownloadError> {
    let bad = || {
        DownloadError::new(
            "UNSUPPORTED_PLATFORM",
            "URL Twitch harus menunjuk ke Clip yang valid.",
        )
    };
    let url = Url::parse(url.trim()).map_err(|_| bad())?;
    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();
    let slug = match url.host_str() {
        Some("clips.twitch.tv" | "www.clips.twitch.tv") => segments.first(),
        Some("twitch.tv" | "www.twitch.tv" | "m.twitch.tv") => segments
            .iter()
            .position(|s| *s == "clip")
            .and_then(|i| segments.get(i + 1)),
        _ => None,
    };
    slug.filter(|s| {
        (3..=128).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
    .map(|s| s.to_string())
    .ok_or_else(bad)
}

/// The stored access token, refreshed and saved when it is about to expire.
fn token(
    fetcher: &Fetcher,
    twitch: &Twitch,
    cancel: &CancelToken,
) -> Result<String, DownloadError> {
    const AUTHORIZE: &str = "jalankan `vtt-backend auth twitch`.";
    if !twitch.access_token.is_empty() {
        return Ok(twitch.access_token.clone());
    }
    if !twitch.token_file.is_file() {
        return Err(unavailable(format!(
            "Untuk otorisasi resmi Twitch Device Code Flow {AUTHORIZE} Atau tetapkan VTT_TWITCH_ACCESS_TOKEN."
        )));
    }
    let mut data: Value = std::fs::read(&twitch.token_file)
        .ok()
        .and_then(|d| serde_json::from_slice(&d).ok())
        .filter(Value::is_object)
        .ok_or_else(|| {
            unavailable(format!(
                "File token Twitch tidak dapat dibaca: {}",
                twitch.token_file.display()
            ))
        })?;
    if data["client_id"] != twitch.client_id.as_str() {
        return Err(unavailable(format!(
            "VTT_TWITCH_CLIENT_ID berbeda dari Client ID yang dipakai saat otorisasi; {AUTHORIZE}"
        )));
    }
    if data["expires_at"].as_f64().unwrap_or(0.0) <= epoch() + 60.0 {
        let refresh = data["refresh_token"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let failed = || unavailable(format!("Token Twitch tidak dapat diperbarui; {AUTHORIZE}"));
        if refresh.is_empty() {
            return Err(failed());
        }
        let form = [
            ("client_id", twitch.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
        ];
        let url = format!("{}/token", twitch.id);
        let response = fetcher.send(Method::POST, &url, HeaderMap::new(), Some(&form), cancel)?;
        let ok = response.status() == 200;
        let reply: Value =
            serde_json::from_slice(&response.body(64 * 1024, cancel)?).unwrap_or_default();
        let Some(access) = reply["access_token"].as_str().filter(|_| ok) else {
            return Err(failed());
        };
        data["access_token"] = json!(access);
        data["expires_at"] = json!(epoch() + reply["expires_in"].as_f64().unwrap_or(0.0));
        if let Some(next) = reply["refresh_token"].as_str() {
            data["refresh_token"] = json!(next);
        }
        write_json(&twitch.token_file, &data)
            .map_err(|e| unavailable(format!("Token Twitch tidak dapat disimpan: {e}")))?;
    }
    data["access_token"]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(String::from)
        .ok_or_else(|| {
            unavailable(format!(
                "File token Twitch tidak berisi access token; {AUTHORIZE}"
            ))
        })
}

fn get(
    fetcher: &Fetcher,
    twitch: &Twitch,
    token: &str,
    path: &str,
    params: &[(&str, &str)],
) -> Result<Vec<Value>, DownloadError> {
    let cancel = CancelToken::default();
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(params)
        .finish();
    let value = |text: &str| {
        HeaderValue::from_str(text).map_err(|_| unavailable("Token Twitch tidak valid."))
    };
    let headers = HeaderMap::from_iter([
        (
            reqwest::header::HeaderName::from_static("client-id"),
            value(&twitch.client_id)?,
        ),
        (AUTHORIZATION, value(&format!("Bearer {token}"))?),
    ]);
    let response = fetcher.open(
        Method::GET,
        &format!("{}/{path}?{query}", twitch.api),
        headers,
        &cancel,
    )?;
    let status = response.status();
    if matches!(status, 401 | 403) {
        return Err(unavailable("Twitch menolak token. Gunakan User Access Token untuk editor/broadcaster yang berwenang dengan scope editor:manage:clips atau channel:manage:clips."));
    }
    if status != 200 {
        return Err(unavailable(format!(
            "Twitch API mengembalikan HTTP {status}."
        )));
    }
    let reply: Value =
        serde_json::from_slice(&response.body(1024 * 1024, &cancel)?).unwrap_or_default();
    Ok(reply["data"].as_array().cloned().unwrap_or_default())
}

pub fn inspect(fetcher: &Fetcher, twitch: &Twitch, url: &str) -> Result<Source, DownloadError> {
    if twitch.client_id.is_empty() {
        return Err(unavailable(
            "Tetapkan VTT_TWITCH_CLIENT_ID dari aplikasi Twitch Developer terlebih dahulu.",
        ));
    }
    let cancel = CancelToken::default();
    let token = token(fetcher, twitch, &cancel)?;
    let slug = clip_slug(url)?;
    let users = get(fetcher, twitch, &token, "users", &[])?;
    let editor = users
        .first()
        .and_then(|u| u["id"].as_str())
        .ok_or_else(|| unavailable("Token Twitch tidak mengidentifikasi pengguna yang aktif."))?;
    let clips = get(fetcher, twitch, &token, "clips", &[("id", &slug)])?;
    let clip = clips.first().ok_or_else(|| {
        unavailable("Twitch tidak menemukan Clip tersebut atau pengguna ini tidak dapat mengakses metadatanya.")
    })?;
    let params = [
        ("editor_id", editor),
        (
            "broadcaster_id",
            clip["broadcaster_id"].as_str().unwrap_or_default(),
        ),
        ("clip_id", clip["id"].as_str().unwrap_or_default()),
    ];
    let downloads = get(fetcher, twitch, &token, "clips/downloads", &params)?;
    let item = downloads.first().ok_or_else(|| {
        unavailable("Twitch tidak menyediakan URL unduhan untuk Clip ini bagi pengguna yang terautentikasi.")
    })?;
    let (mut formats, mut renditions) = (Vec::new(), HashMap::new());
    for (name, label) in [
        ("landscape", "Landscape original"),
        ("portrait", "Portrait original"),
    ] {
        let Some(media) = item[format!("{name}_download_url")].as_str() else {
            continue;
        };
        let rendition = direct::rendition(fetcher, media, &cancel)?;
        let format_id = format!("twitch:{name}");
        formats.push(FormatInfo {
            format_id: format_id.clone(),
            label: format!("{label} · codec/resolusi diperiksa sesudah unduh"),
            estimated_size_bytes: rendition.size_bytes,
            native_original: true,
            ..FormatInfo::default()
        });
        renditions.insert(format_id, rendition);
    }
    let first = formats
        .first()
        .and_then(|f| renditions.get(&f.format_id))
        .ok_or_else(|| unavailable("Twitch Clip tidak memiliki rendition unduh yang tersedia."))?;
    let suffix = split_name(&first.filename).1.to_string();
    let title = clip["title"].as_str().map(String::from);
    let stem = clean_stem(title.as_deref().unwrap_or_default());
    let size_bytes = first.size_bytes;
    Ok(Source {
        platform: "twitch",
        url: url.to_string(),
        duration_seconds: clip["duration"].as_f64().filter(|d| *d > 0.0),
        thumbnail_url: clip["thumbnail_url"].as_str().map(String::from),
        title,
        formats,
        message: None,
        filename: join_name(
            if stem.is_empty() {
                "Twitch clip"
            } else {
                &stem
            },
            &suffix,
        ),
        size_bytes,
        plan: Plan::Twitch(renditions),
    })
}
