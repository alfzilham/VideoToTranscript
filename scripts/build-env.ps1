# Build environment for whisper-rs on Windows (no admin rights needed).
$tools = if ($env:VTT_BUILD_TOOLS) { $env:VTT_BUILD_TOOLS } else { "D:\Workspace\tools\vtt-build" }
$env:LIBCLANG_PATH = "$tools\py\clang\native"
$env:VULKAN_SDK = "$tools\vk2\Library"
$env:CMAKE = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
$env:PATH = "$tools\vk2\Library\bin;$(Split-Path $env:CMAKE);$env:PATH"
# Do not tune for the build machine's CPU; releases must run on other PCs.
$env:GGML_NATIVE = "OFF"

# MSBuild hides shader-compiler errors and hits path limits with ggml-vulkan; use Ninja.
$vs = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools"
cmd /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul 2>&1 && set" | ForEach-Object {
    if ($_ -match "^([^=]+)=(.*)$") { Set-Item -Path "Env:$($Matches[1])" -Value $Matches[2] }
}
$env:CMAKE_GENERATOR = "Ninja"
$env:PATH = "$vs\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja;$env:PATH"
# vcvars may replace VULKAN_SDK/LIBCLANG_PATH; set them again.
$env:VULKAN_SDK = "$tools\vk2\Library"
# Short target dir: the Vulkan shader build exceeds the Windows path limit otherwise.
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = "D:\vb\b" }
