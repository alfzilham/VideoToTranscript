//! Adapters against a local HTTP server and generated media.
mod common;
mod media;
mod server;
use std::path::{Path, PathBuf};

use common::temp_dir;
use vtt_backend::{
    config::Config,
    services::{
        downloader::{
            net::Guard, system::SystemDownloader, DownloadError, Downloader, Report, Source,
        },
        engine::CancelToken,
    },
};

#[derive(Default)]
struct Log {
    last: u64,
    total: Option<u64>,
    stages: Vec<&'static str>,
}

impl Report for Log {
    fn progress(&mut self, downloaded: u64, total: Option<u64>) -> Result<(), DownloadError> {
        self.last = downloaded;
        self.total = total.or(self.total);
        Ok(())
    }
    fn stage(&mut self, stage: &'static str) {
        self.stages.push(stage);
    }
    fn stage_progress(&mut self, _percent: u8) {}
}

fn local() -> SystemDownloader {
    SystemDownloader::new(&Config::default(), Guard { allow_local: true })
}

fn download(source: &Source, dir: &Path) -> (PathBuf, Log) {
    let destination = dir.join("out.part");
    let mut log = Log::default();
    local()
        .download(
            source,
            &source.formats[0].format_id,
            &destination,
            &mut log,
            &CancelToken::default(),
        )
        .unwrap();
    (destination, log)
}

fn duration(path: &Path) -> f64 {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

#[test]
fn downloads_a_direct_file_through_a_redirect() {
    let dir = temp_dir();
    let original = std::fs::read(media::video(&dir, "My Clip.mp4")).unwrap();
    let base = server::serve(dir.clone());
    let source = local()
        .inspect(&format!("{base}/redirect/My%20Clip.mp4"))
        .unwrap();
    assert_eq!(source.platform, "direct");
    assert_eq!(source.title.as_deref(), Some("My Clip"));
    assert_eq!(source.filename, "My Clip.mp4");
    assert_eq!(source.size_bytes, Some(original.len() as u64));
    assert_eq!(source.formats[0].format_id, "original");
    let (file, log) = download(&source, &dir);
    assert_eq!(std::fs::read(file).unwrap(), original);
    assert_eq!(log.last, original.len() as u64);
}

#[test]
fn refuses_pages_that_are_not_video_and_private_hosts() {
    let dir = temp_dir();
    std::fs::write(dir.join("page.html"), "<p>hi</p>").unwrap();
    let base = server::serve(dir);
    let error = local().inspect(&format!("{base}/page.html")).unwrap_err();
    assert_eq!(
        error.message,
        "URL ini tidak menunjuk ke file video langsung yang dikenali."
    );
    let public = SystemDownloader::new(&Config::default(), Guard::public());
    let error = public.inspect("http://localhost/a.mp4").unwrap_err();
    assert_eq!(
        (error.code, error.message.as_str()),
        (
            "INVALID_URL",
            "Alamat privat atau jaringan internal tidak diizinkan."
        )
    );
}

#[test]
fn downloads_and_muxes_an_hls_stream() {
    let dir = temp_dir();
    media::video(&dir, "in.mp4");
    media::ffmpeg(
        &[
            "-i",
            "in.mp4",
            "-c",
            "copy",
            "-f",
            "hls",
            "-hls_time",
            "1",
            "-hls_playlist_type",
            "vod",
            "media.m3u8",
        ],
        &dir,
    );
    std::fs::write(
        dir.join("master.m3u8"),
        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=200000,RESOLUTION=160x90,CODECS=\"avc1.64000a,mp4a.40.2\"\nmedia.m3u8\n",
    )
    .unwrap();
    let base = server::serve(dir.clone());
    let source = local().inspect(&format!("{base}/master.m3u8")).unwrap();
    assert_eq!(source.platform, "hls_dash");
    assert_eq!(source.filename, "stream-capture.mkv");
    assert_eq!(source.formats[0].format_id, "hls:0");
    assert_eq!(source.formats[0].height, Some(90));
    assert_eq!(source.duration_seconds.map(|d| d.round()), Some(2.0));
    let (file, log) = download(&source, &dir);
    assert!((duration(&file) - 2.0).abs() < 0.3);
    // One segment's size says nothing about the whole stream.
    assert_eq!(log.total, None);
}

#[test]
fn downloads_a_dash_stream_with_separate_audio() {
    let dir = temp_dir();
    media::video(&dir, "in.mp4");
    media::ffmpeg(
        &[
            "-i",
            "in.mp4",
            "-c",
            "copy",
            "-f",
            "dash",
            "-seg_duration",
            "1",
            "manifest.mpd",
        ],
        &dir,
    );
    let base = server::serve(dir.clone());
    let source = local().inspect(&format!("{base}/manifest.mpd")).unwrap();
    assert!(source.formats[0].format_id.starts_with("dash:"));
    assert_eq!(source.formats[0].container.as_deref(), Some("matroska"));
    assert!(
        source.formats[0].label.ends_with(" + separate audio"),
        "{}",
        source.formats[0].label
    );
    let (file, _) = download(&source, &dir);
    assert!((duration(&file) - 2.0).abs() < 0.3);
}

#[test]
fn refuses_encrypted_and_live_manifests() {
    let dir = temp_dir();
    std::fs::write(
        dir.join("locked.m3u8"),
        "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST\n",
    )
    .unwrap();
    std::fs::write(dir.join("live.m3u8"), "#EXTM3U\n#EXTINF:1,\na.ts\n").unwrap();
    std::fs::write(dir.join("drm.mpd"), "<MPD type=\"static\"><Period><AdaptationSet><ContentProtection/></AdaptationSet></Period></MPD>").unwrap();
    std::fs::write(
        dir.join("bomb.mpd"),
        "<!DOCTYPE MPD [<!ENTITY a \"b\">]><MPD/>",
    )
    .unwrap();
    let base = server::serve(dir);
    for name in ["locked.m3u8", "live.m3u8", "drm.mpd", "bomb.mpd"] {
        let error = local().inspect(&format!("{base}/{name}")).unwrap_err();
        assert_eq!(error.code, "UNSUPPORTED_PLATFORM", "{name}: {error}");
    }
}
