//! Public, unencrypted HLS and DASH video on demand, muxed without re-encoding.
use std::{collections::HashMap, path::Path, process::Command, time::Duration};

use reqwest::{header::HeaderMap, Method};
use url::Url;

use super::{direct::append, net::Fetcher, DownloadError, FormatInfo, Plan, Report, Source};
use crate::services::{
    engine::CancelToken,
    process::{run, RunError},
};

const MAX_MANIFEST: usize = 2 * 1024 * 1024;
const MAX_SEGMENTS: i64 = 20_000;

/// The files making up one rendition, initialization section first.
#[derive(Clone, Debug, Default)]
pub struct StreamChoice {
    video: Vec<String>,
    audio: Vec<String>,
    video_ext: &'static str,
    audio_ext: &'static str,
}

type Parsed = (Vec<FormatInfo>, HashMap<String, StreamChoice>, Option<f64>);

fn unsupported(message: impl Into<String>) -> DownloadError {
    DownloadError::new("UNSUPPORTED_PLATFORM", message)
}

fn text(fetcher: &Fetcher, url: &str) -> Result<(String, Url), DownloadError> {
    let cancel = CancelToken::default();
    let response = fetcher.open(Method::GET, url, HeaderMap::new(), &cancel)?;
    if !matches!(response.status(), 200 | 206) {
        return Err(DownloadError::new(
            "SOURCE_UNAVAILABLE",
            format!(
                "Tidak dapat memeriksa URL: manifest mengembalikan HTTP {}.",
                response.status()
            ),
        ));
    }
    let url = response.url.clone();
    let data = response.body(MAX_MANIFEST, &cancel)?;
    let text = String::from_utf8_lossy(&data)
        .trim_start_matches('\u{feff}')
        .to_string();
    Ok((text, url))
}

fn join(base: &Url, relative: &str) -> Result<String, DownloadError> {
    Ok(base
        .join(relative)
        .map_err(|_| unsupported("Manifest berisi URL yang tidak valid."))?
        .to_string())
}

/// `KEY=value,KEY="quoted, value"`.
fn attributes(line: &str) -> HashMap<&str, &str> {
    let mut found = HashMap::new();
    let mut rest = line.split_once(':').map_or("", |(_, r)| r);
    while let Some((key, after)) = rest.split_once('=') {
        let (value, next) = match after.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => after.split_once(',').unwrap_or((after, "")),
        };
        found.insert(key.trim_start_matches(',').trim(), value);
        rest = next.trim_start_matches(',');
    }
    found
}

fn playlist(fetcher: &Fetcher, url: &str) -> Result<(Vec<String>, Url), DownloadError> {
    let (text, url) = text(fetcher, url)?;
    if !text.trim_start().starts_with("#EXTM3U") {
        return Err(unsupported(
            "URL tidak mengembalikan manifest HLS yang valid.",
        ));
    }
    let encrypted = text.contains("#EXT-X-SESSION-KEY")
        || text
            .lines()
            .any(|l| l.starts_with("#EXT-X-KEY:") && attributes(l).get("METHOD") != Some(&"NONE"));
    if encrypted {
        return Err(unsupported(
            "HLS encryption is unsupported; DRM or encrypted media is not decrypted.",
        ));
    }
    if text.contains("#EXT-X-PART:") || text.contains("#EXT-X-BYTERANGE:") {
        return Err(unsupported(
            "Low-latency HLS and byte-range segment playlists are not supported yet.",
        ));
    }
    Ok((
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect(),
        url,
    ))
}

/// Segments, duration and file extension of one media playlist.
fn media_playlist(
    fetcher: &Fetcher,
    url: &str,
) -> Result<(Vec<String>, f64, &'static str), DownloadError> {
    let (lines, base) = playlist(fetcher, url)?;
    if lines.iter().any(|l| l.starts_with("#EXT-X-STREAM-INF")) {
        return Err(unsupported(
            "Nested HLS master playlists are not supported.",
        ));
    }
    if !lines.iter().any(|l| l == "#EXT-X-ENDLIST") {
        return Err(unsupported(
            "Live or incomplete HLS playlists are not supported; provide a complete VOD manifest.",
        ));
    }
    let (mut segments, mut duration, mut init, mut mp4) = (Vec::new(), 0.0, None, false);
    for line in &lines {
        if let Some(value) = line.strip_prefix("#EXTINF:") {
            duration += value
                .split(',')
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
        } else if line.starts_with("#EXT-X-MAP:") {
            let uri = attributes(line)
                .get("URI")
                .copied()
                .filter(|u| !u.is_empty());
            init = Some(join(
                &base,
                uri.ok_or_else(|| unsupported("HLS initialization section has no URI."))?,
            )?);
            mp4 = true;
        } else if !line.starts_with('#') {
            let segment = join(&base, line)?;
            let path = segment
                .split('?')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            mp4 |= path.ends_with(".m4s") || path.ends_with(".mp4");
            segments.push(segment);
        }
    }
    if segments.is_empty() {
        return Err(unsupported("HLS VOD manifest contains no media segments."));
    }
    if let Some(init) = init {
        segments.insert(0, init);
    }
    Ok((segments, duration, if mp4 { ".mp4" } else { ".ts" }))
}

/// Best first: height, then frame rate, then bandwidth.
fn sort(formats: &mut [FormatInfo]) {
    let key = |f: &FormatInfo| {
        (
            f.height.unwrap_or(0),
            f.fps.unwrap_or(0.0),
            f.manifest_bandwidth_bps
                .or(f.video_bitrate_bps)
                .unwrap_or(0),
        )
    };
    formats.sort_by(|a, b| {
        key(b)
            .partial_cmp(&key(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

fn label(
    kind: &str,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<f64>,
    codec: Option<&str>,
) -> String {
    let mut label = match (width, height) {
        (Some(w), Some(h)) => format!("{w}×{h}"),
        _ => kind.to_string(),
    };
    if let Some(fps) = fps {
        label += &format!(" · {fps} FPS");
    }
    if let Some(codec) = codec {
        label += &format!(" · {codec}");
    }
    label
}

fn parse_hls(fetcher: &Fetcher, url: &str) -> Result<Parsed, DownloadError> {
    let (lines, base) = playlist(fetcher, url)?;
    let mut audio_groups: HashMap<&str, Vec<HashMap<&str, &str>>> = HashMap::new();
    let mut variants = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if line.starts_with("#EXT-X-MEDIA:") {
            let a = attributes(line);
            if a.get("TYPE") == Some(&"AUDIO") && a.contains_key("URI") {
                audio_groups
                    .entry(a.get("GROUP-ID").copied().unwrap_or(""))
                    .or_default()
                    .push(a);
            }
        } else if line.starts_with("#EXT-X-STREAM-INF:") {
            let uri = lines
                .get(index + 1)
                .filter(|l| !l.starts_with('#'))
                .ok_or_else(|| {
                    unsupported("HLS master playlist has a variant without a media URI.")
                })?;
            variants.push((attributes(line), join(&base, uri)?));
        }
    }
    if variants.is_empty() {
        let (video, duration, video_ext) = media_playlist(fetcher, base.as_str())?;
        let format = FormatInfo {
            format_id: "hls:original".into(),
            label: "HLS original rendition".into(),
            native_original: true,
            ..FormatInfo::default()
        };
        let choice = StreamChoice {
            video,
            video_ext,
            ..StreamChoice::default()
        };
        return Ok((
            vec![format.clone()],
            HashMap::from([(format.format_id, choice)]),
            Some(duration),
        ));
    }
    let (mut formats, mut choices, mut duration) = (Vec::new(), HashMap::new(), None);
    for (index, (a, media_url)) in variants.into_iter().enumerate() {
        let (width, height) = a
            .get("RESOLUTION")
            .and_then(|r| r.split_once('x'))
            .map_or((None, None), |(w, h)| (w.parse().ok(), h.parse().ok()));
        let fps = a.get("FRAME-RATE").and_then(|v| v.parse::<f64>().ok());
        let bandwidth: Option<u64> = a
            .get("AVERAGE-BANDWIDTH")
            .or_else(|| a.get("BANDWIDTH"))
            .and_then(|v| v.parse().ok())
            .filter(|b| *b > 0);
        let codecs: Vec<&str> = a.get("CODECS").map_or(Vec::new(), |c| {
            c.split(',')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .collect()
        });
        let video_codec = codecs
            .iter()
            .find(|c| {
                ["avc", "vp9", "av01", "hvc", "hev"]
                    .iter()
                    .any(|k| c.to_lowercase().contains(k))
            })
            .or_else(|| codecs.first())
            .copied();
        let audio_codec = codecs.iter().find(|c| Some(**c) != video_codec).copied();
        let audio_url = match a.get("AUDIO").and_then(|g| audio_groups.get(g)) {
            Some(group) => {
                let best = group
                    .iter()
                    .find(|x| x.get("DEFAULT") == Some(&"YES"))
                    .unwrap_or(&group[0]);
                Some(join(&base, best["URI"])?)
            }
            None => None,
        };
        let mut name = label("HLS", width, height, fps, video_codec);
        if let Some(bandwidth) = bandwidth {
            name += &format!(" · manifest {} kbps", bandwidth / 1000);
        }
        if audio_url.is_some() {
            name += " + alternate audio";
        }
        let (video, seconds, video_ext) = media_playlist(fetcher, &media_url)?;
        let mut choice = StreamChoice {
            video,
            video_ext,
            ..StreamChoice::default()
        };
        if let Some(audio_url) = audio_url {
            (choice.audio, _, choice.audio_ext) = media_playlist(fetcher, &audio_url)?;
        }
        duration.get_or_insert(seconds);
        let format_id = format!("hls:{index}");
        choices.insert(format_id.clone(), choice);
        formats.push(FormatInfo {
            format_id,
            label: name,
            width,
            height,
            fps,
            video_codec: video_codec.map(String::from),
            manifest_bandwidth_bps: bandwidth,
            audio_codec: audio_codec.map(String::from),
            native_original: true,
            ..FormatInfo::default()
        });
    }
    sort(&mut formats);
    Ok((formats, choices, duration))
}

mod dash;

impl StreamChoice {
    fn tracks(&self) -> impl Iterator<Item = (&[String], &'static str, &'static str)> {
        [
            (&self.video, "video", self.video_ext),
            (&self.audio, "audio", self.audio_ext),
        ]
        .into_iter()
        .filter(|(urls, ..)| !urls.is_empty())
        .map(|(urls, name, ext)| (urls.as_slice(), name, ext))
    }
}

pub fn inspect(fetcher: &Fetcher, url: &str) -> Result<Source, DownloadError> {
    let path = fetcher.guard().check(url)?.path().to_lowercase();
    let (formats, choices, duration) = if path.ends_with(".m3u8") {
        parse_hls(fetcher, url)?
    } else if path.ends_with(".mpd") || path.contains("manifest(format=mpd") {
        let (text, base) = text(fetcher, url)?;
        dash::parse(&text, base)?
    } else {
        return Err(unsupported("Manifest harus berakhiran .m3u8 atau .mpd."));
    };
    if formats.is_empty() {
        return Err(unsupported(
            "Manifest tidak menyediakan rendition media yang didukung.",
        ));
    }
    Ok(Source {
        platform: "hls_dash",
        url: url.to_string(),
        title: None,
        duration_seconds: duration,
        thumbnail_url: None,
        formats,
        message: None,
        filename: "stream-capture.mkv".into(),
        size_bytes: None,
        plan: Plan::Manifest(choices),
    })
}

/// A stream is many files; the size of one says nothing about the total.
struct UnknownTotal<'a>(&'a mut dyn Report);

impl Report for UnknownTotal<'_> {
    fn progress(&mut self, downloaded: u64, _segment: Option<u64>) -> Result<(), DownloadError> {
        self.0.progress(downloaded, None)
    }
    fn stage(&mut self, stage: &'static str) {
        self.0.stage(stage);
    }
    fn stage_progress(&mut self, percent: u8) {
        self.0.stage_progress(percent);
    }
}

pub fn download(
    fetcher: &Fetcher,
    ffmpeg: &Path,
    timeout: Duration,
    choice: &StreamChoice,
    destination: &Path,
    report: &mut dyn Report,
    cancel: &CancelToken,
) -> Result<(), DownloadError> {
    let io = |e: std::io::Error| DownloadError::failed(e.to_string());
    // The job folder is removed on failure, and this folder with it.
    let work = destination.with_extension("tracks");
    std::fs::create_dir_all(&work).map_err(io)?;
    let mut command = Command::new(ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    let (mut done, mut inputs) = (0, 0);
    for (urls, name, ext) in choice.tracks() {
        let path = work.join(format!("{name}{ext}"));
        let mut output = std::fs::File::create(&path).map_err(io)?;
        for url in urls {
            let report = &mut UnknownTotal(&mut *report);
            append(
                fetcher,
                url,
                HeaderMap::new(),
                &mut output,
                &mut done,
                None,
                report,
                cancel,
            )?;
        }
        command.arg("-i").arg(path);
        inputs += 1;
    }
    report.stage("muxing");
    command.args([
        "-map",
        "0:v?",
        "-map",
        if inputs > 1 { "1:a?" } else { "0:a?" },
    ]);
    command
        .args(["-c", "copy", "-f", "matroska"])
        .arg(destination);
    let finished = run(command, cancel, timeout, &mut |_| {}).map_err(|e| match e {
        RunError::NotFound => DownloadError::failed("FFmpeg dibutuhkan untuk mux stream-copy."),
        RunError::Cancelled => DownloadError::cancelled(),
        RunError::TimedOut => DownloadError::failed(format!(
            "Mux FFmpeg melewati batas {} detik.",
            timeout.as_secs()
        )),
        RunError::Io(error) => io(error),
    })?;
    if !finished.status.success() {
        return Err(DownloadError::failed(format!(
            "FFmpeg stream-copy merge gagal: {}",
            finished.errors
        )));
    }
    std::fs::remove_dir_all(&work).map_err(io)
}
