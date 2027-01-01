//! YouTube through the yt-dlp binary (decision D2).
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use serde_json::Value;

use super::{
    naming::{clean_stem, join_name},
    DownloadError, FormatInfo, Plan, Report, Source,
};
use crate::services::{
    engine::CancelToken,
    process::{run, RunError},
};

pub struct YtDlp<'a> {
    pub program: &'a Path,
    pub ffmpeg: &'a Path,
    pub max_bytes: u64,
}

impl YtDlp<'_> {
    fn command(&self) -> Command {
        let mut command = Command::new(self.program);
        command.args(["--no-playlist", "--no-warnings", "--encoding", "utf-8"]);
        // A bare "ffmpeg" is found on PATH; a configured path is passed on.
        if self.ffmpeg.components().count() > 1 {
            command.arg("--ffmpeg-location").arg(self.ffmpeg);
        }
        command
    }
}

fn run_error(error: RunError) -> DownloadError {
    match error {
        RunError::NotFound => {
            DownloadError::failed("yt-dlp tidak ditemukan. Pasang yt-dlp terlebih dahulu.")
        }
        RunError::Cancelled => DownloadError::cancelled(),
        RunError::TimedOut => DownloadError::failed("yt-dlp melewati batas waktu."),
        RunError::Io(error) => DownloadError::failed(format!("yt-dlp gagal: {error}")),
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value[key]
        .as_str()
        .filter(|v| !v.is_empty() && *v != "none")
}

/// The formats offered for the JSON printed by `yt-dlp -J`.
pub fn parse_info(url: &str, info: &Value) -> Result<Source, DownloadError> {
    let all = info["formats"].as_array().cloned().unwrap_or_default();
    let size = |f: &Value| {
        f["filesize"]
            .as_u64()
            .or_else(|| f["filesize_approx"].as_u64())
    };
    let best_audio = all
        .iter()
        .filter(|f| text(f, "vcodec").is_none() && text(f, "acodec").is_some())
        .max_by(|a, b| {
            let rank = |f: &Value| (f["abr"].as_f64().unwrap_or(0.0), size(f).unwrap_or(0));
            rank(a)
                .partial_cmp(&rank(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    let (mut formats, mut selectors) = (Vec::new(), HashMap::new());
    for format in &all {
        let (Some(id), Some(codec)) = (text(format, "format_id"), text(format, "vcodec")) else {
            continue;
        };
        let audio = match text(format, "acodec") {
            Some(_) => None,
            None => match best_audio {
                Some(audio) => Some(audio),
                None => continue,
            },
        };
        let ext = text(format, "ext").unwrap_or("mp4");
        let container = if audio.is_some() { "mkv" } else { ext };
        let width = format["width"].as_u64().map(|v| v as u32);
        let height = format["height"].as_u64().map(|v| v as u32);
        let dimensions = match (width, height) {
            (Some(w), Some(h)) => format!("{w}×{h}"),
            _ => "Unknown dimensions".into(),
        };
        let total = size(format).unwrap_or(0) + audio.and_then(size).unwrap_or(0);
        let format_id = format!("yt:{id}");
        let selector = match audio.and_then(|a| text(a, "format_id")) {
            Some(audio) => format!("{id}+{audio}"),
            None => id.to_string(),
        };
        selectors.insert(format_id.clone(), selector);
        formats.push(FormatInfo {
            format_id,
            label: format!(
                "{dimensions} · {codec} · {}{}",
                ext.to_uppercase(),
                if audio.is_some() {
                    " + audio stream-copy"
                } else {
                    " progressive"
                }
            ),
            width,
            height,
            fps: format["fps"].as_f64(),
            video_codec: Some(codec.into()),
            video_bitrate_bps: format["tbr"]
                .as_f64()
                .filter(|b| *b > 0.0)
                .map(|b| (b * 1000.0) as u64),
            audio_codec: text(format, "acodec")
                .or_else(|| audio.and_then(|a| text(a, "acodec")))
                .map(String::from),
            container: Some(container.into()),
            estimated_size_bytes: (total > 0).then_some(total),
            native_original: true,
            ..FormatInfo::default()
        });
    }
    if formats.is_empty() {
        return Err(DownloadError::new(
            "SOURCE_UNAVAILABLE",
            "Tidak ditemukan stream video yang dapat diunduh untuk URL ini.",
        ));
    }
    formats.sort_by(|a, b| {
        let key = |f: &FormatInfo| {
            (
                f.height.unwrap_or(0),
                f.fps.unwrap_or(0.0),
                f.estimated_size_bytes.unwrap_or(0),
            )
        };
        key(b)
            .partial_cmp(&key(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let title = info["title"].as_str().map(String::from);
    let stem = clean_stem(title.as_deref().unwrap_or("YouTube video"));
    let container = formats[0].container.clone().unwrap_or_else(|| "mp4".into());
    Ok(Source {
        platform: "youtube",
        url: url.to_string(),
        title,
        duration_seconds: info["duration"].as_f64().filter(|d| *d > 0.0),
        thumbnail_url: info["thumbnail"].as_str().map(String::from),
        formats,
        message: None,
        filename: join_name(&stem, &format!(".{container}")),
        size_bytes: None,
        plan: Plan::YouTube(selectors),
    })
}

pub fn inspect(tool: &YtDlp, url: &str) -> Result<Source, DownloadError> {
    let mut command = tool.command();
    command.args(["-J", "--", url]);
    let mut output = String::new();
    let finished = run(
        command,
        &CancelToken::default(),
        Duration::from_secs(120),
        &mut |line| output.push_str(line),
    )
    .map_err(run_error)?;
    if !finished.status.success() {
        return Err(DownloadError::new(
            "SOURCE_UNAVAILABLE",
            format!("Tidak dapat memeriksa URL: {}", finished.errors),
        ));
    }
    let info = serde_json::from_str(&output).map_err(|_| {
        DownloadError::new(
            "SOURCE_UNAVAILABLE",
            "Tidak dapat memeriksa URL: jawaban yt-dlp tidak terbaca.",
        )
    })?;
    parse_info(url, &info)
}

/// Sums the bytes of the tracks yt-dlp downloads one after the other.
#[derive(Default)]
pub struct Tracks {
    finished: u64,
    current: u64,
}

impl Tracks {
    /// `line` is `VTT <downloaded> <total or NA>`.
    pub fn read(&mut self, line: &str) -> Option<(u64, Option<u64>)> {
        let mut parts = line.strip_prefix("VTT ")?.split_whitespace();
        let downloaded = parts.next()?.parse::<f64>().ok()? as u64;
        let total = parts
            .next()
            .and_then(|t| t.parse::<f64>().ok())
            .map(|t| t as u64);
        if downloaded < self.current {
            self.finished += self.current;
        }
        self.current = downloaded;
        Some((self.finished + downloaded, total.map(|t| self.finished + t)))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn download(
    tool: &YtDlp,
    url: &str,
    selector: &str,
    expected: Option<u64>,
    timeout: Duration,
    destination: &Path,
    report: &mut dyn Report,
    cancel: &CancelToken,
) -> Result<(), DownloadError> {
    let io = |e: std::io::Error| DownloadError::failed(e.to_string());
    // Inside the job folder, which is removed on failure.
    let work = destination.with_extension("tracks");
    std::fs::create_dir_all(&work).map_err(io)?;
    let mut command = tool.command();
    command
        .args([
            "--newline",
            "--progress",
            "--no-part",
            "-f",
            selector,
            "--merge-output-format",
            "mkv",
        ])
        .args(["--max-filesize", &tool.max_bytes.to_string()])
        .args([
            "--progress-template",
            "download:VTT %(progress.downloaded_bytes)s %(progress.total_bytes)s",
        ])
        .arg("-o")
        .arg(work.join("media.%(ext)s"))
        .args(["--", url]);
    let mut tracks = Tracks::default();
    let mut refused = None;
    let stop = cancel.clone();
    let finished = run(command, cancel, timeout, &mut |line| {
        if let Some((downloaded, total)) = tracks.read(line) {
            let total = expected.filter(|e| *e >= downloaded).or(total);
            if let Err(error) = report.progress(downloaded, total) {
                refused = Some(error);
                stop.cancel();
            }
        } else if line.starts_with("[Merger]") {
            report.stage("muxing");
        }
    });
    if let Some(error) = refused {
        return Err(error);
    }
    let finished = finished.map_err(run_error)?;
    if !finished.status.success() {
        return Err(DownloadError::failed(format!(
            "yt-dlp gagal: {}",
            finished.errors
        )));
    }
    let files: Vec<PathBuf> = std::fs::read_dir(&work)
        .map_err(io)?
        .flatten()
        .map(|e| e.path())
        .collect();
    let [file] = files.as_slice() else {
        return Err(DownloadError::failed(
            "yt-dlp tidak menghasilkan satu file video.",
        ));
    };
    std::fs::rename(file, destination).map_err(io)?;
    std::fs::remove_dir_all(&work).map_err(io)
}
