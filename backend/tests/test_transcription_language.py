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
    assert captured[-1][6] is None
    assert captured[-1][7:] == (False, None, None)


def test_explicit_language_is_forwarded_for_url_upload_and_send_to_transcript(tmp_path, monkeypatch):
    from backend import main

    captured = []
    monkeypatch.setattr(main, "start_worker", lambda *args: captured.append(args))
    url_response = client.post("/api/process/url", json={"url": "https://youtu.be/example", "language": "EN"})
    assert url_response.status_code == 202
    assert captured[-1][6] == "en"

    upload_response = client.post(
        "/api/process/upload", data={"language": "fr"},
        files={"file": ("sample.wav", b"audio", "audio/wav")},
    )
    assert upload_response.status_code == 202
    assert captured[-1][6] == "fr"

    source = tmp_path / "sample.mp4"
    source.write_bytes(b"existing video")
    monkeypatch.setattr(main.download_storage, "read_manifest", lambda _id: {
        "_directory": str(tmp_path.resolve()), "relative_path": source.name, "filename": source.name,
    })
    handoff = client.post("/api/downloader/transcribe/download-1", json={"model": "small", "language": "de"})
    assert handoff.status_code == 202
    assert captured[-1][6] == "de"


def test_whisper_uses_explicit_language_and_transcribe_task(monkeypatch, tmp_path):
    calls = {}

    class Model:
        def transcribe(self, media, **kwargs):
            calls.update(media=media, **kwargs)
            word = SimpleNamespace(word=" Hello", start=0.1, end=0.8, probability=0.98)
            return [SimpleNamespace(start=0, end=1, text="Hello", words=[word])], SimpleNamespace(duration=1)

    monkeypatch.setattr(transcriber, "get_model", lambda _name: Model())
    result = transcriber.transcribe(tmp_path / "sample.wav", "medium", lambda _p: None, "en", True, 30)
    assert result[0]["text"] == "Hello"
    assert result[0]["start"] == 30
    assert result[0]["words"] == [{"word": " Hello", "start": 30.1, "end": 30.8, "probability": 0.98}]
    assert calls["language"] == "en"
    assert calls["task"] == "transcribe"
    assert calls["word_timestamps"] is True


def test_word_timestamp_api_and_clip_range_validation(tmp_path, monkeypatch):
    from backend import main

    captured = []
    monkeypatch.setattr(main, "start_worker", lambda *args: captured.append(args))
    accepted = client.post("/api/process/url", json={
        "url": "https://youtu.be/example", "word_timestamps": True, "start_seconds": 12.5, "end_seconds": 20,
    })
    assert accepted.status_code == 202
    assert captured[-1][7:] == (True, 12.5, 20)
    assert client.post("/api/process/url", json={
        "url": "https://youtu.be/example", "start_seconds": 10,
    }).status_code == 422
    assert client.post("/api/process/url", json={
        "url": "https://youtu.be/example", "start_seconds": 12, "end_seconds": 11,
    }).status_code == 422

    path = tmp_path / "source.mkv"
    path.write_bytes(b"local existing download")
    monkeypatch.setattr(main.download_storage, "read_manifest", lambda _id: {
        "_directory": str(tmp_path.resolve()), "relative_path": path.name, "filename": path.name,
    })
    handoff = client.post("/api/downloader/transcribe/download-1", json={
        "model": "medium", "language": "en", "word_timestamps": True,
        "start_seconds": 60, "end_seconds": 75,
    })
    assert handoff.status_code == 202
    assert captured[-1][7:] == (True, 60.0, 75.0)


def test_word_level_result_persists_and_exports_source_timestamps(tmp_path, monkeypatch):
    from backend import main

    source = tmp_path / "existing-source.mkv"
    source.write_bytes(b"existing local footage")
    workdir = tmp_path / "job-work"
    workdir.mkdir()
    extracted = {}

    def fake_extract(source_path, destination, cancel_event, start, end):
        extracted.update(source=source_path, start=start, end=end)
        destination.write_bytes(b"selected audio only")
        return destination

    def fake_transcribe(media, model, callback, language=None, word_timestamps=False, timestamp_offset=0):
        assert word_timestamps is True and timestamp_offset == 120.0
        callback(90)
        return [{"start": 120.2, "end": 121.1, "text": " Hello there", "words": [
            {"word": " Hello", "start": 120.2, "end": 120.6, "probability": 0.97},
            {"word": " there", "start": 120.61, "end": 121.1, "probability": 0.93},
        ]}]

    monkeypatch.setattr(main, "extract_audio", fake_extract)
    monkeypatch.setattr(main, "transcribe", fake_transcribe)
    job = main.store.create("extracting")
    main.run_job(job.id, workdir, source, None, "medium", "clip.mkv", word_timestamps=True,
                 start_seconds=120.0, end_seconds=130.0)

    assert extracted == {"source": source, "start": 120.0, "end": 130.0}
    result = client.get(f"/api/result/{job.id}").json()
    assert result["transcript"] == "[00:02:00] Hello there"
    assert result["word_timestamps_enabled"] is True
    assert result["words"][0]["start"] == 120.2
    export = client.get(f"/api/result/{job.id}/json").json()
    assert export["job_id"] == job.id and len(export["words"]) == 2


def test_migrate_existing_job_database_adds_word_storage(tmp_path):
    import sqlite3
    from backend.jobs import JobStore

    db = tmp_path / "legacy.sqlite3"
    with sqlite3.connect(db) as connection:
        connection.execute("CREATE TABLE jobs (id TEXT PRIMARY KEY,pipeline TEXT NOT NULL,status TEXT NOT NULL,stage TEXT NOT NULL,progress INTEGER NOT NULL DEFAULT 0,error_message TEXT,transcript TEXT,filename_suggestion TEXT,payload_json TEXT,created_at REAL NOT NULL,updated_at REAL NOT NULL)")
    store = JobStore(db)
    job = store.create("transcribing")
    words = [{"word": " test", "start": 0.1, "end": 0.2, "probability": 0.9}]
    store.update(job.id, status="done", transcript="[00:00:00] test", words=words, filename_suggestion="test.txt")
    assert store.get(job.id).words == words

