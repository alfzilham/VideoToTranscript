//! The transcription API against the recorded contract fixtures.
mod common;
use std::{path::PathBuf, sync::Arc};

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use common::*;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;
use vtt_backend::{
    config::Config,
    models::{job::JobStatus, store::JobStore},
    routes::{app, AppState},
    services::{
        downloader::{net::Guard, system::SystemDownloader},
        queue::Queue,
    },
};

const HOST: &str = "127.0.0.1:8000";
const BOUNDARY: &str = "vtt-boundary";

struct Server {
    router: Router,
    store: Arc<JobStore>,
    work_root: PathBuf,
}

fn server(mode: Mode) -> Server {
    let dir = temp_dir();
    let config = Config {
        max_upload_bytes: 5 * 1024 * 1024,
        work_root: dir.join("work"),
        download_dir: dir.join("downloads"),
        ..Config::default()
    };
    let store = Arc::new(JobStore::open(&dir.join("jobs.sqlite3")).unwrap());
    let queue = Queue::start(store.clone(), FakeEngine::new(mode));
    let work_root = config.work_root.clone();
    Server {
        router: {
            let config = Arc::new(config);
            let downloader = Arc::new(SystemDownloader::new(&config, Guard::public()));
            app(AppState::new(config, store.clone(), queue, downloader))
        },
        store,
        work_root,
    }
}

impl Server {
    async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.send(
            Request::get(path)
                .header(header::HOST, HOST)
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }
    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::post(path)
            .header(header::HOST, HOST)
            .header(header::CONTENT_TYPE, "application/json");
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }
    async fn upload(
        &self,
        filename: &str,
        content: &[u8],
        fields: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut body = Vec::new();
        for (name, value) in fields {
            body.extend(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
        }
        body.extend(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n\r\n").bytes());
        body.extend_from_slice(content);
        body.extend(format!("\r\n--{BOUNDARY}--\r\n").bytes());
        let request = Request::post("/api/process/upload")
            .header(header::HOST, HOST)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            );
        self.send(request.body(Body::from(body)).unwrap()).await
    }
    fn leftovers(&self) -> usize {
        std::fs::read_dir(&self.work_root).map_or(0, |d| d.count())
    }
}

fn fixture(name: &str) -> (StatusCode, Value) {
    let path = format!(
        "{}/tests/contract/fixtures/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let data: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    (
        StatusCode::from_u16(data["status"].as_u64().unwrap() as u16).unwrap(),
        data["body"].clone(),
    )
}

/// Same keys and JSON types. A null on either side matches: those fields are nullable.
fn assert_shape(actual: &Value, expected: &Value, path: &str) {
    match (actual, expected) {
        (Value::Null, _) | (_, Value::Null) => {}
        (Value::Object(a), Value::Object(e)) => {
            let keys = |m: &serde_json::Map<String, Value>| {
                m.keys().cloned().collect::<std::collections::BTreeSet<_>>()
            };
            assert_eq!(keys(a), keys(e), "keys at {path}");
            for (key, value) in e {
                assert_shape(&a[key], value, &format!("{path}.{key}"));
            }
        }
        (Value::Array(a), Value::Array(e)) => {
            if let (Some(first), Some(model)) = (a.first(), e.first()) {
                assert_shape(first, model, &format!("{path}[0]"));
            }
        }
        _ => assert_eq!(
            std::mem::discriminant(actual),
            std::mem::discriminant(expected),
            "type at {path}: {actual} vs {expected}"
        ),
    }
}

fn check(name: &str, actual: (StatusCode, Value)) {
    let (status, body) = fixture(name);
    assert_eq!(actual.0, status, "{name}: {}", actual.1);
    assert_shape(&actual.1, &body, name);
    if body.get("detail").is_some() {
        assert_eq!(actual.1["detail"], body["detail"], "{name}");
    }
}

#[tokio::test]
async fn upload_validation_matches_fixtures_and_leaves_nothing() {
    let s = server(Mode::Succeed);
    check(
        "upload_unsupported_type",
        s.upload("notes.txt", b"text", &[]).await,
    );
    check("upload_empty", s.upload("speech.wav", b"", &[]).await);
    check(
        "upload_bad_model",
        s.upload("speech.wav", b"x", &[("model", "huge")]).await,
    );
    check(
        "upload_bad_language",
        s.upload("speech.wav", b"x", &[("language", "zz")]).await,
    );
    check(
        "upload_bad_range",
        s.upload("speech.wav", b"x", &[("start_seconds", "1")])
            .await,
    );
    check(
        "upload_too_large",
        s.upload("speech.wav", &vec![0; 5 * 1024 * 1024 + 1], &[])
            .await,
    );
    assert_eq!(s.leftovers(), 0);
    assert!(s.store.list().unwrap().is_empty());
}

#[tokio::test]
async fn finished_job_matches_fixtures() {
    let s = server(Mode::Succeed);
    let (status, body) = s
        .upload(
            "speech.wav",
            b"RIFF",
            &[("word_timestamps", "true"), ("language", "en")],
        )
        .await;
    check("upload_accepted", (status, body.clone()));
    let id = body["job_id"].as_str().unwrap();
    wait_for(&s.store, id, JobStatus::Done);
    check("status_done", s.get(&format!("/api/status/{id}")).await);
    check("job_detail_done", s.get(&format!("/api/jobs/{id}")).await);
    let result = s.get(&format!("/api/result/{id}")).await;
    assert_eq!(result.1["filename_suggestion"], "speech.txt");
    assert_eq!(
        result.1["word_timestamp_warnings"],
        json!({"non_positive_duration": 0, "duration_over_2_seconds": 0})
    );
    check("result_done", result);
    check(
        "result_json_done",
        s.get(&format!("/api/result/{id}/json")).await,
    );
    check(
        "cancel_terminal",
        s.post(&format!("/api/jobs/{id}/cancel"), json!({})).await,
    );
}

#[tokio::test]
async fn busy_queue_matches_fixtures() {
    let s = server(Mode::HangTranscribing);
    let (_, first) = s.upload("a.wav", b"x", &[]).await;
    let first = first["job_id"].as_str().unwrap().to_string();
    wait_for(&s.store, &first, JobStatus::Transcribing);
    let (_, second) = s.upload("b.wav", b"x", &[]).await;
    let second = second["job_id"].as_str().unwrap().to_string();

    check(
        "status_transcribing",
        s.get(&format!("/api/status/{first}")).await,
    );
    check(
        "status_queued",
        s.get(&format!("/api/status/{second}")).await,
    );
    assert_eq!(
        s.get(&format!("/api/status/{second}")).await.1["stage"],
        "queued"
    );
    check(
        "result_not_ready",
        s.get(&format!("/api/result/{first}")).await,
    );
    check("jobs_list_busy", s.get("/api/jobs").await);
    check("worker_status_busy", s.get("/api/worker/status").await);
    let cancelled = s
        .post(&format!("/api/jobs/{second}/cancel"), json!({}))
        .await;
    assert_eq!(cancelled.1["status"], "cancelled");
    check("cancel_queued", cancelled);
    let cancelling = s
        .post(&format!("/api/jobs/{first}/cancel"), json!({}))
        .await;
    assert_eq!(cancelling.1["status"], "cancelling");
    check("cancel_active", cancelling);
    wait_for(&s.store, &first, JobStatus::Cancelled);
    assert_eq!(
        s.get(&format!("/api/status/{first}")).await.1["status"],
        "cancelled"
    );
}

#[tokio::test]
async fn unknown_jobs_idle_worker_and_languages_match_fixtures() {
    let s = server(Mode::Succeed);
    let id = "00000000-0000-4000-8000-000000000000";
    check("status_unknown", s.get(&format!("/api/status/{id}")).await);
    check("job_unknown", s.get(&format!("/api/jobs/{id}")).await);
    check("result_unknown", s.get(&format!("/api/result/{id}")).await);
    check(
        "result_json_unknown",
        s.get(&format!("/api/result/{id}/json")).await,
    );
    check(
        "cancel_unknown",
        s.post(&format!("/api/jobs/{id}/cancel"), json!({})).await,
    );
    check("worker_status_idle", s.get("/api/worker/status").await);
    let (_, expected) = fixture("languages");
    assert_eq!(s.get("/api/transcription/languages").await.1, expected);
}

#[tokio::test]
async fn url_jobs_are_validated_and_accepted() {
    let s = server(Mode::Succeed);
    check(
        "url_invalid",
        s.post(
            "/api/process/url",
            json!({"url": "https://example.com/video"}),
        )
        .await,
    );
    assert_eq!(
        s.post("/api/process/url", json!({})).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        s.post(
            "/api/process/url",
            json!({"url": "https://youtu.be/a", "start_seconds": 5, "end_seconds": 5})
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    check(
        "url_accepted",
        s.post(
            "/api/process/url",
            json!({"url": "https://youtu.be/a", "language": "en"}),
        )
        .await,
    );
}

#[tokio::test]
async fn foreign_origin_and_host_are_rejected() {
    let s = server(Mode::Succeed);
    for (host, origin) in [
        ("evil.example", "https://evil.example"),
        (HOST, "https://evil.example"),
    ] {
        let request = Request::post("/api/process/url")
            .header(header::HOST, host)
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"url":"https://youtu.be/a"}"#))
            .unwrap();
        assert_eq!(s.send(request).await.0, StatusCode::FORBIDDEN);
    }
    assert!(s.store.list().unwrap().is_empty());
}

#[tokio::test]
async fn serves_the_built_pages_with_the_same_guard() {
    let dir = temp_dir();
    let pages = dir.join("dist");
    std::fs::create_dir_all(pages.join("downloader")).unwrap();
    std::fs::write(pages.join("index.html"), "home").unwrap();
    std::fs::write(pages.join("downloader/index.html"), "downloader").unwrap();
    std::fs::write(dir.join("secret.txt"), "secret").unwrap();
    let config = Arc::new(Config {
        frontend_dir: pages,
        download_dir: dir.join("downloads"),
        ..Config::default()
    });
    let store = Arc::new(JobStore::open(&dir.join("jobs.sqlite3")).unwrap());
    let queue = Queue::start(store.clone(), FakeEngine::new(Mode::Succeed));
    let downloader = Arc::new(SystemDownloader::new(&config, Guard::public()));
    let router = app(AppState::new(config, store, queue, downloader));
    let get = |path: &str, host: &str| {
        let request = Request::get(path).header(header::HOST, host);
        let router = router.clone();
        let request = request.body(Body::empty()).unwrap();
        async move {
            let response = router.oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            (status, String::from_utf8_lossy(&bytes).into_owned())
        }
    };
    assert_eq!(get("/", HOST).await, (StatusCode::OK, "home".into()));
    assert_eq!(
        get("/downloader/", HOST).await,
        (StatusCode::OK, "downloader".into())
    );
    assert_eq!(
        get("/downloader", HOST).await.0,
        StatusCode::TEMPORARY_REDIRECT
    );
    assert_eq!(get("/", "evil.test").await.0, StatusCode::FORBIDDEN);
    for path in ["/../secret.txt", "/%2e%2e/secret.txt", "/..%5csecret.txt"] {
        assert_ne!(get(path, HOST).await.1, "secret", "{path}");
    }
}
