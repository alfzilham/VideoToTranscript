# Tahap 2: Uji kelayakan (2027-01-01)

Mesin: AMD Ryzen 7 5825U, GPU terintegrasi AMD Radeon, Windows 11, daya AC.
Audio: gabungan klip google/fleurs (CC-BY 4.0), sekitar 150 detik per file: `en`, `id`, dan set kedua `en200`.
Pembanding: faster-whisper dengan pengaturan lama (int8, beam 5, 8 thread, waktu per kata).
Skrip dan hasil mentah: `spikes/stage2/`.

## Vonis gerbang D1: LOLOS (whisper-rs dipakai)

| Syarat | Hasil |
|---|---|
| Build Windows berhasil | Ya, CPU dan Vulkan |
| Waktu CPU maksimal 1,2x faster-whisper | Median 3 kali ulang, model small: 1,01x (en), 0,91x (id), 1,05x (en200). Medium, satu kali: 0,86x (en), 0,96x (id) |
| Fitur setara | Segmen, waktu per kata, deteksi bahasa (en/id benar di semua percobaan) |
| Cadangan CPU | Jalan tanpa driver Vulkan (`VK_LOADER_DRIVERS_DISABLE=*`) dan dengan `use_gpu=false` |

Catatan kejujuran: waktu di laptop ini naik-turun besar antar percobaan (satu model small bisa 28 sampai 62 detik). Pada percobaan tunggal, dua kasus sempat di atas batas (1,27x dan 1,21x). Vonis memakai median.

## Hasil utama (detik transkripsi; WER = tingkat salah kata, makin kecil makin baik)

| Model, audio | faster-whisper CPU | whisper-rs CPU | whisper-rs Vulkan |
|---|---|---|---|
| small en | 38 / 0,28 | 46 / 0,33 | 44 / 0,09 |
| small id | 36 / 0,27 | 35 / 0,20 | 30 / 0,23 |
| small en200 | 28 / 0,34 | 34 / 0,16 | 18 / 0,16 |
| medium en | 180 / 0,33 | 156 / 0,45 | 49 / 0,14 |
| medium id | 232 / 0,13 | 224 / 0,14 | 105 / 0,14 |
| medium en200 | 93 / 0,22 | tidak selesai (proses terputus) | tidak selesai |

- Ketepatan di CPU campuran: kadang lebih baik, kadang lebih buruk. Pada `medium en` whisper-rs CPU melewatkan beberapa kalimat. VAD (Tahap 6) perlu diuji terhadap kasus ini.
- RAM puncak: small 1,1 GB (faster-whisper 0,75 GB); medium 2,4 GB (1,9 GB).
- Dicoba dan tidak dipakai: OpenMP (tidak lebih cepat), flash attention (lebih lambat di CPU, ketepatan naik-turun).
- `ct2rs` tidak diukur karena whisper-rs lolos.
- Ketepatan timestamp belum dibandingkan dengan acuan (klip tidak punya waktu acuan); diperiksa lagi di Tahap 3 lewat tes kontrak.

## Syarat build (wajib dipakai mulai Tahap 3)
1. Generator CMake **Ninja** dalam lingkungan `vcvars64`. Generator Visual Studio menghasilkan build CPU tanpa `/O2` (lebih dari 8x lebih lambat).
2. Folder target pendek (`D:\vb`), karena shader Vulkan melewati batas panjang path Windows.
3. `shaderc` 2025.3 (2026.5 gagal mengompilasi shader ggml) dan Vulkan-Headers 1.4.370.
4. Semua alat dipasang tanpa hak admin di `D:\Workspace\tools\vtt-build` (lihat `spikes/stage2/env.ps1`).

## Paket Windows percobaan
- Isi: exe Vulkan, `vulkan-1.dll`, runtime VC++, ffmpeg, ffprobe, yt-dlp.exe, deno.exe. Ukuran zip 248 MB.
- Lolos dijalankan dari folder dengan spasi dan karakter Unicode, dengan PATH minimal.
- exe Vulkan mengimpor `vulkan-1.dll` secara statis, jadi DLL itu **wajib ikut dalam paket**.
- ffmpeg "full" (GPL) besar; Tahap 7 memilih build yang lebih kecil dan mencantumkan lisensinya.

## yt-dlp + Deno dari Rust
- Pemanggilan dari Rust berhasil; yt-dlp resmi (2026.12.12) mengenali Deno 2.9.8; URL non-YouTube berhasil.
- **YouTube belum terverifikasi:** HTTP 429 dan "Sign in to confirm you're not a bot" dari jaringan ini. Pesan error sampai utuh ke pemanggil. Tidak ada cookie yang dipakai. Diuji ulang di Tahap 4 dan 8.

## Masih terbuka
- **CPU tanpa AVX2 akan gagal:** build ini mewajibkan AVX2, sedangkan versi Python lama memilih sendiri sesuai CPU. Harus diselesaikan di Tahap 7 (misalnya build kedua tanpa AVX2).
- Belum diuji: GPU NVIDIA, GPU Intel, CPU tanpa AVX2, PC tanpa loader Vulkan sama sekali.
