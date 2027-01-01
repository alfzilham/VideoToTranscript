<p align="center">
  <img src="./docs/assets/brand-lockup.png" alt="Video to Transcript" width="560" />
</p>

# Video to Transcript

Aplikasi lokal open source untuk Windows: mengubah **video YouTube** atau **file video/audio** menjadi teks bertimestamp, dan mengunduh video dengan kualitas sumber aslinya.

```text
[00:00:02] Halo, selamat datang.
[00:00:08] Ini adalah contoh transkrip video.
```

Transkripsi berjalan di komputer Anda (GPU lewat Vulkan, atau CPU) memakai whisper.cpp, tanpa API berbayar.

> **Untuk pemakaian pribadi di komputer sendiri.** Aplikasi hanya mendengarkan di `127.0.0.1`, tanpa akun atau autentikasi. Jangan membukanya ke jaringan. Pastikan Anda berhak mengunduh dan memproses media yang dipakai.

## Memakai aplikasi

1. Unduh `VideoToTranscript-<versi>-windows-x64.zip` dari halaman Releases.
2. Ekstrak ke folder yang bisa ditulisi, lalu klik dua kali `vtt.exe`.
3. Peramban terbuka di `http://127.0.0.1:8000`.

Python, Node, Rust, dan hak admin tidak diperlukan. FFmpeg, yt-dlp, Deno, dan model suara diunduh otomatis dari sumber resminya saat pertama dibutuhkan, lalu diperiksa dengan SHA-256. Panduan singkat: [docs/PANDUAN.txt](docs/PANDUAN.txt).

## Fitur

- Transkrip dari URL YouTube atau file (`.mp4`, `.mkv`, `.mov`, `.webm`, `.mp3`, `.wav`), bisa beberapa file sekaligus.
- Model `small` atau `medium`, pilihan bahasa, timestamp per kata (JSON), rentang klip, lewati bagian hening (VAD).
- Ekspor `.txt`, `.srt`, `.vtt`. Subtitle bawaan YouTube bisa dipakai bila ada.
- Antrean, posisi antrean, batal, riwayat, hapus, pembersihan otomatis (opsional).
- Downloader: file langsung, YouTube, HLS/DASH, Google Drive, Twitch Clips; tanpa encode ulang, dengan FFprobe, full decode, dan SHA-256.

## Pengaturan

Salin `.env.example` menjadi `.env` di samping `vtt.exe` (atau di root proyek).

| Variabel | Default | Keterangan |
|---|---|---|
| `VTT_PORT` | `8000` | Port lokal |
| `VTT_DEVICE` | `auto` | `auto`, `cpu`, atau nomor GPU (bisa juga dipilih di aplikasi) |
| `VTT_MAX_UPLOAD_BYTES` | 2 GiB | Batas upload |
| `VTT_DOWNLOAD_MAX_BYTES` | 10 GiB | Batas unduhan |
| `VTT_DOWNLOAD_DIR` | `downloads` | Folder hasil unduhan |
| `VTT_RETENTION_DAYS` | `0` | Hapus transkrip dan unduhan yang lebih tua dari N hari saat mulai; `0` = tidak pernah |
| `VTT_DATA_DIR` | `~/.video-to-transcript` | Model, komponen, database, pengaturan |

### Google Drive dan Twitch

Keduanya memakai kredensial **milik Anda sendiri**; tidak ada rahasia pemilik proyek di dalam paket.

1. Google Drive: buat klien OAuth jenis *Desktop app*, isi `VTT_GOOGLE_DRIVE_OAUTH_CLIENT_FILE`, jalankan `vtt.exe auth google-drive`.
2. Twitch: buat aplikasi (public client), isi `VTT_TWITCH_CLIENT_ID`, jalankan `vtt.exe auth twitch`.

## Batasan yang diketahui

- Hanya Windows 10/11 64-bit pada v0.1.0. macOS dan Linux masuk daftar tunggu.
- YouTube dapat menolak unduhan dengan pemeriksaan bot; aplikasi tidak mengakalinya.
- Daftar perangkat dan sumber yang belum diuji: [docs/QA.md](docs/QA.md).

## Dokumentasi

- [Arsitektur](docs/ARCHITECTURE.md)
- [API](docs/API.md)
- [Pengembangan](docs/DEVELOPMENT.md)
- [Hasil QA](docs/QA.md)

## Lisensi

Lihat [LICENSE](LICENSE).
