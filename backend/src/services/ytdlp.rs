//! Download the audio of one video with the yt-dlp program.
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use super::{
    engine::{CancelToken, Progress},
    formatter::Segment,
    process::{run, RunError},
    subtitles::{choose_track, parse_json3},
};

const TIMEOUT: Duration = Duration::from_secs(4 * 3600);
const TOO_LARGE: &str = "File video melebihi batas ukuran yang diizinkan.";

#[derive(Debug, PartialEq)]
pub enum Line {
    /// Overall job progress, 2..=28.
    Progress(u8),
    Title(String),
    TooLarge,
}

pub fn parse_line(line: &str) -> Option<Line> {
    if let Some(rest) = line.strip_prefix("VTT_PROGRESS ") {
        let values: Vec<Option<f64>> = rest.split_whitespace().map(|v| v.parse().ok()).collect();
        let current = values.first().copied().flatten()?;
        let total = values
            .iter()
            .skip(1)
            .copied()
            .flatten()
            .find(|t| *t > 0.0)?;
        return Some(Line::Progress(
            (2.0 + current / total * 26.0).clamp(2.0, 28.0) as u8,
        ));
    }
    if let Some(title) = line.strip_prefix("VTT_TITLE ") {
        return Some(Line::Title(title.to_string()));
    }
    line.contains("larger than max-filesize")
        .then_some(Line::TooLarge)
}

/// The chosen subtitle track with the title, or `None` when there is none to use.
/// A failure here also means `None`: listening to the video reports the real problem.
pub fn fetch_subtitles(
    ytdlp: &Path,
    url: &str,
    dir: &Path,
    language: Option<&str>,
    cancel: &CancelToken,
) -> Result<Option<(Vec<Segment>, String)>, String> {
    let base = || {
        let mut command = Command::new(ytdlp);
        command.args([
            "--no-playlist",
            "--no-warnings",
            "--encoding",
            "utf-8",
            "--socket-timeout",
            "30",
        ]);
        command
    };
    let quick = Duration::from_secs(120);
    let mut listing = base();
    listing.args(["-J", "--", url]);
    let mut json = String::new();
    let listed = run(listing, cancel, quick, &mut |line| json.push_str(line));
    let info: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    let (Ok(_), Some(track)) = (listed, choose_track(&info, language)) else {
        return Ok(None);
    };
    let mut command = base();
    command
        .arg("--skip-download")
        .arg(if track.automatic {
            "--write-auto-subs"
        } else {
            "--write-subs"
        })
        .args(["--sub-langs", &track.language, "--sub-format", "json3"])
        .arg("-P")
        .arg(dir)
        .args(["-o", "subs.%(ext)s", "--", url]);
    if run(command, cancel, quick, &mut |_| {}).is_err() {
        return Ok(None);
    }
    let file = dir.join(format!("subs.{}.json3", track.language));
    let Some(segments) = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| parse_json3(&text).ok())
    else {
        return Ok(None);
    };
    let title = info["title"]
        .as_str()
        .unwrap_or("youtube-video")
        .to_string();
    Ok(Some((segments, title)))
}

pub fn fetch_audio(
    ytdlp: &Path,
    url: &str,
    dir: &Path,
    max_bytes: u64,
    cancel: &CancelToken,
    progress: &Progress,
) -> Result<(PathBuf, String), String> {
    let mut command = Command::new(ytdlp);
    command
        .args(["--no-playlist", "--no-simulate", "--newline", "--progress", "--no-warnings"])
        .args(["--encoding", "utf-8", "-f", "bestaudio/best"])
        .args(["--socket-timeout", "30", "--retries", "3", "--fragment-retries", "3"])
        .args(["--max-filesize", &max_bytes.to_string()])
        .args(["--progress-template", "download:VTT_PROGRESS %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s"])
        .args(["--print", "before_dl:VTT_TITLE %(title)s"])
        .arg("-P")
        .arg(dir)
        .args(["-o", "source.%(ext)s", "--", url]);

    let (mut title, mut too_large) = (String::new(), false);
    let done = run(
        command,
        cancel,
        TIMEOUT,
        &mut |line| match parse_line(line) {
            Some(Line::Progress(value)) => progress(value),
            Some(Line::Title(value)) => title = value,
            Some(Line::TooLarge) => too_large = true,
            None => {}
        },
    )
    .map_err(|error| match error {
        RunError::NotFound => "yt-dlp tidak ditemukan. Instal yt-dlp terlebih dahulu.".to_string(),
        RunError::Cancelled => "Unduhan YouTube dibatalkan.".to_string(),
        RunError::TimedOut => "Unduhan YouTube melewati batas waktu.".to_string(),
        RunError::Io(e) => format!("Video tidak dapat diakses: {e}"),
    })?;

    if too_large {
        return Err(TOO_LARGE.to_string());
    }
    if !done.status.success() {
        return Err(format!("Video tidak dapat diakses: {}", done.errors));
    }
    let media = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .find(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("source.")
                && ![".part", ".ytdl", ".temp"]
                    .iter()
                    .any(|s| name.ends_with(s))
        })
        .ok_or("File audio YouTube tidak berhasil diunduh.")?;
    if std::fs::metadata(&media).map_or(0, |m| m.len()) > max_bytes {
        return Err(TOO_LARGE.to_string());
    }
    let title = if title.is_empty() {
        "youtube-video".to_string()
    } else {
        title
    };
    Ok((media, title))
}
