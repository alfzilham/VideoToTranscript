# Stage 4: Rust Downloader Implementation Plan

> Executed natively in one session (Developer Agent). Spec: docs/pm/02 (D2, D6, D7), docs/pm/04.

**Goal:** Port `/api/downloader/*` to Rust with the same paths and JSON shapes, SSRF protection kept, B3, B5, C4 fixed.

**Architecture:** `services/downloader/` holds adapters and the job worker; `controllers/downloader.rs` holds the HTTP layer. HTTP goes through one guarded client (public addresses only, ports 80/443, every redirect checked).

## Global Constraints
- Manifests stay `downloads/<date>/<job_id>/manifest.json`; job records stay `downloads/.jobs/<job_id>.json` (D7).
- YouTube uses the yt-dlp binary, never pytubefix (D2).
- Errors keep the legacy `detail` text and `X-Error-Code` header.

## Review Focus
- A redirect or DNS answer pointing at a private address is refused.
- Cancel during download, mux or validation leaves no job folder and reports `cancelled`.
- Manifest or metadata names with `..`, Unicode or reserved Windows names stay inside the job folder.

## Tasks
1. **Guarded fetch and storage** (`net.rs`, `naming.rs`, `storage.rs`; tests `tests/downloader_core.rs`): `is_global(IpAddr)`, `Guard::check(url)`, `Fetcher::open`, `safe_media_filename`, `Library::{directory,save,read,list,media}`.
2. **Jobs and validation** (`jobs.rs`, `validator.rs`; tests `tests/downloader_jobs.rs`): `DownloadManager::{start,get,cancel,worker_status}`; restart marks `interrupted`.
3. **Adapters** (`direct.rs`, `manifest.rs`, `youtube.rs`, `drive.rs`, `twitch.rs`; tests `tests/downloader_adapters.rs`, local HTTP server and generated media): `Downloader::{inspect,select,download}`.
4. **HTTP** (`controllers/downloader.rs`; tests `tests/downloader_http.rs` against the contract fixtures), worker status.
5. **Auth commands** (`auth.rs`): `vtt-backend auth google-drive|twitch`, replacing the Python helpers.

## Findings during execution
- reqwest creates its timers when `send()` is called, so the call needs the download runtime entered.
- A stream download has no reliable total; per-segment `Content-Length` must not be used as one (found in the real HLS smoke test).
- `GET /result/{id}` keeps `relative_path` (the recorded contract has it); metadata and history omit it.
- `VTT_DOWNLOAD_DIR` defaults to `downloads` under the working directory: the launch scripts must start the server from the repository root (stage 5 and 7).
- Real smoke test: direct download and HLS inspect/cancel work; YouTube inspect is refused by YouTube ("Sign in to confirm you're not a bot") and is not circumvented. Google Drive and Twitch are tested against local stand-ins only until the owner provides credentials.
