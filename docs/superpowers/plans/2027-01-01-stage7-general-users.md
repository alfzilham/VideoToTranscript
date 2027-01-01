# Stage 7: Ready for General Users Implementation Plan

> Executed natively in one session (Developer Agent). Spec: docs/pm/02, docs/pm/04.

**Goal:** A Windows folder that a person without developer tools unzips and double-clicks.

## Review Focus
- A damaged or tampered download is refused and leaves nothing behind.
- A folder with spaces or non-ASCII letters, without admin rights, works.
- No Vulkan device: CPU is used. No AVX2: the compatible build is started.
- A second double-click opens the browser instead of failing.

## Tasks
1. `envfile` (C3) and packaged-folder paths. Tests: `tests/general.rs`.
2. `services/components.rs`: pinned URL + SHA-256, download on first need, `GET /api/system`, download and yt-dlp update endpoints.
3. `services/device.rs`: list GPUs, prefer discrete, manual choice saved in `settings.json`.
4. Launcher: open the browser, second start, AVX2 hand-over to `vtt-compat.exe`.
5. Setup panel in the UI; `scripts/package.ps1`; run the package from a folder with spaces and Unicode.
