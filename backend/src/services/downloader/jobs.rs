//! The download queue: one job at a time, each record persisted in `.jobs/`.
use std::{
    collections::{HashMap, VecDeque},
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::{
    naming::safe_media_filename,
    storage::{write_json, Library},
    validator::{inspect_media, sha256_file, validate_full_decode},
    DownloadError, Downloader, Report, Source,
};
use crate::{config::Config, services::engine::CancelToken};

const MIB: u64 = 1024 * 1024;
const TERMINAL: [&str; 4] = ["done", "error", "cancelled", "interrupted"];

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// `YYYY-MM-DD` and the ISO 8601 time, both in UTC.
fn utc(seconds: f64) -> (String, String) {
    let total = seconds as i64;
    // Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
    let z = total.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let rest = total.rem_euclid(86_400);
    let date = format!("{year:04}-{month:02}-{day:02}");
    let time = format!(
        "{date}T{:02}:{:02}:{:02}.{:06}+00:00",
        rest / 3600,
        rest / 60 % 60,
        rest % 60,
        (seconds.fract() * 1e6) as u32
    );
    (date, time)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    job_id: String,
    status: String,
    stage: String,
    progress: Option<u8>,
    stage_progress: Option<u8>,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    speed_bytes_per_second: Option<u64>,
    eta_seconds: Option<u64>,
    error_code: Option<String>,
    error_message: Option<String>,
    created_at: f64,
    updated_at: f64,
}

impl Record {
    fn finish(&mut self, status: &str, error: Option<&DownloadError>) {
        self.status = status.into();
        self.stage = status.into();
        self.stage_progress = None;
        self.speed_bytes_per_second = None;
        self.eta_seconds = (status == "done").then_some(0);
        self.progress = match status {
            "done" => Some(100),
            "error" => self.progress,
            _ => None,
        };
        self.error_code = error.map(|e| e.code.to_string());
        self.error_message = error.map(|e| e.message.clone());
        self.updated_at = now();
    }
}

struct Pending {
    id: String,
    source: Source,
    format_id: String,
}

#[derive(Default)]
struct State {
    records: HashMap<String, Record>,
    queue: VecDeque<Pending>,
    active: Option<(String, CancelToken)>,
}

impl State {
    /// 0 for the running job, 1.. while waiting.
    fn position(&self, id: &str) -> Option<usize> {
        if self.active.as_ref().is_some_and(|(active, _)| active == id) {
            return Some(0);
        }
        self.queue.iter().position(|p| p.id == id).map(|i| i + 1)
    }

    fn public(&self, record: &Record) -> Value {
        let mut value = serde_json::to_value(record).unwrap_or_default();
        value["queue_position"] = json!(self.position(&record.job_id));
        value["worker_available"] = json!(self.active.is_none());
        value
    }
}

struct Inner {
    state: Mutex<State>,
    wake: Condvar,
    library: Library,
    downloader: Arc<dyn Downloader>,
    config: Config,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn persist(&self, record: &Record) {
        let folder = self.library.root().join(".jobs");
        let saved = std::fs::create_dir_all(&folder).and_then(|()| {
            let value = serde_json::to_value(record)?;
            write_json(&folder.join(format!("{}.json", record.job_id)), &value)
        });
        if let Err(error) = saved {
            eprintln!("could not save download job {}: {error}", record.job_id);
        }
    }

    fn update(&self, id: &str, change: impl FnOnce(&mut Record)) {
        let mut state = self.state();
        if let Some(record) = state.records.get_mut(id) {
            change(record);
            record.updated_at = now();
            self.persist(record);
        }
    }

    /// Records left by an earlier run; unfinished ones can no longer finish.
    fn recover(&self) {
        let folder = self.library.root().join(".jobs");
        let mut state = self.state();
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.path().extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Some(mut record) = std::fs::read(entry.path())
                .ok()
                .and_then(|data| serde_json::from_slice::<Record>(&data).ok())
            else {
                continue;
            };
            if !TERMINAL.contains(&record.status.as_str()) {
                let error = DownloadError::new(
                    "BACKEND_RESTARTED",
                    "Backend restarted before this download completed.",
                );
                record.finish("interrupted", Some(&error));
                // A half-downloaded folder has no manifest and cannot be resumed.
                if let Some(folder) = self.library.directory(&record.job_id) {
                    if !folder.join("manifest.json").exists() {
                        if let Err(error) = std::fs::remove_dir_all(&folder) {
                            eprintln!("could not remove {}: {error}", folder.display());
                        }
                    }
                }
                self.persist(&record);
            }
            state.records.insert(record.job_id.clone(), record);
        }
    }
}

struct Reporter<'a> {
    inner: &'a Inner,
    id: &'a str,
    folder: &'a Path,
    last: (Instant, u64),
    saved: Instant,
}

impl Report for Reporter<'_> {
    fn progress(&mut self, downloaded: u64, total: Option<u64>) -> Result<(), DownloadError> {
        if downloaded > self.inner.config.download_max_bytes {
            return Err(DownloadError::too_large());
        }
        // Small chunks arrive many times a second; that is too often for the disk.
        if self.saved.elapsed() < Duration::from_millis(250) {
            return Ok(());
        }
        let free = fs4::available_space(self.folder).unwrap_or(u64::MAX);
        if free < 32 * MIB || total.is_some_and(|t| t.saturating_sub(downloaded) > free) {
            return Err(DownloadError::disk_full());
        }
        let speed = (downloaded.saturating_sub(self.last.1) as f64
            / self.last.0.elapsed().as_secs_f64().max(0.001)) as u64;
        self.last = (Instant::now(), downloaded);
        self.saved = Instant::now();
        self.inner.update(self.id, |record| {
            record.downloaded_bytes = downloaded;
            record.total_bytes = total;
            if speed > 0 {
                record.speed_bytes_per_second = Some(speed);
            }
            record.eta_seconds = total
                .filter(|_| speed > 0)
                .map(|t| t.saturating_sub(downloaded) / speed);
            record.progress = total
                .filter(|t| *t > 0)
                .map(|t| (downloaded.saturating_mul(100) / t).min(99) as u8);
            record.status = "downloading".into();
            record.stage = "downloading".into();
            record.stage_progress = None;
        });
        Ok(())
    }

    fn stage(&mut self, stage: &'static str) {
        self.inner.update(self.id, |record| {
            record.status = stage.into();
            record.stage = stage.into();
            record.stage_progress = (stage == "muxing").then_some(0);
        });
    }

    fn stage_progress(&mut self, percent: u8) {
        self.inner.update(self.id, |record| {
            record.stage_progress = Some(percent.min(99))
        });
    }
}

/// Download, check and record one job. Everything lives in `folder`.
fn fetch_and_validate(
    inner: &Inner,
    job: &Pending,
    folder: &Path,
    cancel: &CancelToken,
) -> Result<Map<String, Value>, DownloadError> {
    let config = &inner.config;
    let size = job.source.size_bytes;
    if size.is_some_and(|s| s > config.download_max_bytes) {
        return Err(DownloadError::too_large());
    }
    let io = |e: std::io::Error| DownloadError::failed(e.to_string());
    std::fs::create_dir_all(folder).map_err(io)?;
    let free = fs4::available_space(folder).unwrap_or(u64::MAX);
    if size.is_some_and(|s| s.saturating_add(128 * MIB) > free) {
        return Err(DownloadError::disk_full());
    }
    let filename = safe_media_filename(&job.source.filename);
    let target = folder.join(&filename);
    let partial = folder.join(format!("{filename}.part"));
    let mut report = Reporter {
        inner,
        id: &job.id,
        folder,
        last: (Instant::now(), 0),
        saved: Instant::now() - Duration::from_secs(1),
    };
    report.stage("downloading");
    inner
        .downloader
        .download(&job.source, &job.format_id, &partial, &mut report, cancel)?;
    let check = || {
        if cancel.is_cancelled() {
            Err(DownloadError::cancelled())
        } else {
            Ok(())
        }
    };
    check()?;
    let actual = std::fs::metadata(&partial).map_err(io)?.len();
    if actual > config.download_max_bytes {
        return Err(DownloadError::too_large());
    }
    if actual == 0 || size.is_some_and(|s| s != actual) {
        return Err(DownloadError::new(
            "VALIDATION_FAILED",
            "File tidak lengkap atau berbeda dari ukuran sumber yang diperiksa.",
        ));
    }
    report.stage("validating");
    std::fs::rename(&partial, &target).map_err(io)?;
    let mut manifest = inspect_media(&config.ffprobe, &target, cancel)?;
    validate_full_decode(&config.ffmpeg, &target, cancel)?;
    let sha = sha256_file(&target, cancel)?;
    check()?;
    let details = json!({
        "job_id": job.id,
        "filename": filename,
        "title": job.source.title,
        "platform": job.source.platform,
        "acquisition_method": "original_file",
        "reencoded": false,
        "full_decode_passed": true,
        "sha256": sha,
        "file_url": format!("/api/downloader/file/{}", job.id),
        "preview_url": format!("/api/downloader/preview/{}", job.id),
        "status": "done",
        "completed_at": utc(now()).1,
        "relative_path": filename,
        "manifest_schema": 1,
    });
    manifest.extend(details.as_object().cloned().unwrap_or_default());
    inner
        .library
        .save(folder, &Value::Object(manifest.clone()))
        .map_err(io)?;
    Ok(manifest)
}

fn run_jobs(inner: &Arc<Inner>) {
    loop {
        let mut state = inner.state();
        let Some(job) = state.queue.pop_front() else {
            drop(inner.wake.wait_timeout(state, Duration::from_secs(1)));
            continue;
        };
        let cancel = CancelToken::default();
        state.active = Some((job.id.clone(), cancel.clone()));
        drop(state);

        let folder = inner.library.root().join(utc(now()).0).join(&job.id);
        let result = catch_unwind(AssertUnwindSafe(|| {
            fetch_and_validate(inner, &job, &folder, &cancel)
        }))
        .unwrap_or_else(|_| Err(DownloadError::failed("Proses unduhan berhenti mendadak.")));
        // The user's intent wins over whatever a killed tool reported.
        let result = if cancel.is_cancelled() {
            Err(DownloadError::cancelled())
        } else {
            result
        };
        if result.is_err() && folder.exists() {
            if let Err(error) = std::fs::remove_dir_all(&folder) {
                eprintln!("could not remove {}: {error}", folder.display());
            }
        }
        let mut state = inner.state();
        if let Some(record) = state.records.get_mut(&job.id) {
            match &result {
                Ok(manifest) => {
                    let size = manifest["file_size_bytes"].as_u64().unwrap_or_default();
                    record.downloaded_bytes = size;
                    record.total_bytes = Some(size);
                    record.finish("done", None);
                }
                Err(error) if error.code == "CANCELLED" => record.finish("cancelled", Some(error)),
                Err(error) => record.finish("error", Some(error)),
            }
            inner.persist(record);
        }
        state.active = None;
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeleteError {
    /// Queued or running: cancel it first.
    Busy,
    Unknown,
    Failed(String),
}

#[derive(Clone)]
pub struct DownloadManager(Arc<Inner>);

impl DownloadManager {
    pub fn new(config: &Config, downloader: Arc<dyn Downloader>) -> Self {
        let inner = Arc::new(Inner {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            library: Library::new(config.download_dir.clone()),
            downloader,
            config: config.clone(),
        });
        inner.recover();
        let worker = inner.clone();
        std::thread::Builder::new()
            .name("vtt-download-worker".into())
            .spawn(move || run_jobs(&worker))
            .expect("start download worker thread");
        Self(inner)
    }

    pub fn library(&self) -> &Library {
        &self.0.library
    }

    pub fn start(&self, source: Source, format_id: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let record = Record {
            job_id: id.clone(),
            status: "queued".into(),
            stage: "queued".into(),
            progress: Some(0),
            total_bytes: source.size_bytes,
            created_at: now(),
            updated_at: now(),
            ..Record::default()
        };
        let mut state = self.0.state();
        self.0.persist(&record);
        state.records.insert(id.clone(), record);
        state.queue.push_back(Pending {
            id: id.clone(),
            source,
            format_id: format_id.into(),
        });
        self.0.wake.notify_one();
        id
    }

    /// The job as the status endpoint shows it.
    pub fn get(&self, id: &str) -> Option<Value> {
        let state = self.0.state();
        state.records.get(id).map(|record| state.public(record))
    }

    /// False when there is no unfinished job with this id.
    pub fn cancel(&self, id: &str) -> bool {
        let mut state = self.0.state();
        if let Some(index) = state.queue.iter().position(|p| p.id == id) {
            state.queue.remove(index);
            if let Some(record) = state.records.get_mut(id) {
                let error = DownloadError::new("CANCELLED", "Job dibatalkan sebelum mulai.");
                record.finish("cancelled", Some(&error));
                self.0.persist(record);
            }
            return true;
        }
        match &state.active {
            Some((active, token)) if active == id => {
                let finished = state
                    .records
                    .get(id)
                    .is_none_or(|r| TERMINAL.contains(&r.status.as_str()));
                if !finished {
                    token.cancel();
                }
                !finished
            }
            _ => false,
        }
    }

    /// Remove a finished download: its folder and its record.
    pub fn delete(&self, id: &str) -> Result<(), DeleteError> {
        let id = uuid::Uuid::parse_str(id)
            .map_err(|_| DeleteError::Unknown)?
            .to_string();
        let mut state = self.0.state();
        if state.position(&id).is_some()
            && state
                .records
                .get(&id)
                .is_none_or(|r| !TERMINAL.contains(&r.status.as_str()))
        {
            return Err(DeleteError::Busy);
        }
        let folder = self.0.library.directory(&id);
        if folder.is_none() && !state.records.contains_key(&id) {
            return Err(DeleteError::Unknown);
        }
        if let Some(folder) = folder {
            std::fs::remove_dir_all(folder).map_err(|e| DeleteError::Failed(e.to_string()))?;
        }
        state.records.remove(&id);
        let record = self
            .0
            .library
            .root()
            .join(".jobs")
            .join(format!("{id}.json"));
        match std::fs::remove_file(record) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(DeleteError::Failed(error.to_string()))
            }
            _ => Ok(()),
        }
    }

    /// Delete finished downloads and failed records older than `age`; returns how many.
    pub fn purge_older_than(&self, age: Duration) -> usize {
        let cutoff = now() - age.as_secs_f64();
        let old_file = |id: &str| {
            let manifest = self.0.library.directory(id)?.join("manifest.json");
            let elapsed = std::fs::metadata(manifest)
                .ok()?
                .modified()
                .ok()?
                .elapsed()
                .ok()?;
            Some(elapsed > age)
        };
        let mut ids: Vec<String> = self
            .0
            .library
            .list()
            .iter()
            .filter_map(|m| m["job_id"].as_str().map(String::from))
            .filter(|id| old_file(id) == Some(true))
            .collect();
        ids.extend(
            self.0
                .state()
                .records
                .values()
                .filter(|r| {
                    r.status != "done"
                        && TERMINAL.contains(&r.status.as_str())
                        && r.updated_at < cutoff
                })
                .map(|r| r.job_id.clone()),
        );
        ids.into_iter().filter(|id| self.delete(id).is_ok()).count()
    }

    pub fn worker_status(&self) -> Value {
        let state = self.0.state();
        let public = |id: &str| state.records.get(id).map(|r| state.public(r));
        let active = state.active.as_ref().and_then(|(id, _)| public(id));
        let queue: Vec<Value> = state.queue.iter().filter_map(|p| public(&p.id)).collect();
        json!({
            "pipeline": "download", "concurrency": 1, "worker_available": state.active.is_none(),
            "active_job": active, "queue_length": queue.len(), "queue": queue,
        })
    }
}
