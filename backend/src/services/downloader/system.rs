//! Picks the adapter for a URL and gives each chosen format its file name and size.
use std::path::Path;

use reqwest::header::HeaderMap;
use url::Url;

use super::{
    direct,
    drive::{self, Drive},
    manifest,
    naming::{join_name, split_name},
    net::{Fetcher, Guard},
    twitch::{self, Twitch},
    youtube::{self, YtDlp},
    DownloadError, Downloader, Plan, Report, Source,
};
use crate::{config::Config, services::engine::CancelToken};

/// The platform named by the host and path; the URL must already be valid HTTP(S).
pub fn platform(url: &Url) -> &'static str {
    let host = url
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_lowercase();
    let is = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    let path = url.path().to_lowercase();
    if is("youtube.com") || host == "youtu.be" {
        "youtube"
    } else if is("twitch.tv") {
        "twitch"
    } else if is("whop.com") {
        "whop"
    } else if is("drive.google.com") || host == "docs.google.com" {
        "google_drive"
    } else if path.ends_with(".m3u8")
        || path.ends_with(".mpd")
        || path.contains("manifest(format=mpd")
    {
        "hls_dash"
    } else {
        "direct"
    }
}

/// The name and size the chosen format will really have (a non-best YouTube
/// format is not necessarily in the container of the best one).
pub fn select(source: &mut Source, format_id: &str) {
    match &source.plan {
        Plan::YouTube(_) => {
            let container = source
                .formats
                .iter()
                .find(|f| f.format_id == format_id)
                .and_then(|f| f.container.clone());
            if let Some(container) = container {
                let stem = split_name(&source.filename).0.to_string();
                source.filename = join_name(&stem, &format!(".{container}"));
            }
        }
        Plan::Twitch(renditions) => {
            if let Some(rendition) = renditions.get(format_id) {
                let stem = split_name(&source.filename).0.to_string();
                source.size_bytes = rendition.size_bytes;
                source.filename = join_name(&stem, split_name(&rendition.filename).1);
            }
        }
        _ => {}
    }
}

pub struct SystemDownloader {
    config: Config,
    fetcher: Fetcher,
    drive: Drive,
    twitch: Twitch,
}

impl SystemDownloader {
    pub fn new(config: &Config, guard: Guard) -> Self {
        Self {
            config: config.clone(),
            fetcher: Fetcher::new(guard),
            drive: Drive::from_env(),
            twitch: Twitch::from_env(),
        }
    }

    fn ytdlp(&self) -> YtDlp<'_> {
        YtDlp {
            program: &self.config.ytdlp,
            ffmpeg: &self.config.ffmpeg,
            max_bytes: self.config.download_max_bytes,
        }
    }
}

impl Downloader for SystemDownloader {
    fn inspect(&self, url: &str) -> Result<Source, DownloadError> {
        let parsed = self.fetcher.guard().check(url)?;
        match platform(&parsed) {
            "youtube" => youtube::inspect(&self.ytdlp(), parsed.as_str()),
            "twitch" => twitch::inspect(&self.fetcher, &self.twitch, url),
            "google_drive" => drive::inspect(&self.fetcher, &self.drive, url),
            "hls_dash" => manifest::inspect(&self.fetcher, url),
            "direct" => direct::inspect(&self.fetcher, url),
            other => Err(DownloadError::new(
                "UNSUPPORTED_PLATFORM",
                format!("Sumber {other} belum didukung."),
            )),
        }
    }

    fn download(
        &self,
        source: &Source,
        format_id: &str,
        destination: &Path,
        report: &mut dyn Report,
        cancel: &CancelToken,
    ) -> Result<(), DownloadError> {
        let gone = || {
            DownloadError::failed("Pilihan kualitas sudah tidak tersedia. Periksa ulang sumber.")
        };
        let fetcher = &self.fetcher;
        match &source.plan {
            Plan::Direct => direct::download(
                fetcher,
                &source.url,
                source.size_bytes,
                HeaderMap::new(),
                destination,
                report,
                cancel,
            ),
            Plan::Manifest(choices) => {
                let choice = choices.get(format_id).ok_or_else(gone)?;
                manifest::download(
                    fetcher,
                    &self.config.ffmpeg,
                    self.config.mux_timeout,
                    choice,
                    destination,
                    report,
                    cancel,
                )
            }
            Plan::YouTube(selectors) => {
                let selector = selectors.get(format_id).ok_or_else(gone)?;
                let expected = source
                    .formats
                    .iter()
                    .find(|f| f.format_id == format_id)
                    .and_then(|f| f.estimated_size_bytes);
                // Long videos on slow lines take hours; cancel still works at any time.
                let timeout = std::time::Duration::from_secs(12 * 3600);
                youtube::download(
                    &self.ytdlp(),
                    &source.url,
                    selector,
                    expected,
                    timeout,
                    destination,
                    report,
                    cancel,
                )
            }
            Plan::Drive { file_id } => drive::download(
                fetcher,
                &self.drive,
                file_id,
                source.size_bytes,
                destination,
                report,
                cancel,
            ),
            Plan::Twitch(renditions) => {
                let rendition = renditions.get(format_id).ok_or_else(gone)?;
                direct::download(
                    fetcher,
                    &rendition.url,
                    rendition.size_bytes,
                    HeaderMap::new(),
                    destination,
                    report,
                    cancel,
                )
            }
        }
    }
}
