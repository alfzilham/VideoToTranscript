# Arsitektur

Satu proses Rust (Axum + Tokio) di `127.0.0.1` yang menyajikan API dan halaman Astro hasil build.

```text
frontend/src/   pages, views (markup), models (logika murni, klien API), controllers (perilaku halaman)
backend/src/    routes, controllers (HTTP), views (bentuk JSON), models (job, SQLite), services
```

## Transkripsi

Satu worker, antrean FIFO di SQLite (`job-state-v2.sqlite3`).

`queued -> preparing (unduh model bila perlu) -> downloading (URL) -> extracting -> transcribing -> done`

Status akhir lain: `error`, `cancelled`, `interrupted` (aplikasi dimulai ulang saat job berjalan). Job yang masih antre dilanjutkan.

- Audio: FFmpeg ke WAV mono 16 kHz.
- Model: whisper.cpp lewat `whisper-rs`; timestamp kata memakai penyelarasan DTW.
- VAD: Silero memotong bagian hening sebelum pengenalan, lalu waktunya dipetakan kembali ke audio asli.

## Downloader

Antrean sendiri (satu unduhan pada satu waktu), catatan di `downloads/.jobs/`, hasil di `downloads/<tanggal>/<job_id>/` dengan `manifest.json`. Manifest dari versi Python tetap terbaca.

Setiap hasil diperiksa FFprobe, full decode, dan SHA-256 sebelum ditandai selesai.

## Keamanan

- Server hanya di loopback. Request dengan `Host` atau `Origin` asing ditolak (403); klien lokal tanpa `Origin` diterima.
- Downloader hanya menghubungi alamat IP publik pada port 80/443; alamat yang diperiksa adalah yang dipakai, dan setiap redirect diperiksa lagi.
- Manifest terenkripsi, DRM, live, dan XML dengan DTD ditolak.
- Komponen unduhan dipasangi SHA-256 tetap di `services/components.rs`. `yt-dlp` dapat diperbarui sendiri (`yt-dlp -U`).

## Build untuk CPU lama

Paket berisi `vtt.exe` (AVX2) dan `vtt-compat.exe` (tanpa AVX). `vtt.exe` menjalankan yang kedua bila prosesor tidak mendukung AVX2.
