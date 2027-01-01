# Build the Windows folder and zip that end users run: out\VideoToTranscript-<version>-windows-x64.zip
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "build-env.ps1")

function Invoke-Checked([scriptblock]$command) {
    & $command
    if ($LASTEXITCODE -ne 0) { throw "Command failed: $command" }
}

Push-Location (Join-Path $root "frontend")
Invoke-Checked { npm ci }
Invoke-Checked { npm run build }
Pop-Location

Push-Location (Join-Path $root "backend")
Invoke-Checked { cargo build --release }
$main = Join-Path $env:CARGO_TARGET_DIR "release\vtt-backend.exe"

# A second build for processors without AVX2; the main program starts it when needed.
$normalTarget = $env:CARGO_TARGET_DIR
$env:CARGO_TARGET_DIR = $normalTarget + "c"
$env:GGML_AVX = "OFF"
$env:GGML_AVX2 = "OFF"
$env:GGML_FMA = "OFF"
$env:GGML_F16C = "OFF"
Invoke-Checked { cargo build --release }
$compat = Join-Path $env:CARGO_TARGET_DIR "release\vtt-backend.exe"
Remove-Item Env:GGML_AVX, Env:GGML_AVX2, Env:GGML_FMA, Env:GGML_F16C
$env:CARGO_TARGET_DIR = $normalTarget
Pop-Location

$version = (Select-String -Path (Join-Path $root "backend\Cargo.toml") -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$name = "VideoToTranscript-$version-windows-x64"
$out = Join-Path $root "out"
$folder = Join-Path $out $name
# Only ever the folder and zip this script made before.
if (Test-Path $folder) { Remove-Item -Recurse -Force $folder }
New-Item -ItemType Directory -Force (Join-Path $folder "frontend") | Out-Null

Copy-Item $main (Join-Path $folder "vtt.exe")
Copy-Item $compat (Join-Path $folder "vtt-compat.exe")
Copy-Item -Recurse (Join-Path $root "frontend\dist") (Join-Path $folder "frontend\dist")
foreach ($dll in "vulkan-1.dll", "msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll") {
    Copy-Item (Join-Path $env:SystemRoot "System32\$dll") $folder
}
Copy-Item (Join-Path $root "LICENSE"), (Join-Path $root ".env.example") $folder
Copy-Item (Join-Path $root "docs\PANDUAN.txt") $folder

$zip = Join-Path $out "$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $folder -DestinationPath $zip
$hash = (Get-FileHash $zip).Hash.ToLower()
Set-Content -Path "$zip.sha256" -Value "$hash  $name.zip" -Encoding Ascii
"Package: $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 1)) MB)"
"SHA-256: $hash"
