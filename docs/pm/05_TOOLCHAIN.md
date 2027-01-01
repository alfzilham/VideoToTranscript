# Toolchain developer (diperiksa 2027-01-01)

Mesin: Windows 11 (build 26300), AMD Ryzen 7 5825U, GPU terintegrasi AMD Radeon.

| Alat | Status |
|---|---|
| Rust / Cargo | 1.101.0, target x86_64-pc-windows-msvc |
| MSVC | Visual Studio 2022 Build Tools dengan VC Tools x64 |
| CMake | 3.31.6 (bawaan Build Tools, belum ada di PATH) |
| LLVM / libclang | Belum ada (dibutuhkan Tahap 2) |
| Vulkan SDK | Belum ada (`vulkaninfo.exe` dari driver ada) |
| Node.js | 24.22.1 |
| FFmpeg / FFprobe | 9.0.2 (WinGet) |
| yt-dlp | 2026.10.26 (WinGet) |
| Deno | 2.9.8 |
| Python (hanya untuk legacy) | 3.11 melalui uv |
| gh | login `alfzilham`, scope `repo`, `workflow` |

## Temuan saat merekam fixture
- **PyAV 19 merusak transkripsi pada pemasangan baru:** `open() got an unexpected keyword argument 'metadata_errors'`. Diperbaiki di `requirements.txt` (`av>=11,<18`).
- **yt-dlp ditolak YouTube dari jaringan ini:** "Sign in to confirm you're not a bot" (yt-dlp 2026.12.12 + yt-dlp-ejs). Pytubefix (inspect downloader) masih berhasil. Fixture `url_status_final` merekam error tersebut. Berdampak pada D2; diuji ulang di Tahap 2.
- **B1 terbukti di server nyata:** batal saat transkripsi berakhir `error` (`status_after_active_cancel`).
- Fixture dengan `known_bug` (B1, B4, B5) merekam perilaku lama yang TIDAK boleh ditiru backend Rust.
