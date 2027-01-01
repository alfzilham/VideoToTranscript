# Build what is missing, then run the app on http://127.0.0.1:8000
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "build-env.ps1")

Push-Location (Join-Path $root "frontend")
if (-not (Test-Path "node_modules")) { npm ci }
if (-not (Test-Path "dist")) { npm run build }
Pop-Location

Push-Location (Join-Path $root "backend")
cargo build --release
if ($LASTEXITCODE -ne 0) { Pop-Location; throw "cargo build failed" }
Pop-Location

# The server reads frontend/dist and downloads/ relative to the repository root.
Set-Location $root
& (Join-Path $env:CARGO_TARGET_DIR "release\vtt-backend.exe")
