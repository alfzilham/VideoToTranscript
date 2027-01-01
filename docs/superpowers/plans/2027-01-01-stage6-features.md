# Stage 6: New Features Implementation Plan

> Executed natively in one session (Developer Agent). Spec: docs/pm/02 phase 5, docs/pm/04.

**Goal:** SRT/VTT, VAD, cancel + queue position, history, delete + cleanup, batch upload, YouTube subtitles, each with a test.

**Architecture:** Existing endpoints keep their shapes; features are new endpoints and new optional request fields (`vad`, `subtitles`).

## Global Constraints
- Nothing of the user's is deleted unless they ask; age-based cleanup is opt-in (`VTT_RETENTION_DAYS`, default 0 = off).
- Delete is refused for unfinished jobs (409).

## Review Focus
- Delete of a running job or download is refused and removes nothing.
- VAD word times are on the original timeline, not the condensed audio.
- A video without usable subtitles is transcribed instead of failing.
- Auto-translated YouTube captions are never taken for the spoken text.

## Interfaces
- `Segment { start, end, text, words }`; `formatter::{to_srt, to_vtt}`.
- `vad::condense(samples, speech) -> (Vec<f32>, Timeline)`, `Timeline::original(seconds)`.
- `subtitles::{choose_track(info, language) -> Option<Track>, parse_json3(text) -> Vec<Segment>}`; `Engine::subtitles(...)`.
- `GET /api/history`, `GET /api/result/{id}/{srt,vtt}`, `DELETE /api/jobs/{id}`, `DELETE /api/downloader/history/{id}`.
- `JobStore::{delete, purge_older_than}`, `DownloadManager::{delete, purge_older_than}`.
