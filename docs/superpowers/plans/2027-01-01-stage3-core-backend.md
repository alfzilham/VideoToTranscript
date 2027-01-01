# Stage 3: Core Rust Backend Implementation Plan

**Goal:** Rust (Axum) backend for the transcription pipeline that passes the transcription contract fixtures.

**Architecture:** MVC. `models` (job, SQLite store), `views` (JSON shapes), `controllers` (HTTP), `services` (queue, whisper, ffmpeg, yt-dlp, security). The queue talks to the engine through traits, so queue and HTTP tests use fakes.

**Spec:** docs/pm/02_RENCANA_REWRITE_v0.1.0.md, docs/pm/04_RENCANA_EKSEKUSI_v0.1.0.md, backend/tests/contract/fixtures/.

## Global constraints

- API paths, JSON shapes, status codes and Indonesian error texts as in the fixtures (TimChao, ClipUp).
- Fixtures marked `known_bug` are not reproduced.
- New queue database (`job-state-v2.sqlite3`); the old one is not migrated (D7).
- Bind 127.0.0.1:8000. One transcription worker.

## Review focus

1. Cancel at each stage ends as `cancelled` and removes the work folder and child processes.
2. Restart: active job becomes `interrupted`, queued jobs with inputs continue.
3. Unicode, spaces and illegal Windows names in upload file names.
4. Foreign Origin/Host rejected; local clients without Origin accepted.
5. Full disk or oversized upload leaves no partial files.

## Tasks (test first in each)

1. **Models** `models/{job,store}.rs`: `JobStatus`, `Job`, `JobStore::{open,create,get,list,active,queued,claim_next,set_stage,set_progress,finish,cancel_queued,recover}`. Tests: FIFO order, terminal state is final, restart recovery, C5 (queued job has stage `queued`), C6 (`active`/`queued` never read finished rows).
2. **Pure services** `services/{formatter,security}.rs`: `format_segments`, `safe_filename`, `is_youtube_url`, `is_allowed_request(host, origin, port, extra)`. Tests include B4 cases and reserved names.
3. **Queue** `services/queue.rs`: `Engines { transcriber, extractor, fetcher }` traits, `Queue::{start,submit,cancel}`, `CancelToken`. Tests with fakes: done, error, B1 (cancel while transcribing), B2 (cancel while downloading), queued cancel, work folder removed.
4. **HTTP** `routes.rs`, `controllers/`, `views/`: all `/api` transcription routes. Tests: contract fixtures (status, keys, types, detail text) for upload, url, status, jobs, cancel, result, languages, worker status; B4 through the router; upload limit.
5. **Adapters** `services/{whisper,ffmpeg,ytdlp}.rs`, `config.rs`, `main.rs`. Tests: ffmpeg extraction and clip on generated media, cancel kills the child, yt-dlp output parsing, real-model end-to-end upload (`--ignored`) with word timestamps compared to `result_done.json`.

Deviation from legacy: a rejected upload (400/413/415/422) creates no job row.

## Findings during execution

- Heuristic token times (t0/t1) were up to 1.58 s off the legacy backend. DTW alignment (t_dtw) matches it within 0.08 s on the end-to-end sample and needs flash attention off, which also cut a 158.8 s transcription from 61-67 s to 22-23 s on the Radeon iGPU.
