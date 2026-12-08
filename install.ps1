# Install Ferrite (fe, fe-daemon, fe-runtime) on Windows.
# The process-manager daemon currently requires Unix sockets, so Windows is
# CLI-only; this script installs the binaries and adds them to PATH.
[CmdletBinding()]
param(
    [string]$Prefix = "",
    [string]$BinDir = "",
    [string]$From = "",
    [switch]$Build,
    [switch]$System,
    [switch]$NoPath
)

$ErrorActionPreference = "Stop"

if ($System) {
    if (-not $Prefix) { $Prefix = Join-Path $env:ProgramFiles "Ferrite" }
    $scope = "Machine"
} else {
    if (-not $Prefix) { $Prefix = Join-Path $env:LOCALAPPDATA "Ferrite" }
    $scope = "User"
}
if (-not $BinDir) { $BinDir = Join-Path $Prefix "bin" }

$explicitFrom = -not ([string]::IsNullOrEmpty($From))
if (-not $explicitFrom) {
    $From = Join-Path $PSScriptRoot "target\release"
}
if ($Build -or (-not $explicitFrom -and -not (Test-Path (Join-Path $From "fe.exe")))) {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if (-not $cargo) {
        throw "cargo not found. Install Rust from https://rustup.rs or pass -From <release-dir>."
    }
    Write-Host "building Ferrite (release)..."
    & $cargo.Source build --release --workspace --manifest-path (Join-Path $PSScriptRoot "Cargo.toml")
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    $From = Join-Path $PSScriptRoot "target\release"
}

$binaries = @("fe.exe", "fe-daemon.exe", "fe-runtime.exe")
foreach ($binary in $binaries) {
    $source = Join-Path $From $binary
    if (-not (Test-Path $source -PathType Leaf)) {
        throw "missing $source"
    }
}

New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
foreach ($binary in $binaries) {
    Copy-Item -Force (Join-Path $From $binary) (Join-Path $BinDir $binary)
    Write-Host "installed $(Join-Path $BinDir $binary)"
}

$assetSource = Join-Path $PSScriptRoot "assets"
if (Test-Path $assetSource) {
    $assetDir = Join-Path $Prefix "assets"
    New-Item -ItemType Directory -Force -Path $assetDir | Out-Null
    Get-ChildItem -LiteralPath $assetSource -File | ForEach-Object {
        Copy-Item -Force $_.FullName (Join-Path $assetDir $_.Name)
    }
    Write-Host "installed assets in $assetDir"
}

if (-not $NoPath) {
    $oldPath = [Environment]::GetEnvironmentVariable("Path", $scope)
    $parts = @()
    if ($oldPath) { $parts = @($oldPath -split ";" | Where-Object { $_ }) }
    if ($parts -notcontains $BinDir) {
        $newPath = (@($parts) + $BinDir) -join ";"
        [Environment]::SetEnvironmentVariable("Path", $newPath, $scope)
        $env:Path = "$env:Path;$BinDir"
        Write-Host "added $BinDir to the $scope PATH; open a new terminal to use it."
    }
}

& (Join-Path $BinDir "fe.exe") --version
Write-Warning "Ferrite's daemon requires Unix domain sockets; process management is not available on Windows yet."
Write-Host ""
Write-Host "Uninstall with:"
Write-Host "  .\uninstall.ps1 -Prefix `"$Prefix`"$(if ($System) { ' -System' })"
