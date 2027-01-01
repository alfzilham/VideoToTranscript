# Hasil QA v0.1.0 (2027-01-01)

Mesin uji: Windows 11, Ryzen 7 5825U, GPU terintegrasi Radeon.

## Lulus

- `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, uji end-to-end dengan model asli, `npm test`, `astro check`, build.
- Peramban (Edge headless): unggah, batch, transkrip, ekspor, riwayat, hapus, batal, restart saat job berjalan, pilihan CPU.
- Downloader nyata: file langsung, HLS penuh, DASH penuh, batal.
- Paket dari folder beraksara Unicode dengan PATH hanya berisi Windows: komponen dan model terunduh, `vtt.exe` dan `vtt-compat.exe` mentranskripsi.
- Klien TimChao dan ClipUp (unduh, transkrip, unggah, status antrean).

## Belum diuji atau terbatas

- **YouTube** (transkripsi, downloader, subtitle): jaringan uji ditolak pemeriksaan bot YouTube. Hanya diuji dengan data tiruan.
- **Google Drive dan Twitch** dengan akun asli: hanya diuji dengan server tiruan.
- **GPU NVIDIA, Intel Arc, laptop dua GPU**.
- **CPU tanpa AVX2**: build kompatibel dijalankan di CPU yang mendukung AVX2.
- **PC tanpa driver Vulkan**.
- **Windows 10**, jaringan di balik proxy (unduhan tidak memakai proxy sistem), disk hampir penuh sungguhan, file multi-GB.
- ClipUp `workflow` pada video contoh tanpa ucapan berhenti dengan "tanpa teks bertimestamp" (perilaku klien).
