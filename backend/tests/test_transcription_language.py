from pathlib import Path
from types import SimpleNamespace

from fastapi.testclient import TestClient

from backend.main import app
from backend.pipeline import transcriber


client = TestClient(app)


def test_language_catalog_and_auto_backward_compatibility(monkeypatch):
    from backend import main

    captured = []
    monkeypatch.setattr(main, "start_worker", lambda *args: captured.append(args))
    catalog = client.get("/api/transcription/languages")
    assert catalog.status_code == 200
    assert {"en", "ta", "id"}.issubset(catalog.json()["languages"])
    openapi = client.get("/openapi.json").json()
    assert "language" in openapi["components"]["schemas"]["UrlRequest"]["properties"]
    assert "language" in openapi["components"]["schemas"]["TranscribeRequest"]["properties"]

    response = client.post("/api/process/url", json={"url": "https://youtu.be/example"})
    assert response.status_code == 202
    assert captured[-1][-1] is None


def test_explicit_language_is_forwarded_for_url_upload_and_send_to_transcript(tmp_path, monkeypatch):
    from backend import main

    captured = []
    monkeypatch.setattr(main, "start_worker", lambda *args: captured.append(args))
    url_response = client.post("/api/process/url", json={"url": "https://youtu.be/example", "language": "EN"})
    assert url_response.status_code == 202
    assert captured[-1][-1] == "en"

    upload_response = client.post(
        "/api/process/upload", data={"language": "fr"},
        files={"file": ("sample.wav", b"audio", "audio/wav")},
    )
    assert upload_response.status_code == 202
    assert captured[-1][-1] == "fr"

    source = tmp_path / "sample.mp4"
    source.write_bytes(b"existing video")
    monkeypatch.setattr(main.download_storage, "read_manifest", lambda _id: {
        "_directory": str(tmp_path.resolve()), "relative_path": source.name, "filename": source.name,
    })
    handoff = client.post("/api/downloader/transcribe/download-1", json={"model": "small", "language": "de"})
    assert handoff.status_code == 202
    assert captured[-1][-1] == "de"


def test_whisper_uses_explicit_language_and_transcribe_task(monkeypatch, tmp_path):
    calls = {}

    class Model:
        def transcribe(self, media, **kwargs):
            calls.update(media=media, **kwargs)
            return [SimpleNamespace(start=0, end=1, text="Hello")], SimpleNamespace(duration=1)

    monkeypatch.setattr(transcriber, "get_model", lambda _name: Model())
    assert transcriber.transcribe(tmp_path / "sample.wav", "medium", lambda _p: None, "en")[0]["text"] == "Hello"
    assert calls["language"] == "en"
    assert calls["task"] == "transcribe"

