//! What is installed, what runs the model, and fetching what is missing.
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    routes::AppState,
    services::{components::bin_dir, device::valid_setting, engine::CancelToken},
    views::error::ApiError,
};

type Reply<T = Json<Value>> = Result<T, ApiError>;

pub async fn status(State(state): State<AppState>) -> Json<Value> {
    let settings = &state.settings;
    let selected = settings
        .gpu()
        .and_then(|index| settings.gpus.iter().find(|g| g.index == index))
        .map_or("CPU", |g| g.name.as_str());
    Json(json!({
        "components": state.components.status(),
        "gpus": settings.gpus,
        "device": settings.device(),
        "selected": selected,
    }))
}

#[derive(Deserialize)]
struct DeviceRequest {
    device: String,
}

pub async fn device(State(state): State<AppState>, body: Bytes) -> Reply {
    let request: DeviceRequest = serde_json::from_slice(&body)
        .map_err(|e| ApiError::invalid(format!("Permintaan tidak valid: {e}")))?;
    if !valid_setting(&request.device) {
        return Err(ApiError::invalid(
            "Perangkat harus 'auto', 'cpu', atau nomor GPU.",
        ));
    }
    state
        .settings
        .set_device(&request.device)
        .map_err(|e| ApiError::internal(format!("Pengaturan tidak dapat disimpan: {e}")))?;
    Ok(status(State(state)).await)
}

/// Starts the download; the status endpoint shows how far it is.
pub async fn download(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Reply<(StatusCode, Json<Value>)> {
    if !state.components.contains(&key) {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "Komponen tidak dikenal.",
        ));
    }
    let (components, wanted) = (state.components.clone(), key.clone());
    std::thread::spawn(move || {
        // The failure is kept in the component's status.
        let _ = components.ensure(&wanted, &CancelToken::default(), &mut |_| {});
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "key": key }))))
}

/// yt-dlp replaces itself with its newest release.
pub async fn update_ytdlp(State(state): State<AppState>) -> Reply {
    let managed = bin_dir(&state.config).join("yt-dlp.exe");
    let program = if managed.is_file() {
        managed
    } else {
        state.config.ytdlp.clone()
    };
    let output = tokio::task::spawn_blocking(move || {
        let mut command = std::process::Command::new(program);
        command.arg("-U");
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        command.output()
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(|e| ApiError::internal(format!("yt-dlp tidak dapat dijalankan: {e}")))?;
    let text = String::from_utf8_lossy(if output.status.success() {
        &output.stdout
    } else {
        &output.stderr
    })
    .into_owned();
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .to_string();
    if !output.status.success() {
        return Err(ApiError::internal(format!(
            "yt-dlp tidak dapat diperbarui: {last}"
        )));
    }
    Ok(Json(json!({ "message": last })))
}
