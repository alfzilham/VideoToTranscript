# Laporan Audit VideoToTranscript (2027-01-01)

Basis: commit 3723984 (branch main), release v1.0.0 dan v1.1.0.

## Cara verifikasi
- Tes dijalankan pada salinan kode di Linux, Python 3.10 (project memakai Windows, 3.11). Versi sebagian library berbeda.
- Hasil: 36 tes backend lolos. UI tidak diuji di browser.

## Alur sistem saat ini
1. Transkripsi: URL YouTube (yt-dlp) atau upload -> ffmpeg WAV 16 kHz mono -> faster-whisper (small/medium, CPU int8) -> teks `[HH:MM:SS]`, opsional kata per kata (JSON). Antrean FIFO satu worker, SQLite di `~/.video-to-transcript/job-state.sqlite3`.
2. Downloader: direct, YouTube (pytubefix), Google Drive (OAuth), Twitch Clips, HLS/DASH VOD -> FFprobe, full decode, SHA-256 -> `downloads/YYYY-MM-DD/<job-id>/`. Antrean terpisah, status di `downloads/.jobs/`.
3. Klien eksternal: TimChao dan ClipUp memakai API ini.
4. "0 AI": tidak ada API AI cloud, tetapi Whisper adalah model AI lokal.

## Bug terbukti lewat pengujian
| ID | Prioritas | Masalah | Lokasi |
|----|-----------|---------|--------|
| B1 | Tinggi | Batal saat transkripsi tercatat `error`; InterruptedError dibungkus TranscriptionFailure | backend/pipeline/transcriber.py |
| B2 | Tinggi | Batal saat unduh yt-dlp tercatat `error`; yt-dlp mengubahnya menjadi UnavailableVideoError | backend/pipeline/downloader.py |
| B3 | Tinggi | Memilih MP4 non-terbaik tetap bernama `.mkv`; nama ditimpa `refreshed.filename` | backend/downloader/router.py (download_source) |
| B4 | Sedang | POST dengan Origin dan Host asing diterima (202); tidak ada pemeriksaan asal request | backend/main.py |
| B5 | Rendah | ID tidak valid pada `/api/downloader/result/` dan `/transcribe/` menghasilkan 500 | backend/downloader/storage.py |

## Temuan dari pembacaan kode (belum diuji)
| ID | Prioritas | Masalah |
|----|-----------|---------|
| C1 | Tinggi | UI transkripsi tidak menangani `cancelled`/`interrupted`: polling terus, form terkunci. UI downloader sama untuk `interrupted` |
| C2 | Sedang | Label progres kosong untuk `queued`, `preparing`, `cancelling`, `muxing` |
| C3 | Sedang | `backend/.env` tidak dimuat kode |
| C4 | Sedang | Mux HLS/DASH memakai `stderr=PIPE` tanpa timeout (risiko macet) |
| C5 | Rendah | Job antrean menampilkan stage `extracting`/`downloading`, bukan `queued` |
| C6 | Rendah | `worker_status` membaca seluruh riwayat job (0,36 detik pada 500 job, terukur) |

## Disk
- `downloads/` sekitar 20 GB, `tmp/` 1,4 GB.
- Tidak ada fitur hapus riwayat; file parsial tidak dibersihkan saat restart (ada sisa folder `.tracks`).

## Saran fitur
Export SRT/VTT, filter VAD, tombol batal dan posisi antrean, riwayat transcript, hapus file dan pembersihan otomatis, upload batch, opsi subtitle bawaan YouTube, peluncur satu klik.
