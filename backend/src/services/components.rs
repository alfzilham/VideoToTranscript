//! Programs and models fetched on first need, each pinned to a checksum.
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, MutexGuard},
};

use reqwest::{header::HeaderMap, Method};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{downloader::net::Fetcher, engine::CancelToken};
use crate::config::Config;

#[derive(Clone, Debug)]
pub struct Component {
    pub key: String,
    pub label: String,
    /// All must exist for the component to be present.
    pub files: Vec<PathBuf>,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    /// Files to take out of the download when it is a zip, in the order of `files`.
    pub entries: Vec<String>,
    /// A program that may already be installed on the system.
    pub program: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub key: String,
    pub label: String,
    pub size: u64,
    pub present: bool,
    /// Percent, while downloading.
    pub progress: Option<u8>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Download {
    progress: Option<u8>,
    error: Option<String>,
    /// Held while downloading, so that two jobs do not fetch the same file.
    busy: Arc<Mutex<()>>,
}

pub struct Components {
    dir: PathBuf,
    list: Vec<Component>,
    fetcher: Fetcher,
    downloads: Mutex<HashMap<String, Download>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn on_path(program: &str) -> bool {
    let name = if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_string()
    };
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(&name).is_file()))
}

/// Where downloaded programs go; put it on `PATH`.
pub fn bin_dir(config: &Config) -> PathBuf {
    config.data_dir.join("components").join("bin")
}

/// What this version of the app was tested with.
pub fn catalogue(config: &Config) -> Vec<Component> {
    let bin = bin_dir(config);
    let program = |name: &str| bin.join(format!("{name}.exe"));
    let model =
        |key: &str, label: &str, file: &str, repo: &str, sha256: &str, size: u64| Component {
            key: key.into(),
            label: label.into(),
            files: vec![config.models_dir.join(file)],
            url: format!("https://huggingface.co/{repo}/{file}"),
            sha256: sha256.into(),
            size,
            entries: Vec::new(),
            program: None,
        };
    const WHISPER: &str = "ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1";
    vec![
        Component {
            key: "ffmpeg".into(),
            label: "FFmpeg".into(),
            files: vec![program("ffmpeg"), program("ffprobe")],
            url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip".into(),
            sha256: "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd".into(),
            size: 119_467_219,
            entries: vec!["ffmpeg-9.1-essentials_build/bin/ffmpeg.exe".into(), "ffmpeg-9.1-essentials_build/bin/ffprobe.exe".into()],
            program: Some("ffmpeg".into()),
        },
        Component {
            key: "yt-dlp".into(),
            label: "yt-dlp".into(),
            files: vec![program("yt-dlp")],
            url: "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe".into(),
            sha256: "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6".into(),
            size: 23_676_803,
            entries: Vec::new(),
            program: Some("yt-dlp".into()),
        },
        Component {
            key: "deno".into(),
            label: "Deno (dibutuhkan yt-dlp)".into(),
            files: vec![program("deno")],
            url: "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip".into(),
            sha256: "a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d".into(),
            size: 44_231_544,
            entries: vec!["deno.exe".into()],
            program: Some("deno".into()),
        },
        model("model-small", "Model small", "ggml-small.bin", WHISPER, "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b", 487_601_967),
        model("model-medium", "Model medium", "ggml-medium.bin", WHISPER, "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208", 1_533_763_059),
        model(
            "model-vad",
            "Model pendeteksi suara (VAD)",
            "ggml-silero-v5.1.2.bin",
            "ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b",
            "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf",
            885_098,
        ),
    ]
}

impl Components {
    pub fn new(dir: PathBuf, list: Vec<Component>, fetcher: Fetcher) -> Self {
        Self {
            dir,
            list,
            fetcher,
            downloads: Mutex::default(),
        }
    }

    pub fn contains(&self, key: &str) -> bool {
        self.list.iter().any(|c| c.key == key)
    }

    fn installed(component: &Component) -> bool {
        component.files.iter().all(|f| f.is_file())
            || component.program.as_deref().is_some_and(on_path)
    }

    /// True for unknown keys, so that a custom setup is never blocked.
    pub fn present(&self, key: &str) -> bool {
        self.list
            .iter()
            .find(|c| c.key == key)
            .is_none_or(Self::installed)
    }

    pub fn status(&self) -> Vec<Status> {
        let downloads = lock(&self.downloads);
        self.list
            .iter()
            .map(|c| {
                let download = downloads.get(&c.key);
                Status {
                    key: c.key.clone(),
                    label: c.label.clone(),
                    size: c.size,
                    present: Self::installed(c),
                    progress: download.and_then(|d| d.progress),
                    error: download.and_then(|d| d.error.clone()),
                }
            })
            .collect()
    }

    /// Download the component unless it is there. `progress` gets percentages.
    pub fn ensure(
        &self,
        key: &str,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(u8),
    ) -> Result<(), String> {
        let Some(component) = self.list.iter().find(|c| c.key == key) else {
            return Ok(());
        };
        if Self::installed(component) {
            return Ok(());
        }
        let busy = lock(&self.downloads)
            .entry(component.key.clone())
            .or_default()
            .busy
            .clone();
        let _turn = lock(&busy);
        // Another job may have fetched it while this one waited.
        if Self::installed(component) {
            return Ok(());
        }
        let result = self.fetch(component, cancel, &mut |percent| {
            if let Some(download) = lock(&self.downloads).get_mut(&component.key) {
                download.progress = Some(percent);
            }
            progress(percent);
        });
        let result = result.map_err(|e| format!("Gagal mengunduh {}: {e}", component.label));
        if let Some(download) = lock(&self.downloads).get_mut(&component.key) {
            download.progress = None;
            download.error = result.clone().err();
        }
        result
    }

    fn fetch(
        &self,
        component: &Component,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(u8),
    ) -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        std::fs::create_dir_all(&self.dir).map_err(io)?;
        let free = fs4::available_space(&self.dir).unwrap_or(u64::MAX);
        if free
            < component
                .size
                .saturating_mul(if component.entries.is_empty() { 1 } else { 4 })
        {
            return Err("ruang disk tidak cukup".into());
        }
        let partial = self.dir.join(format!("{}.part", component.key));
        let result = self
            .download(component, &partial, cancel, progress)
            .and_then(|()| self.install(component, &partial));
        // Nothing half-done is kept.
        let _ = std::fs::remove_file(&partial);
        result
    }

    fn download(
        &self,
        component: &Component,
        partial: &Path,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(u8),
    ) -> Result<(), String> {
        let mut response = self
            .fetcher
            .open(Method::GET, &component.url, HeaderMap::new(), cancel)
            .map_err(|e| e.message)?;
        if response.status() != 200 {
            return Err(format!("HTTP {}", response.status()));
        }
        let mut file = std::fs::File::create(partial).map_err(|e| e.to_string())?;
        let (mut digest, mut received, mut shown) = (Sha256::new(), 0u64, 0u8);
        while let Some(chunk) = response.chunk(cancel).map_err(|e| e.message)? {
            received += chunk.len() as u64;
            if received > component.size {
                return Err("file lebih besar dari yang diharapkan".into());
            }
            digest.update(&chunk);
            file.write_all(&chunk).map_err(|e| e.to_string())?;
            let percent = (received * 100 / component.size.max(1)).min(99) as u8;
            if percent != shown {
                shown = percent;
                progress(percent);
            }
        }
        let actual: String = digest
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if actual != component.sha256 {
            return Err("checksum tidak cocok; file rusak atau telah diubah".into());
        }
        progress(100);
        Ok(())
    }

    fn install(&self, component: &Component, partial: &Path) -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        for file in &component.files {
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
        }
        if component.entries.is_empty() {
            return std::fs::rename(partial, &component.files[0]).map_err(io);
        }
        let unpack = self.dir.join(format!("{}.unpack", component.key));
        std::fs::create_dir_all(&unpack).map_err(io)?;
        // Windows ships a tar that reads zip files.
        let tar = std::env::var_os("SystemRoot").map_or_else(
            || PathBuf::from("tar"),
            |root| PathBuf::from(root).join("System32").join("tar.exe"),
        );
        let mut command = Command::new(tar);
        command
            .arg("-xf")
            .arg(partial)
            .arg("-C")
            .arg(&unpack)
            .args(&component.entries);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let result = command.status().map_err(io).and_then(|status| {
            if !status.success() {
                return Err("arsip tidak dapat diekstrak".to_string());
            }
            for (entry, target) in component.entries.iter().zip(&component.files) {
                std::fs::rename(unpack.join(entry), target).map_err(io)?;
            }
            Ok(())
        });
        let _ = std::fs::remove_dir_all(&unpack);
        result
    }
}
