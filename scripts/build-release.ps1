$ErrorActionPreference = "Stop"

$env:RUSTFLAGS = "-C target-feature=+crt-static"
cargo test --release
cargo build --release --target x86_64-pc-windows-msvc

$distDir = Join-Path $PSScriptRoot "..\dist"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

$exePath = Join-Path $PSScriptRoot "..\target\x86_64-pc-windows-msvc\release\chatjimmy-tray.exe"
$zipPath = Join-Path $distDir "ChatJimmyTray-v0.1.0-x64-Portable.zip"

if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
Compress-Archive -Path $exePath -DestinationPath $zipPath

$hash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLowerInvariant()
$sumsPath = Join-Path $distDir "SHA256SUMS.txt"
"$hash  ChatJimmyTray-v0.1.0-x64-Portable.zip" | Set-Content -Path $sumsPath -Encoding ASCII

Write-Host "Built and packaged: $zipPath"
Write-Host "SHA256: $hash"
