//! Subtitle export, VAD timing, history, delete and cleanup, YouTube subtitles.
mod common;
use std::{sync::Arc, time::Duration};

use axum::{
    body::Body,
    http::{header, HeaderMap, Method, Request, StatusCode},
    Router,
};
use common::*;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;
use vtt_backend::{
    config::Config,
    models::{job::JobStatus, job::Payload, store::JobStore},
    routes::{app, AppState},
    services::{
        downloader::{net::Guard, system::SystemDownloader},
        formatter::{to_srt, to_vtt, Segment},
        queue::Queue,
        subtitles::{choose_track, parse_json3, Track},
        vad::condense,
    },
};

fn segment(start: f64, end: f64, text: &str) -> Segment {
    Segment {
        start,
        end,
        text: text.into(),
        words: Vec::new(),
    }
}

#[test]
fn writes_srt_and_vtt() {
    let segments = [
        segment(0.0, 1.5, " Hello. "),
        segment(1.5, 1.5, "  "),
        segment(3661.25, 3662.0, "a --> b\n\nc"),
    ];
    assert_eq!(
        to_srt(&segments),
        "1\n00:00:00,000 --> 00:00:01,500\nHello.\n\n2\n01:01:01,250 --> 01:01:02,000\na -> b c\n"
    );
    assert_eq!(to_vtt(&segments), "WEBVTT\n\n00:00:00.000 --> 00:00:01.500\nHello.\n\n01:01:01.250 --> 01:01:02.000\na -&gt; b c\n");
}

#[test]
fn vad_times_map_back_to_the_original_audio() {
    // 10 s at 100 samples per second; speech at 2..3 s and 7..8 s.
    let samples: Vec<f32> = (0..1000).map(|i| i as f32).collect();
    let (condensed, timeline) = condense(&samples, &[(2.0, 3.0), (7.0, 8.0)], 100);
    assert_eq!(condensed[0], 200.0);
    assert!(condensed.len() < 300, "{}", condensed.len());
    assert!(condensed.contains(&700.0));
    let second = condensed.iter().position(|s| *s == 700.0).unwrap() as f64 / 100.0;
    assert_eq!(timeline.original(0.0), 2.0);
    assert!((timeline.original(0.5) - 2.5).abs() < 1e-9);
    assert!((timeline.original(second + 0.25) - 7.25).abs() < 1e-9);
    // A time inside the inserted gap belongs to the end of the piece before it.
    assert!((timeline.original(second - 0.01) - 3.0).abs() < 1e-9);
}

#[test]
fn takes_real_subtitles_and_never_translations() {
    let info = json!({"language": "en", "subtitles": {"en-US": [], "live_chat": []},
        "automatic_captions": {"en-orig": [], "id": [], "en": []}});
    assert_eq!(
        choose_track(&info, None),
        Some(Track {
            language: "en-US".into(),
            automatic: false
        })
    );
    // "id" exists only as a machine translation.
    assert_eq!(choose_track(&info, Some("id")), None);
    let info =
        json!({"language": "id", "subtitles": {}, "automatic_captions": {"id-orig": [], "en": []}});
    assert_eq!(
        choose_track(&info, None),
        Some(Track {
            language: "id-orig".into(),
            automatic: true
        })
    );
    assert_eq!(choose_track(&info, Some("en")), None);
    assert_eq!(choose_track(&json!({}), None), None);
}

#[test]
fn reads_youtube_json3() {
    let text = json!({"events": [
        {"tStartMs": 0, "dDurationMs": 100},
        {"tStartMs": 1000, "dDurationMs": 2000, "segs": [{"utf8": "Hello "}, {"utf8": "there"}]},
        {"tStartMs": 2500, "dDurationMs": 500, "aAppend": 1, "segs": [{"utf8": "\n"}]},
        {"tStartMs": 2800, "dDurationMs": 1000, "segs": [{"utf8": "Bye\nnow"}]},
    ]})
    .to_string();
    let segments = parse_json3(&text).unwrap();
    assert_eq!(segments.len(), 2);
    assert_eq!(
        (
            segments[0].start,
            segments[0].end,
            segments[0].text.as_str()
        ),
        (1.0, 2.8, "Hello there")
    );
    assert_eq!(
        (
            segments[1].start,
            segments[1].end,
            segments[1].text.as_str()
        ),
        (2.8, 3.8, "Bye now")
    );
    assert!(parse_json3("nonsense").is_err());
}

const HOST: &str = "127.0.0.1:8000";

struct Server {
    router: Router,
    store: Arc<JobStore>,
    engine: Arc<FakeEngine>,
}

fn server(mode: Mode) -> Server {
    let dir = temp_dir();
    let config = Arc::new(Config {
        work_root: dir.join("work"),
        download_dir: dir.join("downloads"),
        data_dir: dir.join("data"),
        models_dir: dir.join("models"),
        ..Config::default()
    });
    let store = Arc::new(JobStore::open(&dir.join("jobs.sqlite3")).unwrap());
    let engine = FakeEngine::new(mode);
    let queue = Queue::start(store.clone(), engine.clone());
    let downloader = Arc::new(SystemDownloader::new(&config, Guard::public()));
    Server {
        router: app(AppState::new(
            config.clone(),
            store.clone(),
            queue,
            downloader,
        )),
        store,
        engine,
    }
}

impl Server {
    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        origin: Option<&str>,
    ) -> (StatusCode, HeaderMap, String) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, HOST);
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let body = body.map_or_else(Body::empty, |v| Body::from(v.to_string()));
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    async fn json(&self, method: Method, path: &str) -> (StatusCode, Value) {
        let (status, _, text) = self.send(method, path, None, None).await;
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn job(&self, body: Value) -> String {
        let (status, _, text) = self
            .send(Method::POST, "/api/process/url", Some(body), None)
            .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{text}");
        serde_json::from_str::<Value>(&text).unwrap()["job_id"]
            .as_str()
            .unwrap()
            .into()
    }
}

const VIDEO: &str = "https://youtu.be/abc";

#[tokio::test(flavor = "multi_thread")]
async fn finished_jobs_export_subtitles_and_appear_in_history_until_deleted() {
    let server = server(Mode::Succeed);
    let id = server.job(json!({ "url": VIDEO })).await;
    wait_for(&server.store, &id, JobStatus::Done);

    let (status, headers, srt) = server
        .send(Method::GET, &format!("/api/result/{id}/srt"), None, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"A video.srt\""
    );
    assert!(
        srt.starts_with("1\n00:00:01,000 --> 00:00:02,000\nHello world."),
        "{srt}"
    );
    let (_, headers, vtt) = server
        .send(Method::GET, &format!("/api/result/{id}/vtt"), None, None)
        .await;
    assert!(headers[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .starts_with("text/vtt"));
    assert!(vtt.starts_with("WEBVTT\n"), "{vtt}");

    let (_, history) = server.json(Method::GET, "/api/history").await;
    assert_eq!(history[0]["job_id"], id.as_str());
    assert_eq!(history[0]["filename_suggestion"], "A video.txt");
    assert_eq!(history[0]["model"], "small");

    let (status, _, _) = server
        .send(
            Method::DELETE,
            &format!("/api/jobs/{id}"),
            None,
            Some("http://evil.test"),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        server
            .json(Method::DELETE, &format!("/api/jobs/{id}"))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(server.json(Method::GET, "/api/history").await.1, json!([]));
    assert_eq!(
        server
            .json(Method::DELETE, &format!("/api/jobs/{id}"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_job_cannot_be_deleted() {
    let server = server(Mode::HangTranscribing);
    let id = server.job(json!({ "url": VIDEO })).await;
    wait_for(&server.store, &id, JobStatus::Transcribing);
    assert_eq!(
        server
            .json(Method::DELETE, &format!("/api/jobs/{id}"))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert!(server.store.get(&id).unwrap().is_some());
    server
        .send(Method::POST, &format!("/api/jobs/{id}/cancel"), None, None)
        .await;
    wait_for(&server.store, &id, JobStatus::Cancelled);
}

#[tokio::test(flavor = "multi_thread")]
async fn youtube_subtitles_are_used_when_asked_and_present() {
    let server = server(Mode::Succeed);
    *server.engine.1.lock().unwrap() = Some(vec![
        segment(0.0, 2.0, "From subtitles."),
        segment(50.0, 52.0, "Later."),
    ]);
    let transcript = |id: String| {
        wait_for(&server.store, &id, JobStatus::Done)
            .transcript
            .unwrap()
    };
    let id = server.job(json!({ "url": VIDEO, "subtitles": true })).await;
    assert_eq!(
        transcript(id),
        "[00:00:00] From subtitles.\n[00:00:50] Later."
    );
    // A clip keeps only what falls inside it, on the video's own timeline.
    let id = server
        .job(json!({ "url": VIDEO, "subtitles": true, "start_seconds": 49, "end_seconds": 60 }))
        .await;
    assert_eq!(transcript(id), "[00:00:50] Later.");
    // Subtitles have no word times, so asking for them means listening.
    let id = server
        .job(json!({ "url": VIDEO, "subtitles": true, "word_timestamps": true }))
        .await;
    assert_eq!(transcript(id), "[00:00:01] Hello world.");
    *server.engine.1.lock().unwrap() = None;
    let id = server.job(json!({ "url": VIDEO, "subtitles": true })).await;
    assert_eq!(transcript(id), "[00:00:01] Hello world.");
}

#[test]
fn cleanup_removes_only_what_is_old_or_half_done() {
    let dir = temp_dir();
    let store = JobStore::open(&dir.join("jobs.sqlite3")).unwrap();
    let work = dir.join("vtt-work");
    std::fs::create_dir_all(&work).unwrap();
    let running = store
        .create(&Payload {
            workdir: work.clone(),
            url: Some(VIDEO.into()),
            ..Payload::default()
        })
        .unwrap();
    store.claim_next().unwrap();
    store.recover().unwrap();
    assert_eq!(
        store.get(&running).unwrap().unwrap().status,
        JobStatus::Interrupted
    );
    assert!(!work.exists(), "the interrupted job's work folder stayed");

    assert_eq!(
        store.purge_older_than(Duration::from_secs(3600)).unwrap(),
        0
    );
    let queued = store.create(&Payload::default()).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(
        store.purge_older_than(Duration::from_millis(10)).unwrap(),
        1
    );
    assert!(store.get(&running).unwrap().is_none());
    assert!(
        store.get(&queued).unwrap().is_some(),
        "unfinished jobs are never purged"
    );
    assert_eq!(server_default_retention(), 0);
}

fn server_default_retention() -> u64 {
    Config::default().retention_days
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_components_and_saves_the_device_choice() {
    let server = server(Mode::Succeed);
    let (status, system) = server.json(Method::GET, "/api/system").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(system["device"], "auto");
    let keys: Vec<&str> = system["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "ffmpeg",
            "yt-dlp",
            "deno",
            "model-small",
            "model-medium",
            "model-vad"
        ]
    );

    let choose = |device: &str| {
        server.send(
            Method::POST,
            "/api/system/device",
            Some(json!({ "device": device })),
            None,
        )
    };
    assert_eq!(choose("cpu").await.0, StatusCode::OK);
    let (_, system) = server.json(Method::GET, "/api/system").await;
    assert_eq!(
        (system["device"].as_str(), system["selected"].as_str()),
        (Some("cpu"), Some("CPU"))
    );
    assert_eq!(choose("banana").await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        server
            .json(Method::POST, "/api/system/components/nope")
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (status, _, _) = server
        .send(
            Method::POST,
            "/api/system/components/model-small",
            None,
            Some("http://evil.test"),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// TimChao checks these before it starts a campaign.
#[tokio::test(flavor = "multi_thread")]
async fn describes_its_routes_for_clients_that_check_them() {
    let server = server(Mode::Succeed);
    let (status, spec) = server.json(Method::GET, "/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(spec["info"]["version"], env!("CARGO_PKG_VERSION"));
    for (path, method) in [
        ("/api/jobs", "get"),
        ("/api/jobs/{job_id}", "get"),
        ("/api/worker/status", "get"),
        ("/api/downloader/queue", "get"),
        ("/api/jobs/{job_id}/cancel", "post"),
        ("/api/downloader/inspect", "post"),
        ("/api/downloader/download", "post"),
        ("/api/downloader/status/{job_id}", "get"),
        ("/api/downloader/result/{job_id}", "get"),
        ("/api/downloader/file/{job_id}", "get"),
        ("/api/downloader/transcribe/{download_id}", "post"),
        ("/api/status/{job_id}", "get"),
        ("/api/result/{job_id}", "get"),
        ("/api/process/upload", "post"),
    ] {
        assert!(spec["paths"][path][method].is_object(), "{method} {path}");
    }
    let fields = &spec["components"]["schemas"]["TranscribeRequest"]["properties"];
    for field in [
        "model",
        "language",
        "word_timestamps",
        "start_seconds",
        "end_seconds",
    ] {
        assert!(fields[field].is_object(), "{field}");
    }
}
