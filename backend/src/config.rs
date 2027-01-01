//! Settings from environment variables, with defaults for a local install.
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    /// Settings, models, downloaded programs and the job database.
    pub data_dir: PathBuf,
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
    pub ffprobe: PathBuf,
    /// The built web pages.
    pub frontend_dir: PathBuf,
    /// Finished downloads: `<date>/<job_id>/`, plus job records in `.jobs/`.
    pub download_dir: PathBuf,
    pub download_max_bytes: u64,
    pub inspection_ttl: std::time::Duration,
    /// Finished transcripts and downloads older than this are deleted at start; 0 keeps them.
    pub retention_days: u64,
    pub mux_timeout: std::time::Duration,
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

/// The folder of the program when it was unpacked from the Windows package.
pub fn packaged_dir() -> Option<PathBuf> {
    let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
    folder
        .join("frontend")
        .join("dist")
        .is_dir()
        .then_some(folder)
}

/// Pages and downloads sit next to a packaged program, else in the working directory.
fn base_dir() -> PathBuf {
    packaged_dir().unwrap_or_default()
}

impl Default for Config {
    fn default() -> Self {
        let data = data_dir();
        let base = base_dir();
        Self {
            data_dir: data.clone(),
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
            ffprobe: "ffprobe".into(),
            frontend_dir: base.join("frontend").join("dist"),
            download_dir: base.join("downloads"),
            download_max_bytes: 10 * 1024 * 1024 * 1024,
            inspection_ttl: std::time::Duration::from_secs(900),
            retention_days: 0,
            mux_timeout: std::time::Duration::from_secs(3600),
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
        if let Some(value) = var("VTT_FRONTEND_DIR") {
            config.frontend_dir = value.into();
        }
        if let Some(value) = var("VTT_FFPROBE") {
            config.ffprobe = value.into();
        }
        if let Some(value) = var("VTT_DOWNLOAD_DIR") {
            config.download_dir = value.into();
        }
        if let Some(value) = var("VTT_DOWNLOAD_MAX_BYTES") {
            config.download_max_bytes = value
                .parse()
                .ok()
                .filter(|n| *n > 0)
                .ok_or("VTT_DOWNLOAD_MAX_BYTES harus lebih besar dari nol")?;
        }
        let seconds = |name| var(name).and_then(|v| v.parse::<u64>().ok());
        if let Some(value) = seconds("VTT_DOWNLOAD_INSPECTION_TTL") {
            config.inspection_ttl = std::time::Duration::from_secs(value.max(30));
        }
        if let Some(value) = seconds("VTT_YOUTUBE_MUX_TIMEOUT_SECONDS") {
            config.mux_timeout = std::time::Duration::from_secs(value.max(1));
        }
        if let Some(value) = var("VTT_RETENTION_DAYS") {
            config.retention_days = value
                .parse()
                .map_err(|_| "VTT_RETENTION_DAYS harus berupa angka.")?;
        }
        Ok(config)
    }
}
