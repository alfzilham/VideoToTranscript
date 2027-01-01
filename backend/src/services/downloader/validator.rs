//! Prove a downloaded file is a complete, decodable video.
use std::{io::Read, path::Path, process::Command, time::Duration};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::DownloadError;
use crate::services::{
    engine::CancelToken,
    process::{run, RunError},
};

fn invalid(message: impl Into<String>) -> DownloadError {
    DownloadError::new("VALIDATION_FAILED", message)
}

/// ffprobe gives numbers as strings in some places.
fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| *n >= 0.0)
}

fn frame_rate(value: &Value) -> Option<f64> {
    let (top, bottom) = value.as_str()?.split_once('/')?;
    let rate = top.parse::<f64>().ok()? / bottom.parse::<f64>().ok()?;
    (rate.is_finite() && rate > 0.0).then(|| (rate * 1000.0).round() / 1000.0)
}

/// Duration, size, codecs and bit rates of the first video and audio streams.
pub fn inspect_media(
    ffprobe: &Path,
    path: &Path,
    cancel: &CancelToken,
) -> Result<Map<String, Value>, DownloadError> {
    let mut command = Command::new(ffprobe);
    command
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(path);
    let mut output = String::new();
    let finished = run(command, cancel, Duration::from_secs(30), &mut |line| {
        output.push_str(line)
    })
    .map_err(|e| match e {
        RunError::NotFound => invalid("FFprobe tidak ditemukan di PATH."),
        RunError::Cancelled => DownloadError::cancelled(),
        RunError::TimedOut => invalid("Inspeksi media melewati batas waktu."),
        RunError::Io(error) => invalid(format!("FFprobe gagal: {error}")),
    })?;
    let data: Value = serde_json::from_str(&output).unwrap_or_default();
    let streams = data["streams"].as_array().cloned().unwrap_or_default();
    let find = |kind: &str| streams.iter().find(|s| s["codec_type"] == kind);
    let (true, Some(video)) = (finished.status.success(), find("video")) else {
        return Err(invalid("FFprobe tidak dapat membaca file video."));
    };
    let audio = find("audio");
    let format = &data["format"];
    let bit_rate = |stream: &Value| number(&stream["bit_rate"]).map(|n| n as u64);
    let size = std::fs::metadata(path)
        .map_err(|e| invalid(e.to_string()))?
        .len();
    let value = json!({
        "duration_seconds": number(&format["duration"]).or_else(|| number(&video["duration"])),
        "width": video["width"].as_u64(),
        "height": video["height"].as_u64(),
        "fps": frame_rate(&video["avg_frame_rate"]).or_else(|| frame_rate(&video["r_frame_rate"])),
        "video_codec": video["codec_name"],
        "audio_codec": audio.map(|a| a["codec_name"].clone()),
        "video_bitrate_bps": bit_rate(video),
        "audio_bitrate_bps": audio.and_then(bit_rate),
        "container": format["format_name"],
        "file_size_bytes": size,
    });
    Ok(value.as_object().cloned().unwrap_or_default())
}

pub fn validate_full_decode(
    ffmpeg: &Path,
    path: &Path,
    cancel: &CancelToken,
) -> Result<(), DownloadError> {
    let mut command = Command::new(ffmpeg);
    command
        .args(["-v", "error", "-xerror", "-nostdin", "-i"])
        .arg(path)
        .args(["-f", "null", "-"]);
    let finished =
        run(command, cancel, Duration::from_secs(7200), &mut |_| {}).map_err(|e| match e {
            RunError::NotFound => invalid("FFmpeg tidak ditemukan di PATH."),
            RunError::Cancelled => DownloadError::cancelled(),
            RunError::TimedOut => invalid("Validasi decode melewati batas waktu dua jam."),
            RunError::Io(error) => invalid(format!("Validasi decode gagal: {error}")),
        })?;
    if !finished.status.success() {
        return Err(invalid(format!(
            "Validasi full decode gagal: {}",
            finished.errors
        )));
    }
    Ok(())
}

pub fn sha256_file(path: &Path, cancel: &CancelToken) -> Result<String, DownloadError> {
    let mut file = std::fs::File::open(path).map_err(|e| invalid(e.to_string()))?;
    let (mut digest, mut buffer) = (Sha256::new(), vec![0u8; 1024 * 1024]);
    loop {
        if cancel.is_cancelled() {
            return Err(DownloadError::cancelled());
        }
        match file.read(&mut buffer).map_err(|e| invalid(e.to_string()))? {
            0 => break,
            read => digest.update(&buffer[..read]),
        }
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
