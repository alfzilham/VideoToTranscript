//! `/api/downloader/*` against the recorded contract fixtures, end to end with local media.
mod common;
mod media;
mod server;
use std::{path::PathBuf, sync::Arc, time::Duration};

use axum::{
    body::Body,
    http::{header, HeaderMap, Request, StatusCode},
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
const ZERO: &str = "00000000-0000-4000-8000-000000000000";

struct Server {
    router: Router,
    store: Arc<JobStore>,
    media: String,
    downloads: PathBuf,
}

/// `allow_local` lets the downloader reach the test's own media server.
fn server(allow_local: bool) -> Server {
    let dir = temp_dir();
    media::video(&dir, "sample-5s.mp4");
    let config = Arc::new(Config {
        work_root: dir.join("work"),
        download_dir: dir.join("downloads"),
        ..Config::default()
    });
    let store = Arc::new(JobStore::open(&dir.join("jobs.sqlite3")).unwrap());
    let queue = Queue::start(store.clone(), FakeEngine::new(Mode::Succeed));
    let downloader = Arc::new(SystemDownloader::new(&config, Guard { allow_local }));
    Server {
        media: server::serve(dir.clone()),
        downloads: config.download_dir.clone(),
        router: app(AppState::new(config, store.clone(), queue, downloader)),
        store,
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    bytes: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or(Value::Null)
    }
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |v| v.to_str().unwrap())
    }
}

impl Server {
    async fn send(&self, request: axum::http::request::Builder, body: Body) -> Reply {
        let request = request.header(header::HOST, HOST).body(body).unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        Reply {
            status,
            headers,
            bytes,
        }
    }
    async fn get(&self, path: &str) -> Reply {
        self.send(Request::get(path), Body::empty()).await
    }
    async fn range(&self, path: &str, range: &str) -> Reply {
        self.send(
            Request::get(path).header(header::RANGE, range),
            Body::empty(),
        )
        .await
    }
    async fn post(&self, path: &str, body: Value) -> Reply {
        let request = Request::post(path).header(header::CONTENT_TYPE, "application/json");
        self.send(request, Body::from(body.to_string())).await
    }
    async fn finish(&self, id: &str) -> Value {
        for _ in 0..600 {
            let status = self
                .get(&format!("/api/downloader/status/{id}"))
                .await
                .json();
            if ["done", "error", "cancelled"].contains(&status["status"].as_str().unwrap()) {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("download did not finish");
    }
}

fn fixture(name: &str) -> Value {
    let path = format!(
        "{}/tests/contract/fixtures/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Same status, error code header and (for errors) the same body.
fn assert_error(reply: &Reply, name: &str) {
    let expected = fixture(name);
    assert_eq!(
        u64::from(reply.status.as_u16()),
        expected["status"].as_u64().unwrap(),
        "{name}"
    );
    assert_eq!(reply.json(), expected["body"], "{name}");
    assert_eq!(
        reply.header("x-error-code"),
        expected["headers"]["x-error-code"].as_str().unwrap_or(""),
        "{name}"
    );
}

/// Same keys, and the same JSON type wherever both sides have a value.
fn assert_shape(actual: &Value, expected: &Value, path: &str) {
    match (actual, expected) {
        (Value::Null, _) | (_, Value::Null) => {}
        (Value::Object(a), Value::Object(e)) => {
            let mut left: Vec<_> = a.keys().collect();
            let mut right: Vec<_> = e.keys().collect();
            left.sort();
            right.sort();
            assert_eq!(left, right, "keys at {path}");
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

fn assert_like(reply: &Reply, name: &str) {
    let expected = fixture(name);
    assert_eq!(
        u64::from(reply.status.as_u16()),
        expected["status"].as_u64().unwrap(),
        "{name}: {}",
        reply.json()
    );
    assert_shape(&reply.json(), &expected["body"], name);
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_bad_urls_and_unknown_ids_like_before() {
    let server = server(false);
    let inspect = |url: &str| server.post("/api/downloader/inspect", json!({ "url": url }));
    assert_error(
        &inspect("ftp://example.com/a.mp4").await,
        "inspect_invalid_url",
    );
    assert_error(
        &inspect("http://127.0.0.1/a.mp4").await,
        "inspect_private_address",
    );
    let whop = inspect("https://whop.com/some-course").await;
    assert_like(&whop, "inspect_unsupported_platform");
    assert_eq!(
        whop.json()["message"],
        fixture("inspect_unsupported_platform")["body"]["message"]
    );

    let download = server
        .post(
            "/api/downloader/download",
            json!({"inspection_id": ZERO, "format_id": "original"}),
        )
        .await;
    assert_error(&download, "download_unknown_inspection");
    let refused = server
        .post(
            "/api/downloader/download",
            json!({"inspection_id": whop.json()["inspection_id"], "format_id": "original"}),
        )
        .await;
    assert_eq!(refused.header("x-error-code"), "DOWNLOAD_NOT_AVAILABLE");

    let path = |kind: &str| format!("/api/downloader/{kind}/{ZERO}");
    assert_error(
        &server.get(&path("status")).await,
        "download_status_unknown",
    );
    assert_error(
        &server.get(&path("result")).await,
        "download_result_unknown",
    );
    assert_error(&server.get(&path("file")).await, "download_file_unknown");
    assert_error(
        &server.post(&path("cancel"), json!({})).await,
        "download_cancel_unknown",
    );
    assert_error(
        &server.post(&path("transcribe"), json!({})).await,
        "transcribe_unknown",
    );
    assert_eq!(
        server.get("/api/downloader/history").await.json(),
        json!([])
    );
    assert_like(
        &server.get("/api/worker/status").await,
        "worker_status_idle",
    );

    // B5: these answered 500.
    let reply = server.get("/api/downloader/result/not-a-uuid").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.header("x-error-code"), "JOB_NOT_FOUND");
    let reply = server
        .post("/api/downloader/transcribe/not-a-uuid", json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.json(), fixture("transcribe_unknown")["body"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_serves_and_transcribes_a_file() {
    let server = server(true);
    let url = format!("{}/sample-5s.mp4", server.media);
    let inspected = server
        .post("/api/downloader/inspect", json!({ "url": url }))
        .await;
    assert_like(&inspected, "inspect_direct");
    let inspection = inspected.json()["inspection_id"].clone();
    let bad = server
        .post(
            "/api/downloader/download",
            json!({"inspection_id": inspection, "format_id": "nope"}),
        )
        .await;
    assert_error(&bad, "download_bad_format");

    let accepted = server
        .post(
            "/api/downloader/download",
            json!({"inspection_id": inspection, "format_id": "original"}),
        )
        .await;
    assert_like(&accepted, "download_accepted");
    let id = accepted.json()["job_id"].as_str().unwrap().to_string();
    let status = server.finish(&id).await;
    assert_eq!(status["status"], "done", "{status}");
    assert_shape(&status, &fixture("download_status_done")["body"], "status");

    let path = |kind: &str| format!("/api/downloader/{kind}/{id}");
    assert_like(&server.get(&path("result")).await, "download_result");
    assert_like(&server.get(&path("metadata")).await, "download_metadata");
    assert_like(&server.get("/api/downloader/history").await, "history_one");
    assert_error(
        &server.post(&path("cancel"), json!({})).await,
        "download_cancel_terminal",
    );

    let file = server.get(&path("file")).await;
    let size = file.bytes.len();
    assert_eq!(file.header("content-type"), "video/mp4");
    assert_eq!(
        file.header("content-disposition"),
        "attachment; filename=\"sample-5s.mp4\""
    );
    assert_eq!(file.header("content-length"), size.to_string());

    let full = server.get(&path("preview")).await;
    assert_eq!(full.status, StatusCode::OK);
    assert_eq!(
        full.header("content-disposition"),
        "inline; filename*=UTF-8''sample-5s.mp4"
    );
    assert_eq!(full.header("accept-ranges"), "bytes");
    assert_eq!(full.bytes, file.bytes);
    for (range, start, end) in [
        ("bytes=0-99", 0, 99),
        ("bytes=100-", 100, size - 1),
        ("bytes=-10", size - 10, size - 1),
    ] {
        let part = server.range(&path("preview"), range).await;
        assert_eq!(part.status, StatusCode::PARTIAL_CONTENT, "{range}");
        assert_eq!(
            part.header("content-range"),
            format!("bytes {start}-{end}/{size}")
        );
        assert_eq!(part.bytes, &file.bytes[start..=end]);
    }
    for range in ["bytes=999999999-", "bytes=5-1", "items=0-1", "bytes=-"] {
        let bad = server.range(&path("preview"), range).await;
        assert_eq!(bad.status, StatusCode::RANGE_NOT_SATISFIABLE, "{range}");
        assert_eq!(bad.header("content-range"), format!("bytes */{size}"));
        assert_eq!(bad.json(), fixture("preview_bad_range")["body"]);
    }

    let transcribe = server
        .post(&path("transcribe"), json!({"model": "small"}))
        .await;
    assert_like(&transcribe, "download_transcribe");
    let job = transcribe.json()["job_id"].as_str().unwrap().to_string();
    wait_for(&server.store, &job, JobStatus::Done);
    // The downloaded video stays where it is.
    assert_eq!(server.get(&path("file")).await.bytes.len(), size);
    assert!(server
        .downloads
        .join(".jobs")
        .join(format!("{id}.json"))
        .is_file());
}
