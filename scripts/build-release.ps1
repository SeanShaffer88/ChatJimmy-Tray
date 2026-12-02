$ErrorActionPreference = "Stop"

# Run the CrimsonInstall tool with stdout/stderr redirected to files
# and a real exit code (same fix as ytTrayDL's build-setup.ps1): the
# old `& $crimson ... --json | ConvertFrom-Json` pipe closed early in
# CI and failed the pack step even though the pack itself succeeded.
function Invoke-CrimsonJson([string[]]$Arguments) {
    $tag = [guid]::NewGuid().ToString('N')
    $stdoutPath = Join-Path ([IO.Path]::GetTempPath()) "crimson-$tag.out"
    $stderrPath = Join-Path ([IO.Path]::GetTempPath()) "crimson-$tag.err"
    try {
        $argLine = ($Arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '
        $proc = Start-Process -FilePath $crimson -ArgumentList $argLine -Wait -PassThru -NoNewWindow -RedirectStandardOutput $stdoutPath -RedirectStandardError $stderrPath
        $raw = Get-Content -LiteralPath $stdoutPath -Raw
        if ($proc.ExitCode -ne 0) {
            $errText = Get-Content -LiteralPath $stderrPath -Raw
            throw "CrimsonInstall $($Arguments[0]) failed (exit $($proc.ExitCode)): $errText $raw"
        }
        if (-not $raw) { throw "CrimsonInstall $($Arguments[0]) produced no output" }
        return ($raw | ConvertFrom-Json)
    } finally {
        Remove-Item -LiteralPath $stdoutPath, $stderrPath -Force -ErrorAction SilentlyContinue
    }
}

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

# Per-user installer packed with CrimsonInstall (packaging\installer.toml).
# The CrimsonInstall exe is both the pack tool and the stub: `pack`
# stamps this project's VERSIONINFO + icon into a copy of the stub and
# appends the payload bundle. Locate it via $env:CRIMSONINSTALL_EXE or
# the sibling crimsoninstall checkout's staged dist asset.
$crimson = $env:CRIMSONINSTALL_EXE
if (-not $crimson) {
    $candidate = Get-ChildItem (Join-Path $rootDir "..\crimsoninstall\dist\CrimsonInstall-v*-x64-Setup.exe") -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($candidate) { $crimson = $candidate.FullName }
}
if (-not $crimson -or -not (Test-Path $crimson)) {
    throw "CrimsonInstall exe not found. Set CRIMSONINSTALL_EXE to a CrimsonInstall-v*-x64-Setup.exe (the pack tool / stub)."
}

# Stage the payload exactly as the Portable zip ships it: the exe only.
$payloadDir = Join-Path $distDir "payload"
if (Test-Path $payloadDir) { Remove-Item $payloadDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $payloadDir | Out-Null
Copy-Item $exePath (Join-Path $payloadDir "chatjimmy-tray.exe")

$manifestPath = Join-Path $rootDir "packaging\installer.toml"
# --version from Cargo.toml wins over the manifest, keeping Cargo.toml
# the single version source.
$pack = Invoke-CrimsonJson @('pack', '--manifest', $manifestPath, '--payload', $payloadDir, '--stub', $crimson, '--out', $setupPath, '--version', $version, '--json')
if (-not $pack.ok -or -not $pack.stamped.version -or -not $pack.stamped.icon) {
    throw "CrimsonInstall pack did not stamp version info and icon (stamped: $($pack.stamped | ConvertTo-Json -Compress))"
}

# Verify the packed installer's stamped identity against this project.
$inspect = Invoke-CrimsonJson @('inspect', $setupPath, '--json')
if (-not $inspect.bundle -or -not $inspect.crc_ok) {
    throw "Packed installer failed inspect (bundle: $($inspect.bundle), crc_ok: $($inspect.crc_ok))"
}
if ($inspect.program_name -ne "ChatJimmy Tray" -or $inspect.version -ne $version -or
    $inspect.version_info.ProductName -ne "ChatJimmy Tray" -or
    $inspect.version_info.FileVersion -ne $version -or
    $inspect.version_info.CompanyName -ne "Sean Shaffer") {
    throw "Packed installer identity mismatch: $($inspect | ConvertTo-Json -Compress)"
}
Remove-Item $payloadDir -Recurse -Force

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
