//! A short OpenAPI description. Local clients read it to check the routes exist.
use serde_json::{json, Map, Value};

const ROUTES: [(&str, &str); 31] = [
    ("post", "/api/process/url"),
    ("post", "/api/process/upload"),
    ("get", "/api/status/{job_id}"),
    ("get", "/api/jobs"),
    ("get", "/api/jobs/{job_id}"),
    ("delete", "/api/jobs/{job_id}"),
    ("post", "/api/jobs/{job_id}/cancel"),
    ("get", "/api/history"),
    ("get", "/api/result/{job_id}"),
    ("get", "/api/result/{job_id}/json"),
    ("get", "/api/result/{job_id}/srt"),
    ("get", "/api/result/{job_id}/vtt"),
    ("get", "/api/worker/status"),
    ("get", "/api/transcription/languages"),
    ("get", "/api/system"),
    ("post", "/api/system/device"),
    ("post", "/api/system/components/{key}"),
    ("post", "/api/system/ytdlp/update"),
    ("post", "/api/downloader/inspect"),
    ("post", "/api/downloader/download"),
    ("get", "/api/downloader/status/{job_id}"),
    ("get", "/api/downloader/result/{job_id}"),
    ("get", "/api/downloader/file/{job_id}"),
    ("get", "/api/downloader/preview/{job_id}"),
    ("get", "/api/downloader/metadata/{job_id}"),
    ("post", "/api/downloader/cancel/{job_id}"),
    ("post", "/api/downloader/transcribe/{download_id}"),
    ("get", "/api/downloader/history"),
    ("delete", "/api/downloader/history/{job_id}"),
    ("get", "/api/downloader/queue"),
    ("get", "/openapi.json"),
];

pub fn document() -> Value {
    let mut paths = Map::new();
    for (method, path) in ROUTES {
        let entry = paths.entry(path).or_insert_with(|| json!({}));
        entry[method] = json!({ "responses": { "200": { "description": "OK" } } });
    }
    let field = |kind: &str| json!({ "type": kind });
    json!({
        "openapi": "3.1.0",
        "info": { "title": "Video to Transcript", "version": env!("CARGO_PKG_VERSION") },
        "paths": paths,
        "components": { "schemas": { "TranscribeRequest": { "type": "object", "properties": {
            "model": field("string"), "language": field("string"), "word_timestamps": field("boolean"),
            "start_seconds": field("number"), "end_seconds": field("number"), "vad": field("boolean"),
        } } } },
    })
}
