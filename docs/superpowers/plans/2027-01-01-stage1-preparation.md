# Stage 1 (Preparation) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (method supplied by the owner: one Developer Agent, runs continuously).

**Goal:** Branch and backup the repo, record API contract fixtures from the Python backend, check the Windows toolchain, move the old code to `legacy/` with the 36 old tests still passing.

**Spec:** `docs/pm/04_RENCANA_EKSEKUSI_v0.1.0.md` (stage 1), `docs/pm/02_RENCANA_REWRITE_v0.1.0.md`

**Tech Stack:** Python 3.11 (uv), pytest, httpx, real uvicorn server.

## Global Constraints
- Branch `rewrite/v0.1.0`; stage branch `stage1/preparation`, PR into `rewrite/v0.1.0`.
- `git bundle` backup outside the project folder.
- Never read out or commit `.env`, OAuth client files, tokens.
- Delete nothing in `downloads/`. Fixture runs use a temporary `VTT_DOWNLOAD_DIR` and `VTT_JOB_STATE_DB`.
- D6: API paths and JSON shapes are kept. D7: old manifests in root `downloads/` stay readable.

## Review Focus
- Fixtures must not contain the owner's user folder path, tokens, or signed CDN URLs.
- Fixtures that capture audit bugs (B1-B5) are marked `known_bug`, so Rust tests do not copy them.
- After the move, the legacy default download folder is still the root `downloads/`.
- `backend/main.py` must stay tracked although `.gitignore` ignores `main.py`.

### Task 1: Branch, backup, toolchain record
- [ ] `git checkout -b rewrite/v0.1.0`; `git bundle create ..\VideoToTranscript-backup-2027-01-01.bundle --all`; `git bundle verify` reports complete history
- [ ] Write `docs/pm/05_TOOLCHAIN.md` with found versions and missing tools
- [ ] Python venv + `backend/requirements-dev.txt`; run `pytest backend/tests -q` before any change; expected: 36 passed

### Task 2: Contract fixtures
**Files:** Create `backend/tests/contract/test_fixture_coverage.py`, `backend/tests/contract/record_fixtures.py`, `backend/tests/contract/fixtures/*.json`

**Interfaces:** Produces one JSON file per case: `{"name","endpoint":"METHOD /path/{id}","request":{...},"status":int,"headers":{...},"body":...,"known_bug":null|"B4"}`.

- [ ] Write `test_every_endpoint_has_a_success_fixture`: for each of the 18 `METHOD path` pairs in the API contract (document 02) assert a fixture with 2xx status exists; `test_fixtures_have_no_private_paths`: no fixture contains `Users\\`, `Users/` or `Bearer `
- [ ] Run: FAIL (no fixtures)
- [ ] Write the recorder: start uvicorn on a free port with temporary state, generate speech media (Windows SAPI + ffmpeg), use one public direct video and one short YouTube video, record success and error cases, including queued/cancel states
- [ ] Record; run coverage tests: PASS
- [ ] Commit

### Task 3: Move old code to legacy/
**Files:** `git mv backend frontend main.py pyproject.toml uv.lock` into `legacy/`; `backend/tests/contract/` stays at `backend/tests/contract/`. Modify `legacy/backend/downloader/storage.py` (default ROOT = repo root `downloads/`), `.gitignore`, `README.md` run commands.
- [ ] Write `legacy/backend/tests/test_legacy_layout.py::test_default_download_dir_is_repo_root_downloads`; run: FAIL after move
- [ ] Fix `storage.ROOT`; run `pytest backend/tests -q` inside `legacy/`: 37 passed (36 old + 1)
- [ ] Start the moved backend, GET `/api/worker/status` returns 200
- [ ] `graphify update .`, commit, push, open PR into `rewrite/v0.1.0`, merge
