//! Settings from environment variables, with defaults for a local install.
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub max_upload_bytes: u64,
    /// Origins besides this server's own that a browser may call from (frontend dev server).
    pub origins: Vec<String>,
    pub database: PathBuf,
    pub models_dir: PathBuf,
    /// Parent of the per-job work folders.
    pub work_root: PathBuf,
    pub ffmpeg: PathBuf,
    pub ytdlp: PathBuf,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn data_dir() -> PathBuf {
    var("VTT_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| {
        let home = var("USERPROFILE")
            .or_else(|| var("HOME"))
            .unwrap_or_else(|| ".".into());
        PathBuf::from(home).join(".video-to-transcript")
    })
}

impl Default for Config {
    fn default() -> Self {
        let data = data_dir();
        Self {
            port: 8000,
            max_upload_bytes: 2 * 1024 * 1024 * 1024,
            origins: vec![
                "http://localhost:3000".into(),
                "http://127.0.0.1:3000".into(),
            ],
            database: data.join("job-state-v2.sqlite3"),
            models_dir: data.join("models"),
            work_root: std::env::temp_dir(),
            ffmpeg: "ffmpeg".into(),
            ytdlp: "yt-dlp".into(),
        }
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let mut config = Self::default();
        if let Some(value) = var("VTT_PORT") {
            config.port = value
                .parse()
                .map_err(|_| "VTT_PORT harus berupa nomor port.")?;
        }
        if let Some(value) = var("VTT_MAX_UPLOAD_BYTES") {
            config.max_upload_bytes = value
                .parse()
                .ok()
                .filter(|n| *n > 0)
                .ok_or("VTT_MAX_UPLOAD_BYTES harus lebih besar dari nol")?;
        }
        if let Some(value) = var("VTT_FRONTEND_ORIGINS") {
            config.origins = value
                .split(',')
                .map(str::trim)
                .filter(|o| !o.is_empty())
                .map(String::from)
                .collect();
        }
        if let Some(value) = var("VTT_JOB_STATE_DB") {
            config.database = value.into();
        }
        if let Some(value) = var("VTT_MODELS_DIR") {
            config.models_dir = value.into();
        }
        if let Some(value) = var("VTT_FFMPEG") {
            config.ffmpeg = value.into();
        }
        if let Some(value) = var("VTT_YTDLP") {
            config.ytdlp = value.into();
        }
        Ok(config)
    }
}
