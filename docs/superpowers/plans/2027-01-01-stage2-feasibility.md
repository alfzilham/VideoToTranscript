# Stage 2 Feasibility Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Decide gate D1 (whisper-rs) with measurements, and prove yt-dlp + Deno from Rust and a Windows package.

**Architecture:** A throwaway crate in `spikes/stage2/` plus a benchmark script. The same 16 kHz mono audio goes to whisper-rs (CPU, Vulkan) and faster-whisper (legacy settings: int8, beam 5, min(8, cores) threads).

**Tech Stack:** Rust, whisper-rs 0.16 (`vulkan` feature), libclang wheel, shaderc/Vulkan headers from conda-forge (no admin).

**Spec:** `docs/pm/02_RENCANA_REWRITE_v0.1.0.md` Fase 1; `docs/pm/04_RENCANA_EKSEKUSI_v0.1.0.md` tahap 2.

## Global Constraints
- Gate: Windows build succeeds; CPU processing time at most 1.2x faster-whisper; feature parity (segments, word timestamps, language detection, id/en); falls back to CPU correctly without Vulkan. If it fails: stop and report.
- Models: small and medium. Languages: en and id.
- ct2rs is measured only if whisper-rs fails the gate (it is the fallback option in D1); faster-whisper is the required baseline.

## Review Focus
- PC without Vulkan loader: the Vulkan build must still start.
- Paths with spaces and Unicode for model and media.
- CPU without AVX2: build flags must not require the build machine's CPU.
- GPU index order: discrete GPU must be selectable.
- yt-dlp blocked by YouTube: error text reaches the caller intact.

### Task 1: Toolchain and benchmark media
**Files:** Create `spikes/stage2/env.ps1`, `spikes/stage2/fetch_media.py`
- [ ] env.ps1 sets LIBCLANG_PATH, CMAKE, VULKAN_SDK, PATH from `D:\Workspace\tools\vtt-build`
- [ ] fetch_media.py builds `en.wav` and `id.wav` (2-3 min, 16 kHz mono) plus reference text from google/fleurs (CC-BY 4.0) into `tmp/bench/`
### Task 2: whisper-rs prototype and benchmark
**Files:** Create `spikes/stage2/Cargo.toml`, `src/main.rs`, `bench_faster_whisper.py`, `bench.ps1`
- [ ] CLI: `vtt-spike <model.bin> <wav> <cpu|gpu> [lang]` prints JSON {language, load_s, transcribe_s, segments[{start,end,text,words}]}
- [ ] bench.ps1 records time, peak working set, WER against the reference for every engine/model/language
### Task 3: CPU fallback and portability
- [ ] Run the Vulkan build with Vulkan disabled; check the binary's DLL imports; check CPU build flags
### Task 4: yt-dlp + Deno from Rust, and trial package
- [ ] `vtt-spike ytdlp <url>` runs yt-dlp with Deno, returns title or stderr
- [ ] Zip the release build with ffmpeg; run it from a folder with spaces and Unicode with a minimal PATH
### Task 5: Record the verdict in `docs/pm/06_UJI_KELAYAKAN.md`
