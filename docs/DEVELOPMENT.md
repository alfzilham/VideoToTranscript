# Pengembangan (Windows)

Prasyarat: Rust (MSVC), Visual Studio Build Tools, CMake, Ninja, LLVM/libclang, shaderc dan Vulkan headers (lihat `scripts/build-env.ps1` dan `docs/pm/05_TOOLCHAIN.md`), Node 22.23+, FFmpeg.

```powershell
.\scripts\start.ps1     # build bila perlu, lalu jalankan di :8000
.\scripts\dev.ps1       # backend :8000 + Astro dev server :3000
.\scripts\package.ps1   # out\VideoToTranscript-<versi>-windows-x64.zip
```

Pemeriksaan:

```powershell
. .\scripts\build-env.ps1
cd backend
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
$env:VTT_MODELS_DIR = "<folder berisi ggml-small.bin>"; cargo test --release --test end_to_end -- --ignored
cd ..\frontend
npm test; npm run check; npm run build
```

`backend/tests/contract/fixtures/` adalah rekaman respons API versi Python; jangan diubah tanpa alasan, klien eksternal bergantung padanya.
