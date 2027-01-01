# Stage 5: Astro Frontend Implementation Plan

> Executed natively in one session (Developer Agent). Spec: docs/pm/02 (D4, D5), docs/pm/04.

**Goal:** `/` and `/downloader` on Astro with the same look, served by the Rust binary, every job state labelled (C1, C2).

**Architecture:** Static Astro, plain TypeScript. `models/` holds pure logic and the API client, `controllers/` the page behaviour, `views/` the markup. Production is same origin; the dev server proxies `/api`.

## Review Focus
- Remote text (titles, error messages) is written with `textContent`, never as HTML.
- A job that ends `cancelled` or `interrupted` stops polling and says why.
- A page reload during a job resumes it; a backend restart does not leave a spinner.

## Tasks
1. **Models** (`frontend/src/models/*`, tests `frontend/tests/models.test.ts` with `node --test`): status labels, input validation, formatting.
2. **Polling** (`controllers/poll.ts`, `tests/poll.test.ts`): stops on a terminal state; gives up after 4 failures.
3. **Pages** (`views/`, `pages/`, `controllers/transcribe.ts`, `controllers/downloader.ts`, `styles/global.css`).
4. **Serving** (backend `VTT_FRONTEND_DIR`, default `frontend/dist`; test in `tests/http.rs`), `scripts/start.ps1`, `scripts/dev.ps1`.
5. **Browser test** of both pages against the release server.
