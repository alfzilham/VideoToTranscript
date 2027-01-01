//! The download queue with a scripted downloader and real ffmpeg.
mod common;
mod media;
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use common::temp_dir;
use vtt_backend::{
    config::Config,
    services::{
        downloader::{
            jobs::{DeleteError, DownloadManager},
            DownloadError, Downloader, Plan, Report, Source,
        },
        engine::CancelToken,
    },
};

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Copy,
    Hang,
    Garbage,
}

struct Fake(Script, std::path::PathBuf);

impl Downloader for Fake {
    fn inspect(&self, _url: &str) -> Result<Source, DownloadError> {
        unimplemented!()
    }

    fn download(
        &self,
        _source: &Source,
        _format_id: &str,
        destination: &Path,
        report: &mut dyn Report,
        cancel: &CancelToken,
    ) -> Result<(), DownloadError> {
        std::fs::write(destination, b"partial").unwrap();
        report.progress(7, None)?;
        match self.0 {
            Script::Hang => {
                let started = Instant::now();
                while !cancel.is_cancelled() && started.elapsed() < Duration::from_secs(30) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                // Tools fail in their own way when killed.
                Err(DownloadError::failed("process killed"))
            }
            Script::Garbage => Ok(()),
            Script::Copy => {
                std::fs::copy(&self.1, destination).unwrap();
                Ok(())
            }
        }
    }
}

fn source() -> Source {
    Source {
        platform: "direct",
        url: "https://example.com/a.mp4".into(),
        title: Some("a".into()),
        duration_seconds: None,
        thumbnail_url: None,
        formats: Vec::new(),
        message: None,
        filename: "a.mp4".into(),
        size_bytes: None,
        plan: Plan::Direct,
    }
}

fn manager(script: Script) -> (DownloadManager, Config) {
    let dir = temp_dir();
    let sample = media::video(&dir, "sample.mp4");
    let config = Config {
        download_dir: dir.join("downloads"),
        ..Config::default()
    };
    (
        DownloadManager::new(&config, Arc::new(Fake(script, sample))),
        config,
    )
}

fn wait_status(manager: &DownloadManager, id: &str, status: &str) -> serde_json::Value {
    let started = Instant::now();
    loop {
        let job = manager.get(id).unwrap();
        if job["status"] == status {
            return job;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "stuck at {job}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_download_is_validated_and_recorded() {
    let (manager, _) = manager(Script::Copy);
    let id = manager.start(source(), "original");
    let job = wait_status(&manager, &id, "done");
    assert_eq!(job["progress"], 100);
    let (path, manifest) = manager.library().media(&id).unwrap();
    assert_eq!(path.file_name().unwrap(), "a.mp4");
    assert_eq!(manifest["full_decode_passed"], true);
    assert_eq!(manifest["video_codec"], "h264");
    assert_eq!(manifest["width"], 160);
    assert_eq!(manifest["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(manifest["platform"], "direct");
    assert_eq!(manifest["file_url"], format!("/api/downloader/file/{id}"));
    assert!(manifest["completed_at"]
        .as_str()
        .unwrap()
        .ends_with("+00:00"));
}

#[test]
fn cancel_leaves_no_files_and_queued_jobs_cancel_at_once() {
    let (manager, config) = manager(Script::Hang);
    let first = manager.start(source(), "original");
    wait_status(&manager, &first, "downloading");
    let second = manager.start(source(), "original");
    assert_eq!(manager.get(&second).unwrap()["queue_position"], 1);
    assert_eq!(manager.worker_status()["queue_length"], 1);

    assert!(manager.cancel(&second));
    assert_eq!(manager.get(&second).unwrap()["status"], "cancelled");
    assert!(manager.cancel(&first));
    let job = wait_status(&manager, &first, "cancelled");
    assert_eq!(job["error_code"], "CANCELLED");
    assert!(!manager.cancel(&first));
    assert!(manager.library().directory(&first).is_none());
    assert!(manager.library().list().is_empty());
    drop(config);
}

#[test]
fn an_undecodable_file_is_an_error_without_leftovers() {
    let (manager, _) = manager(Script::Garbage);
    let id = manager.start(source(), "original");
    let job = wait_status(&manager, &id, "error");
    assert_eq!(job["error_code"], "VALIDATION_FAILED");
    assert!(manager.library().directory(&id).is_none());
}

#[test]
fn a_restart_marks_unfinished_jobs_interrupted() {
    let (first, config) = manager(Script::Hang);
    let id = first.start(source(), "original");
    wait_status(&first, &id, "downloading");
    let second = DownloadManager::new(&config, Arc::new(Fake(Script::Hang, "x".into())));
    let job = second.get(&id).unwrap();
    assert_eq!(job["status"], "interrupted");
    assert_eq!(job["error_code"], "BACKEND_RESTARTED");
    assert!(first.cancel(&id));
}

#[test]
fn deletes_finished_downloads_only_and_cleans_interrupted_ones() {
    let (manager, config) = manager(Script::Copy);
    let done = manager.start(source(), "original");
    wait_status(&manager, &done, "done");
    let folder = manager.library().directory(&done).unwrap();
    assert_eq!(manager.purge_older_than(Duration::from_secs(3600)), 0);
    assert!(folder.is_dir());
    assert_eq!(manager.delete(&done), Ok(()));
    assert!(!folder.exists());
    assert!(manager.get(&done).is_none());
    assert!(!config
        .download_dir
        .join(".jobs")
        .join(format!("{done}.json"))
        .exists());
    assert_eq!(manager.delete(&done), Err(DeleteError::Unknown));
    assert_eq!(manager.delete("../x"), Err(DeleteError::Unknown));

    let (first, config) = crate::manager(Script::Hang);
    let running = first.start(source(), "original");
    wait_status(&first, &running, "downloading");
    assert_eq!(first.delete(&running), Err(DeleteError::Busy));
    let partial = first.library().directory(&running).unwrap();
    // A restart: the half-downloaded folder goes, the record says what happened.
    let second = DownloadManager::new(&config, Arc::new(Fake(Script::Hang, "x".into())));
    assert!(!partial.exists());
    assert_eq!(second.get(&running).unwrap()["status"], "interrupted");
    first.cancel(&running);
}
