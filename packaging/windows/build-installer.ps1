# Build target\release and then the Ferrite .exe installer with Inno Setup 6.
[CmdletBinding()]
param(
    [string]$Version = "",
    [switch]$NoBuild
)

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$target = Join-Path $root "target\release"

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

foreach ($binary in @("fe.exe", "fe-daemon.exe", "fe-runtime.exe")) {
    if (-not (Test-Path (Join-Path $target $binary))) {
        throw "missing $(Join-Path $target $binary)"
    }
}

$iscc = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
if (-not $iscc) {
    $candidates = @(
        (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe"),
        (Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe")
    )
    foreach ($candidate in $candidates) {
        if (Test-Path $candidate) { $iscc = $candidate; break }
    }
}
if (-not $iscc) {
    throw "Inno Setup 6 not found. Install it from https://jrsoftware.org/isdl.php"
}

New-Item -ItemType Directory -Force -Path (Join-Path $root "dist") | Out-Null
& $iscc "/DMyAppVersion=$Version" "/DSourceDir=$target" (Join-Path $PSScriptRoot "ferrite.iss")
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }

Write-Host "created $(Join-Path $root "dist\Ferrite-Setup-$Version.exe")"
