# Backend on :8000 and the Astro dev server on http://127.0.0.1:3000 (it proxies /api).
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "build-env.ps1")

Push-Location (Join-Path $root "backend")
cargo build
if ($LASTEXITCODE -ne 0) { Pop-Location; throw "cargo build failed" }
Pop-Location

$env:VTT_NO_BROWSER = "1"
$backend = Start-Process (Join-Path $env:CARGO_TARGET_DIR "debug\vtt-backend.exe") -WorkingDirectory $root -NoNewWindow -PassThru
try {
    Push-Location (Join-Path $root "frontend")
    if (-not (Test-Path "node_modules")) { npm ci }
    npm run dev
} finally {
    Pop-Location
    Stop-Process -Id $backend.Id -ErrorAction SilentlyContinue
}
