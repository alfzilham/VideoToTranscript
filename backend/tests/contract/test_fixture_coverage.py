"""The recorded contract must cover every endpoint and leak nothing private."""
from __future__ import annotations

import json
from pathlib import Path

FIXTURES = Path(__file__).with_name("fixtures")

ENDPOINTS = (
    "POST /api/process/url",
    "POST /api/process/upload",
    "GET /api/status/{id}",
    "GET /api/result/{id}",
    "GET /api/result/{id}/json",
    "GET /api/jobs",
    "GET /api/jobs/{id}",
    "POST /api/jobs/{id}/cancel",
    "GET /api/worker/status",
    "GET /api/transcription/languages",
    "POST /api/downloader/inspect",
    "POST /api/downloader/download",
    "POST /api/downloader/transcribe/{id}",
    "POST /api/downloader/cancel/{id}",
    "GET /api/downloader/status/{id}",
    "GET /api/downloader/result/{id}",
    "GET /api/downloader/file/{id}",
    "GET /api/downloader/preview/{id}",
    "GET /api/downloader/metadata/{id}",
    "GET /api/downloader/history",
    "GET /api/downloader/queue",
)


def _load() -> list[dict]:
    return [json.loads(path.read_text(encoding="utf-8")) for path in sorted(FIXTURES.glob("*.json"))]


def test_every_endpoint_has_a_success_fixture():
    covered = {item["endpoint"] for item in _load() if 200 <= item["status"] < 300}
    assert sorted(set(ENDPOINTS) - covered) == []


def test_fixtures_have_no_private_data():
    for path in sorted(FIXTURES.glob("*.json")):
        text = path.read_text(encoding="utf-8")
        for needle in ("Users\\\\", "Users/", "Bearer ", "googlevideo.com"):
            assert needle not in text, f"{path.name} contains {needle!r}"
