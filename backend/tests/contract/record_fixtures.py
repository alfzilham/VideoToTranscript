"""Record API contract fixtures from the running Python backend (Windows).

Usage (repository root): .venv\\Scripts\\python.exe backend\\tests\\contract\\record_fixtures.py
Needs ffmpeg/ffprobe on PATH and network access (public sample video, YouTube, Whisper model).
Runs against temporary job state and a temporary download folder.
"""
from __future__ import annotations

import hashlib
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import httpx

REPO = Path(__file__).resolve().parents[3]
BACKEND_ROOT = REPO / "legacy" if (REPO / "legacy" / "backend").is_dir() else REPO
FIXTURES = Path(__file__).with_name("fixtures")
DIRECT_URL = "https://download.samplelib.com/mp4/sample-5s.mp4"
LONG_DIRECT_URL = "https://download.samplelib.com/mp4/sample-30s.mp4"
YOUTUBE_URL = "https://www.youtube.com/watch?v=jNQXAC9IVRw"
MAX_UPLOAD = 5 * 1024 * 1024
TERMINAL = {"done", "error", "cancelled", "interrupted"}
KEPT_HEADERS = ("content-type", "content-disposition", "content-range", "accept-ranges",
                "content-length", "x-error-code", "access-control-allow-origin")
UNKNOWN = "00000000-0000-4000-8000-000000000000"


class Recorder:
    def __init__(self, client: httpx.Client, temp: Path) -> None:
        self.client = client
        self.replacements = [(str(temp), "<TEMP>"), (str(Path.home()), "<HOME>"), (str(REPO), "<REPO>")]

    def clean(self, value):
        if isinstance(value, str):
            for old, new in self.replacements:
                value = value.replace(old, new).replace(old.replace("\\", "/"), new)
            return value
        if isinstance(value, list):
            return [self.clean(item) for item in value]
        if isinstance(value, dict):
            return {key: self.clean(item) for key, item in value.items()}
        return value

    def call(self, name: str, endpoint: str, job_id: str | None = None, *, known_bug: str | None = None,
             record: bool = True, **kwargs) -> httpx.Response:
        method, template = endpoint.split(" ", 1)
        path = template.replace("{id}", job_id) if job_id else template
        response = self.client.request(method, path, **kwargs)
        if not record:
            return response
        content_type = response.headers.get("content-type", "")
        if "json" in content_type:
            body = response.json()
        elif content_type.startswith("text/"):
            body = response.text
        else:
            body = {"binary": True, "length": len(response.content),
                    "sha256": hashlib.sha256(response.content).hexdigest()}
        request = {"path": path}
        if "json" in kwargs:
            request["json"] = kwargs["json"]
        if "data" in kwargs:
            request["form"] = kwargs["data"]
        if "files" in kwargs:
            filename, content = kwargs["files"]["file"]
            request["file"] = {"name": filename, "size": len(content)}
        if "headers" in kwargs:
            request["headers"] = kwargs["headers"]
        fixture = {
            "name": name, "endpoint": endpoint, "request": request, "status": response.status_code,
            "headers": {key: response.headers[key] for key in KEPT_HEADERS if key in response.headers},
            "body": body, "known_bug": known_bug,
        }
        text = json.dumps(self.clean(fixture), ensure_ascii=False, indent=2) + "\n"
        (FIXTURES / f"{name}.json").write_text(text, encoding="utf-8", newline="\n")
        print(f"{response.status_code} {name}", flush=True)
        return response

    def wait(self, path: str, predicate, timeout: float = 900) -> dict:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            body = self.client.get(path).json()
            if predicate(body):
                return body
            time.sleep(0.2)
        raise TimeoutError(path)


def make_media(temp: Path) -> tuple[bytes, bytes]:
    """Synthesise English speech with Windows SAPI; return (short wav, long wav)."""
    speech = temp / "speech.wav"
    script = (
        "Add-Type -AssemblyName System.Speech;"
        "$s = New-Object System.Speech.Synthesis.SpeechSynthesizer;"
        f"$s.SetOutputToWaveFile('{speech}');"
        "$s.Speak('This is a short test recording for the video to transcript project. "
        "The quick brown fox jumps over the lazy dog.');"
        "$s.Dispose()"
    )
    subprocess.run(["powershell", "-NoProfile", "-Command", script], check=True)
    short, long = temp / "short.wav", temp / "long.wav"
    base = ["ffmpeg", "-v", "error", "-y"]
    subprocess.run(base + ["-i", str(speech), "-ac", "1", "-ar", "16000", str(short)], check=True)
    subprocess.run(base + ["-stream_loop", "-1", "-i", str(short), "-t", "120", str(long)], check=True)
    return short.read_bytes(), long.read_bytes()


def record_transcription(rec: Recorder, short: bytes, long: bytes) -> None:
    status, cancel = "GET /api/status/{id}", "POST /api/jobs/{id}/cancel"
    upload = "POST /api/process/upload"
    rec.call("languages", "GET /api/transcription/languages")
    rec.call("worker_status_idle", "GET /api/worker/status")

    def post_upload(name, content, filename="speech.wav", record=True, **form):
        data = {"model": "small", "language": "en"} | form
        return rec.call(name, upload, files={"file": (filename, content)}, data=data, record=record)

    post_upload("upload_unsupported_type", b"text", "notes.txt")
    post_upload("upload_empty", b"")
    post_upload("upload_bad_model", short, model="huge")
    post_upload("upload_bad_language", short, language="zz")
    post_upload("upload_bad_range", short, start_seconds="1")
    post_upload("upload_too_large", b"0" * (MAX_UPLOAD + 1))
    rec.call("url_invalid", "POST /api/process/url", json={"url": "https://example.com/video"})

    job = post_upload("upload_accepted", short, word_timestamps="true").json()["job_id"]
    rec.call("result_not_ready", "GET /api/result/{id}", job)
    rec.wait(f"/api/status/{job}", lambda body: body["status"] in TERMINAL)
    rec.call("status_done", status, job)
    rec.call("job_detail_done", "GET /api/jobs/{id}", job)
    rec.call("result_done", "GET /api/result/{id}", job)
    rec.call("result_json_done", "GET /api/result/{id}/json", job)
    rec.call("cancel_terminal", cancel, job)

    active = post_upload("upload_long", long, record=False).json()["job_id"]
    queued = post_upload("upload_long_queued", long, record=False).json()["job_id"]
    rec.wait(f"/api/status/{active}", lambda body: body["status"] == "transcribing" or body["status"] in TERMINAL)
    rec.call("status_transcribing", status, active)
    rec.call("status_queued", status, queued)
    rec.call("jobs_list_busy", "GET /api/jobs")
    rec.call("worker_status_busy", "GET /api/worker/status")
    rec.call("cancel_queued", cancel, queued)
    rec.call("cancel_active", cancel, active)
    rec.wait(f"/api/status/{active}", lambda body: body["status"] in TERMINAL)
    rec.call("status_after_active_cancel", status, active, known_bug="B1")

    rec.call("status_unknown", status, UNKNOWN)
    rec.call("job_unknown", "GET /api/jobs/{id}", UNKNOWN)
    rec.call("result_unknown", "GET /api/result/{id}", UNKNOWN)
    rec.call("result_json_unknown", "GET /api/result/{id}/json", UNKNOWN)
    rec.call("cancel_unknown", cancel, UNKNOWN)

    url_job = rec.call("url_accepted", "POST /api/process/url",
                       json={"url": YOUTUBE_URL, "model": "small", "language": "en"}).json()["job_id"]
    final = rec.wait(f"/api/status/{url_job}", lambda body: body["status"] in TERMINAL)
    rec.call("url_status_final", status, url_job)
    if final["status"] == "done":
        rec.call("url_result_done", "GET /api/result/{id}", url_job)

    foreign = rec.call("url_foreign_origin", "POST /api/process/url", known_bug="B4",
                       headers={"Origin": "https://evil.example", "Host": "evil.example"},
                       json={"url": YOUTUBE_URL}).json()
    if "job_id" in foreign:
        rec.client.post(f"/api/jobs/{foreign['job_id']}/cancel")
        rec.wait(f"/api/status/{foreign['job_id']}", lambda body: body["status"] in TERMINAL)


def record_downloader(rec: Recorder) -> None:
    inspect, download = "POST /api/downloader/inspect", "POST /api/downloader/download"
    state = "GET /api/downloader/status/{id}"
    rec.call("history_empty", "GET /api/downloader/history")
    rec.call("inspect_invalid_url", inspect, json={"url": "ftp://example.com/a.mp4"})
    rec.call("inspect_private_address", inspect, json={"url": "http://127.0.0.1/a.mp4"})
    rec.call("inspect_unsupported_platform", inspect, json={"url": "https://whop.com/some-course"})
    rec.call("inspect_youtube", inspect, json={"url": YOUTUBE_URL})
    rec.call("download_unknown_inspection", download, json={"inspection_id": UNKNOWN, "format_id": "original"})

    inspection = rec.call("inspect_direct", inspect, json={"url": DIRECT_URL}).json()["inspection_id"]
    rec.call("download_bad_format", download, json={"inspection_id": inspection, "format_id": "nope"})
    job = rec.call("download_accepted", download,
                   json={"inspection_id": inspection, "format_id": "original"}).json()["job_id"]
    rec.wait(f"/api/downloader/status/{job}", lambda body: body["status"] in TERMINAL)
    rec.call("download_status_done", state, job)
    rec.call("download_result", "GET /api/downloader/result/{id}", job)
    rec.call("download_file", "GET /api/downloader/file/{id}", job)
    rec.call("preview_full", "GET /api/downloader/preview/{id}", job)
    rec.call("preview_range", "GET /api/downloader/preview/{id}", job, headers={"Range": "bytes=0-99"})
    rec.call("preview_bad_range", "GET /api/downloader/preview/{id}", job, headers={"Range": "bytes=999999999-"})
    rec.call("download_metadata", "GET /api/downloader/metadata/{id}", job)
    rec.call("history_one", "GET /api/downloader/history")
    rec.call("download_cancel_terminal", "POST /api/downloader/cancel/{id}", job)

    handoff = rec.call("download_transcribe", "POST /api/downloader/transcribe/{id}", job,
                       json={"model": "small"}).json()["job_id"]
    rec.wait(f"/api/status/{handoff}", lambda body: body["status"] in TERMINAL)

    long_id = rec.call("inspect_long", inspect, record=False,
                       json={"url": LONG_DIRECT_URL}).json()["inspection_id"]
    body = {"inspection_id": long_id, "format_id": "original"}
    first = rec.call("long_first", download, record=False, json=body).json()["job_id"]
    second = rec.call("long_second", download, record=False, json=body).json()["job_id"]
    rec.call("download_status_queued", state, second)
    rec.call("download_queue_busy", "GET /api/downloader/queue")
    rec.call("download_cancel_queued", "POST /api/downloader/cancel/{id}", second)
    rec.wait(f"/api/downloader/status/{first}", lambda item: item["status"] in TERMINAL)

    rec.call("download_status_unknown", state, UNKNOWN)
    rec.call("download_result_unknown", "GET /api/downloader/result/{id}", UNKNOWN)
    rec.call("download_file_unknown", "GET /api/downloader/file/{id}", UNKNOWN)
    rec.call("download_cancel_unknown", "POST /api/downloader/cancel/{id}", UNKNOWN)
    rec.call("transcribe_unknown", "POST /api/downloader/transcribe/{id}", UNKNOWN, json={})
    rec.call("download_result_invalid_id", "GET /api/downloader/result/{id}", "not-a-uuid", known_bug="B5")
    rec.call("transcribe_invalid_id", "POST /api/downloader/transcribe/{id}", "not-a-uuid",
             known_bug="B5", json={})


def main() -> int:
    temp = Path(tempfile.mkdtemp(prefix="vtt-contract-"))
    shutil.rmtree(FIXTURES, ignore_errors=True)
    FIXTURES.mkdir(parents=True)
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    env = os.environ | {
        "VTT_JOB_STATE_DB": str(temp / "jobs.sqlite3"),
        "VTT_DOWNLOAD_DIR": str(temp / "downloads"),
        "VTT_MAX_UPLOAD_BYTES": str(MAX_UPLOAD),
        "PYTHONDONTWRITEBYTECODE": "1",
    }
    log = (temp / "server.log").open("w", encoding="utf-8")
    server = subprocess.Popen(
        [sys.executable, "-m", "uvicorn", "backend.main:app", "--host", "127.0.0.1", "--port", str(port)],
        cwd=BACKEND_ROOT, env=env, stdout=log, stderr=subprocess.STDOUT,
    )
    try:
        with httpx.Client(base_url=f"http://127.0.0.1:{port}", timeout=300) as client:
            for _ in range(300):
                try:
                    client.get("/api/worker/status")
                    break
                except httpx.TransportError:
                    time.sleep(0.2)
            rec = Recorder(client, temp)
            short, long = make_media(temp)
            record_transcription(rec, short, long)
            record_downloader(rec)
    finally:
        server.terminate()
        server.wait(timeout=30)
        log.close()
        print(f"server log: {temp / 'server.log'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
