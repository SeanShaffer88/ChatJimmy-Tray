$ErrorActionPreference = "Stop"

$env:RUSTFLAGS = "-C target-feature=+crt-static"
cargo test --release
cargo build --release --target x86_64-pc-windows-msvc

$rootDir = Join-Path $PSScriptRoot ".."
$distDir = Join-Path $rootDir "dist"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

$exePath = Join-Path $rootDir "target\x86_64-pc-windows-msvc\release\chatjimmy-tray.exe"
$zipPath = Join-Path $distDir "ChatJimmyTray-v0.1.10-x64-Portable.zip"
$setupPath = Join-Path $distDir "ChatJimmyTray-v0.1.10-x64-Setup.exe"

if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
Compress-Archive -Path $exePath -DestinationPath $zipPath

# Per-user NSIS installer (uninstaller preserves the data\ folder).
$makensis = Get-Command makensis -ErrorAction SilentlyContinue
if (-not $makensis) {
    $nsisDefault = Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe"
    if (Test-Path $nsisDefault) {
        $makensis = Get-Item $nsisDefault
    } else {
        throw "makensis.exe not found. Install NSIS (https://nsis.sourceforge.io) and re-run."
    }
}
$nsiPath = Join-Path $rootDir "installer\ChatJimmyTray-Setup.nsi"
$iconPath = Join-Path $rootDir "assets\icon.ico"
& $makensis.Source "/DEXE_SRC=$exePath" "/DOUT_FILE=$setupPath" "/DICON_SRC=$iconPath" $nsiPath
if ($LASTEXITCODE -ne 0) { throw "makensis failed with exit code $LASTEXITCODE" }

$setupHash = (Get-FileHash -Algorithm SHA256 $setupPath).Hash.ToLowerInvariant()
$zipHash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLowerInvariant()
$sumsPath = Join-Path $distDir "SHA256SUMS.txt"
@(
    "$setupHash  ChatJimmyTray-v0.1.10-x64-Setup.exe"
    "$zipHash  ChatJimmyTray-v0.1.10-x64-Portable.zip"
) | Set-Content -Path $sumsPath -Encoding ASCII

Write-Host "Built and packaged: $setupPath"
Write-Host "Built and packaged: $zipPath"
Write-Host "SHA256SUMS: $sumsPath"
