# Rencana Rewrite VideoToTranscript v0.1.0

Status: disusun PM. Urutan eksekusi ada di `04_RENCANA_EKSEKUSI_v0.1.0.md`. Laporan dasar: `01_LAPORAN_AUDIT.md`.

## Tujuan (dari owner)
1. Frontend diubah seluruhnya ke Astro.
2. Backend diubah seluruhnya ke Rust.
3. Root directory disusun ulang, MVC untuk frontend dan backend.
4. Semua release lama dihapus, dibuat satu release baru bertag `v0.1.0`.

## Target pengguna (keputusan owner, 2027-01-01)
- Khalayak umum dengan spesifikasi berbeda-beda, bukan hanya laptop owner.
- `v0.1.0`: Windows saja. macOS dan Linux masuk daftar tunggu.

## Keputusan
D1, D2, D7, D8 disetujui owner (2027-01-01). D3-D6 default PM.

| ID | Keputusan | Alasan / risiko |
|----|-----------|-----------------|
| D1 | Mesin transkripsi: `whisper-rs` (whisper.cpp), Vulkan dengan cadangan CPU | Satu build untuk GPU NVIDIA/AMD/Intel. Di CPU bisa lebih lambat dari faster-whisper. Alternatif: `ct2rs`, atau faster-whisper sebagai proses Python |
| D2 | YouTube: binary `yt-dlp` untuk transkripsi DAN downloader, disertai Deno dan FFmpeg | Pengguna akhir tidak punya Node. yt-dlp harus bisa diperbarui tanpa build ulang. Larangan yt-dlp di downloader pada spec lama dicabut |
| D3 | HTTP: Axum + Tokio. Database: SQLite | |
| D4 | Astro output statis + TypeScript biasa, tanpa React | Aplikasi hanya dua halaman utama |
| D5 | Produksi: binary Rust menyajikan hasil build Astro di `127.0.0.1:8000` | Satu proses, satu port |
| D6 | Path dan bentuk JSON API dipertahankan | TimChao dan ClipUp tidak perlu diubah |
| D7 | Manifest lama di `downloads/` tetap terbaca. Database antrean lama tidak dimigrasi | |
| D8 | Release lama dihapus PALING AKHIR, setelah v0.1.0 lolos QA | Tidak ada masa tanpa release |

## Struktur target
```
VideoToTranscript/
  backend/
    Cargo.toml
    src/
      main.rs  config.rs  routes.rs
      models/        job, download, manifest, akses SQLite
      views/         bentuk respons JSON dan error
      controllers/   transcription, downloader, system
      services/      queue, whisper, ffmpeg, ytdlp, security, adapters/
    tests/
  frontend/
    astro.config.mjs  package.json
    src/
      pages/         rute Astro (wajib di sini)
      views/         layouts/, components/
      models/        tipe data dan klien API
      controllers/   logika halaman: form, polling, riwayat
      styles/
  scripts/           setup.ps1, dev.ps1, start.ps1
  docs/
  README.md  LICENSE  CLAUDE.md
```
Dihapus setelah paritas: semua file Python, `main.py`, `pyproject.toml`, `uv.lock`, frontend Next.js, `desktop.ini`.

## Kontrak API yang wajib sama
- POST /api/process/url, POST /api/process/upload
- GET /api/status/{id}, GET /api/result/{id}, GET /api/result/{id}/json
- GET /api/jobs, GET /api/jobs/{id}, POST /api/jobs/{id}/cancel
- GET /api/worker/status, GET /api/transcription/languages
- POST /api/downloader/{inspect,download,transcribe/{id},cancel/{id}}
- GET /api/downloader/{status,result,file,preview,metadata}/{id}, GET /api/downloader/{history,queue}

## Fase dan kriteria selesai

### Fase 0 - Persiapan
- [ ] Branch `rewrite/v0.1.0`; backup repo dengan `git bundle` di luar folder project
- [ ] Rekam contoh respons JSON setiap endpoint dari backend Python sebagai fixture kontrak
- [ ] Cek toolchain developer: Rust (MSVC), CMake, LLVM/libclang, Vulkan SDK, Node 22+, FFmpeg, yt-dlp

### Fase 1 - Uji kelayakan (gerbang)
- [ ] Bandingkan whisper-rs (CPU dan Vulkan), ct2rs, dan faster-whisper pada file yang sama (en dan id, small dan medium) di perangkat yang tersedia; catat perangkat yang belum teruji (GPU NVIDIA, CPU tanpa AVX2, dll.)
- [ ] Catat waktu proses, RAM puncak, ketepatan timestamp, dukungan kata per kata, deteksi bahasa, kemudahan build Windows
- [ ] Lulus: build Windows berhasil, waktu proses di CPU maksimal 1,2x faster-whisper, fitur setara, jatuh ke CPU dengan benar bila Vulkan tidak ada. Jika tidak lulus: berhenti dan lapor

### Fase 2 - Backend Rust inti
- [ ] Job store SQLite, antrean FIFO, batal, pemulihan restart
- [ ] Pipeline upload dan URL, klip rentang waktu, kata per kata, JSON export
- [ ] Tes kontrak terhadap fixture Fase 0 lolos

### Fase 3 - Downloader Rust
- [ ] Adapter direct, YouTube, HLS/DASH, Google Drive, Twitch
- [ ] Proteksi SSRF setara (IP publik, koneksi dipin, redirect diperiksa)
- [ ] Manifest, SHA-256, full decode, preview dengan Range

### Fase 4 - Frontend Astro
- [ ] Halaman `/` dan `/downloader` setara, tampilan dipertahankan
- [ ] Semua status job punya label dan penanganan

### Fase 5 - Perbaikan dan fitur
- [ ] Perbaiki B1-B5 dan C1-C6, masing-masing dengan tes regresi
- [ ] Export SRT/VTT, VAD, tombol batal + posisi antrean, riwayat transcript, hapus file/riwayat dan pembersihan otomatis
- [ ] Upload batch, opsi subtitle bawaan YouTube, peluncur satu klik

### Fase 6 - QA dan release
- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `astro check`, build
- [ ] Uji nyata di browser pada Windows: semua sumber, batal, restart
- [ ] Uji TimChao dan ClipUp terhadap backend baru
- [ ] Hapus kode lama, tulis ulang README dan docs/, versi 0.1.0, jalankan `graphify update .`
- [ ] Merge ke main
- [ ] Hapus release dan tag v1.0.0 dan v1.1.0 (butuh konfirmasi owner), buat tag dan release `v0.1.0`

### Tambahan untuk pengguna umum (bagian dari v0.1.0)
- [ ] Paket rilis Windows siap pakai: pengguna tidak memasang Rust, Python, Node, atau alat build
- [ ] yt-dlp, Deno, FFmpeg disertakan atau diunduh otomatis dengan verifikasi checksum; yt-dlp bisa diperbarui dari aplikasi
- [ ] Model diunduh otomatis saat pertama dipakai, dengan progres dan verifikasi
- [ ] Deteksi GPU/CPU otomatis dengan pilihan manual; GPU terpisah diutamakan di laptop dua GPU
- [ ] Google Drive OAuth dan Twitch: pengguna umum mengisi kredensial sendiri, tanpa rahasia owner di dalam paket

## Daftar tunggu (setelah v0.1.0)
- Dukungan macOS
- Dukungan Linux

## Fokus review
1. Batal pada tiap tahap -> status `cancelled`, tanpa file sisa.
2. Restart saat job berjalan -> `interrupted`, UI berhenti polling, antrean lanjut.
3. Nama file berisi Unicode, spasi, atau karakter terlarang Windows -> tersimpan aman.
4. Disk hampir penuh atau file multi-GB -> pesan jelas, memori tidak membengkak.
5. Request dari website lain ke localhost -> ditolak, klien lokal tanpa Origin tetap diterima.
6. Windows tanpa Vulkan, GPU lama, atau CPU tanpa AVX2 -> tetap jalan di CPU atau pesan jelas, bukan crash.
7. Folder pengguna mengandung spasi/Unicode, atau dijalankan tanpa hak admin -> tetap berfungsi.

## Catatan
Setiap fase dipecah menjadi task detail oleh Developer Agent di `docs/superpowers/plans/` sebelum dikerjakan.
