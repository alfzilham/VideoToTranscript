# API

Basis: `http://127.0.0.1:8000`. Ringkasan mesin: `GET /openapi.json`. Galat berbentuk `{"detail": "..."}`; downloader menambah header `X-Error-Code`.

## Transkripsi

| Method | Path | Fungsi |
|---|---|---|
| POST | `/api/process/url` | `{url, model, language?, word_timestamps?, start_seconds?, end_seconds?, vad?, subtitles?}` -> `{job_id}` |
| POST | `/api/process/upload` | Multipart `file` dan opsi yang sama (kecuali `subtitles`) |
| GET | `/api/status/{job_id}` | Status, tahap, progres, posisi antrean |
| GET | `/api/jobs`, `/api/jobs/{job_id}` | Daftar dan detail job |
| POST | `/api/jobs/{job_id}/cancel` | Batalkan |
| DELETE | `/api/jobs/{job_id}` | Hapus job yang sudah selesai (409 bila belum) |
| GET | `/api/history` | Transkrip selesai, terbaru dulu |
| GET | `/api/result/{job_id}` | Teks, nama file, kata |
| GET | `/api/result/{job_id}/{json,srt,vtt}` | Ekspor |
| GET | `/api/worker/status` | Kedua antrean |
| GET | `/api/transcription/languages` | Kode bahasa |

`model`: `small` atau `medium`. `language` kosong berarti deteksi otomatis.

## Downloader (`/api/downloader`)

| Method | Path | Fungsi |
|---|---|---|
| POST | `/inspect` | `{url}` -> `inspection_id` dan daftar format |
| POST | `/download` | `{inspection_id, format_id}` -> `job_id` |
| GET | `/status/{job_id}`, `/queue` | Progres dan antrean |
| POST | `/cancel/{job_id}` | Batalkan |
| GET | `/result/{job_id}`, `/metadata/{job_id}` | Manifest |
| GET | `/file/{job_id}`, `/preview/{job_id}` | File (preview mendukung `Range`) |
| GET | `/history` | Unduhan selesai |
| DELETE | `/history/{job_id}` | Hapus unduhan (409 bila belum selesai) |
| POST | `/transcribe/{job_id}` | Transkripsi file hasil unduhan |

## Sistem

| Method | Path | Fungsi |
|---|---|---|
| GET | `/api/system` | Komponen, GPU, perangkat terpilih |
| POST | `/api/system/device` | `{device: "auto" \| "cpu" \| "<nomor>"}` |
| POST | `/api/system/components/{key}` | Unduh komponen |
| POST | `/api/system/ytdlp/update` | Perbarui yt-dlp |

## Klien eksternal

TimChao dan ClipUp memakai API ini tanpa perubahan kode. Keduanya berbagi satu instance dan antreannya.
