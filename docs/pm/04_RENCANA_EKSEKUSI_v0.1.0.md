# Rencana Eksekusi v0.1.0

Acuan cakupan: `02_RENCANA_REWRITE_v0.1.0.md`. Untuk urutan kerja, dokumen ini yang berlaku (menggantikan urutan fase di dokumen 02).
Pelaksana: satu Developer Agent. Branch: `rewrite/v0.1.0`, satu PR per tahap ke branch itu, satu PR akhir ke `main`.

## Arti "berjalan di Rust"
- Transkripsi: `whisper-rs` berjalan di dalam proses backend Rust (mesinnya whisper.cpp, C++).
- YouTube: backend Rust menjalankan dan mengelola `yt-dlp` sebagai program terpisah. yt-dlp sendiri bukan Rust.
- Tidak ada kode Python di project dan pengguna tidak memasang Python.

## Tahap
| # | Tahap | Isi | Syarat lanjut |
|---|-------|-----|---------------|
| 1 | Persiapan | Branch, backup git bundle, rekam fixture respons API dari backend Python, cek toolchain, lalu pindahkan kode lama ke `legacy/` | Fixture lengkap untuk semua endpoint; 36 tes lama tetap lolos setelah dipindah |
| 2 | Uji kelayakan | Prototipe whisper-rs (CPU + Vulkan), yt-dlp + Deno dipanggil dari Rust, build paket Windows percobaan | Gerbang D1: CPU maksimal 1,2x faster-whisper, fitur setara, cadangan CPU jalan |
| 3 | Backend inti | Kerangka MVC, job store, antrean, batal, restart, pipeline upload dan URL | Tes kontrak transkripsi lolos; B1, B2, B4, C5, C6 punya tes regresi |
| 4 | Downloader | Adapter direct, YouTube, HLS/DASH, Google Drive, Twitch; proteksi SSRF; manifest dan preview | Tes kontrak downloader lolos; B3, B5, C4 punya tes regresi |
| 5 | Frontend Astro | Halaman `/` dan `/downloader` dalam struktur MVC | Uji browser; C1, C2 beres |
| 6 | Fitur baru | SRT/VTT, VAD, batal + posisi antrean, riwayat, hapus dan pembersihan, upload batch, subtitle YouTube | Tiap fitur punya tes |
| 7 | Siap pengguna umum | Konfigurasi (C3), unduhan otomatis komponen dan model, deteksi GPU/CPU, peluncur, paket Windows | Jalan di Windows bersih tanpa alat developer |
| 8 | QA akhir | Semua pemeriksaan otomatis, uji nyata semua sumber, uji TimChao dan ClipUp, hapus `legacy/`, tulis ulang dokumentasi | Semua lolos; daftar perangkat yang belum teruji tertulis |
| 9 | Release | Merge ke `main`, hapus release dan tag lama, terbitkan `v0.1.0` | Konfirmasi owner sebelum penghapusan |

## Keterlibatan owner
- Memasang alat yang butuh hak admin (jika ada) pada Tahap 1.
- Login/persetujuan Google Drive dan kredensial Twitch untuk uji pada Tahap 4 dan 8.
- Keputusan jika gerbang Tahap 2 gagal.
- Konfirmasi penghapusan release pada Tahap 9.

## Risiko utama
| Risiko | Penanganan |
|--------|------------|
| whisper.cpp lebih lambat di CPU | Diputuskan di Tahap 2, sebelum backend ditulis |
| Build Windows dengan Vulkan sulit atau gagal di PC tanpa Vulkan | Prototipe paket di Tahap 2 |
| YouTube berubah | yt-dlp bisa diperbarui terpisah |
| GPU NVIDIA / CPU lama tidak bisa diuji | Dicatat di catatan rilis, tidak diklaim didukung penuh |
