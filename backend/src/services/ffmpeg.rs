//! Convert any media to the 16 kHz mono PCM that Whisper takes.
use std::{path::Path, process::Command, time::Duration};

use super::{
    engine::CancelToken,
    process::{run, RunError},
};

const TIMEOUT: Duration = Duration::from_secs(7200);

pub fn extract_audio(
    ffmpeg: &Path,
    source: &Path,
    dest: &Path,
    clip: Option<(f64, f64)>,
    cancel: &CancelToken,
) -> Result<(), String> {
    let mut command = Command::new(ffmpeg);
    command.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
    // Seeking on the input avoids decoding everything before the clip.
    if let Some((start, _)) = clip {
        command.arg("-ss").arg(start.to_string());
    }
    command.arg("-i").arg(source);
    if let Some((start, end)) = clip {
        command.arg("-t").arg((end - start).to_string());
    }
    command
        .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
        .arg(dest);

    let done = run(command, cancel, TIMEOUT, &mut |_| {}).map_err(|error| match error {
        RunError::NotFound => "ffmpeg tidak ditemukan. Instal ffmpeg terlebih dahulu.".to_string(),
        RunError::Cancelled => "Ekstraksi audio dibatalkan.".to_string(),
        RunError::TimedOut => "Ekstraksi audio melewati batas waktu dua jam.".to_string(),
        RunError::Io(e) => format!("Ekstraksi audio gagal: {e}"),
    })?;
    let written = std::fs::metadata(dest).map_or(0, |m| m.len());
    if !done.status.success() || written == 0 {
        let detail = if done.errors.is_empty() {
            "Audio tidak ditemukan.".to_string()
        } else {
            done.errors
        };
        return Err(format!("Ekstraksi audio gagal: {detail}"));
    }
    Ok(())
}

/// Samples of a 16-bit mono WAV written by `extract_audio`.
pub fn wav_samples(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Gagal membaca audio: {e}"))?;
    let mut position = 12;
    while let Some(header) = bytes.get(position..position + 8) {
        let size = u32::from_le_bytes(header[4..8].try_into().expect("four bytes")) as usize;
        if &header[..4] == b"data" {
            let data = &bytes[position + 8
                ..bytes
                    .len()
                    .min(position.saturating_add(8).saturating_add(size))];
            return Ok(data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.0)
                .collect());
        }
        position += 8 + size + (size & 1);
    }
    Err("File audio tidak valid.".to_string())
}
