# Build target\release and then the Ferrite .exe installer with NSIS 3.
[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$Arch = "x86_64",
    [string]$From = "",
    [string]$Dist = "",
    [switch]$NoBuild
)

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
if (-not $Dist) { $Dist = Join-Path $root "dist" }
if ($From) { $target = $From } else { $target = Join-Path $root "target\release" }

if (-not $Version) {
    $line = Get-Content (Join-Path $root "Cargo.toml") |
        Where-Object { $_ -match '^version\s*=\s*"([^"]+)"' } |
        Select-Object -First 1
    if (-not $line -or $line -notmatch '^version\s*=\s*"([^"]+)"') {
        throw "cannot read the workspace version from Cargo.toml"
    }
    $Version = $Matches[1]
}

if (-not $NoBuild) {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if (-not $cargo) { throw "cargo not found; install Rust from https://rustup.rs" }
    & $cargo.Source build --release --workspace --manifest-path (Join-Path $root "Cargo.toml")
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

if (Test-Path $target) { $target = (Resolve-Path $target).Path }

foreach ($binary in @("fe.exe", "fe-daemon.exe", "fe-runtime.exe")) {
    if (-not (Test-Path (Join-Path $target $binary))) {
        throw "missing $(Join-Path $target $binary)"
    }
}

$makensis = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source
if (-not $makensis) {
    $candidates = @(
        (Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe"),
        (Join-Path $env:ProgramFiles "NSIS\makensis.exe")
    )
    foreach ($candidate in $candidates) {
        if (Test-Path $candidate) { $makensis = $candidate; break }
    }
}
if (-not $makensis) {
    throw "NSIS not found. Install it from https://nsis.sourceforge.io or run 'choco install nsis'."
}

New-Item -ItemType Directory -Force -Path $Dist | Out-Null
# makensis resolves a relative OUT_DIR against the .nsi directory, so pass an
# absolute path.
$Dist = (Resolve-Path $Dist).Path
& $makensis "/DVERSION=$Version" "/DARCH=$Arch" "/DBIN_DIR=$target" "/DOUT_DIR=$Dist" `
    (Join-Path $PSScriptRoot "ferrite.nsi")
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }

Write-Host "created $(Join-Path $Dist "ferrite-$Version-windows-$Arch.exe")"
