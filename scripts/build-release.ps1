$ErrorActionPreference = "Stop"

$rootDir = Join-Path $PSScriptRoot ".."

# Version comes from Cargo.toml ([package] version) — never hardcoded
# here, so a version bump touches exactly one file.
$cargoToml = Get-Content (Join-Path $rootDir "Cargo.toml") -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "Could not read the package version from Cargo.toml"
}
$version = $Matches[1]

# RUSTFLAGS is scoped to this build: the caller's value is saved and
# restored afterwards instead of leaking into the whole session.
$prevRustFlags = $env:RUSTFLAGS
try {
    $env:RUSTFLAGS = "-C target-feature=+crt-static"
    cargo test --release
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed with exit code $LASTEXITCODE" }
    cargo build --release --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
} finally {
    if ($null -eq $prevRustFlags) {
        Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
    } else {
        $env:RUSTFLAGS = $prevRustFlags
    }
}

$distDir = Join-Path $rootDir "dist"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

$exePath = Join-Path $rootDir "target\x86_64-pc-windows-msvc\release\chatjimmy-tray.exe"
$zipPath = Join-Path $distDir "ChatJimmyTray-v$version-x64-Portable.zip"
$setupPath = Join-Path $distDir "ChatJimmyTray-v$version-x64-Setup.exe"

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
& $makensis.Source "/DEXE_SRC=$exePath" "/DOUT_FILE=$setupPath" "/DICON_SRC=$iconPath" "/DVERSION=$version" $nsiPath
if ($LASTEXITCODE -ne 0) { throw "makensis failed with exit code $LASTEXITCODE" }

$setupHash = (Get-FileHash -Algorithm SHA256 $setupPath).Hash.ToLowerInvariant()
$zipHash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLowerInvariant()
$sumsPath = Join-Path $distDir "SHA256SUMS.txt"
@(
    "$setupHash  ChatJimmyTray-v$version-x64-Setup.exe"
    "$zipHash  ChatJimmyTray-v$version-x64-Portable.zip"
) | Set-Content -Path $sumsPath -Encoding ASCII

Write-Host "Built and packaged: $setupPath"
Write-Host "Built and packaged: $zipPath"
Write-Host "SHA256SUMS: $sumsPath"
