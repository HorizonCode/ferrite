# Install Ferrite (fe, fe-daemon, fe-runtime) on Windows.
# The daemon runs on Windows over loopback TCP; this script installs the
# binaries, the uninstaller and the PATH entry.
#
# The script can also be piped from the web. When it does not sit inside a
# checkout, it downloads the repository first:
#
#   irm https://raw.githubusercontent.com/HorizonCode/ferrite/refs/heads/main/install.ps1 | iex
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

$root = $PSScriptRoot
$temp = $null
try {
    if (-not $From -and ((-not $root) -or -not (Test-Path (Join-Path $root "Cargo.toml")))) {
        $repoSlug = if ($env:FERRITE_REPO) { $env:FERRITE_REPO } else { "HorizonCode/ferrite" }
        $repoRef = if ($env:FERRITE_REF) { $env:FERRITE_REF } else { "main" }
        $temp = Join-Path ([System.IO.Path]::GetTempPath()) ("ferrite-install-" + [guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Force -Path $temp | Out-Null
        $zip = Join-Path $temp "source.zip"
        Write-Host "downloading $repoSlug ($repoRef)..."
        Invoke-WebRequest -UseBasicParsing -Uri "https://codeload.github.com/$repoSlug/zip/refs/heads/$repoRef" -OutFile $zip
        Expand-Archive -Path $zip -DestinationPath (Join-Path $temp "src") -Force
        $root = Get-ChildItem -Path (Join-Path $temp "src") -Directory |
            Select-Object -First 1 -ExpandProperty FullName
        if (-not $root -or -not (Test-Path (Join-Path $root "Cargo.toml"))) {
            throw "the downloaded archive does not look like Ferrite"
        }
        Write-Host "source: $root"
    }

    $explicitFrom = -not ([string]::IsNullOrEmpty($From))
    if (-not $explicitFrom) {
        $From = Join-Path $root "target\release"
    }
    if ($Build -or (-not $explicitFrom -and -not (Test-Path (Join-Path $From "fe.exe")))) {
        $cargo = Get-Command cargo -ErrorAction SilentlyContinue
        if (-not $cargo) {
            throw "cargo not found. Install Rust from https://rustup.rs or pass -From <release-dir>."
        }
        Write-Host "building Ferrite (release)..."
        & $cargo.Source build --release --workspace --manifest-path (Join-Path $root "Cargo.toml")
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
        $From = Join-Path $root "target\release"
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

    $assetSource = Join-Path $root "assets"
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

    $uninstallSource = Join-Path $root "uninstall.ps1"
    $uninstallPath = Join-Path $Prefix "uninstall.ps1"
    if (Test-Path $uninstallSource) {
        Copy-Item -Force $uninstallSource $uninstallPath
    }

    & (Join-Path $BinDir "fe.exe") --version
    Write-Host ""
    Write-Host "Uninstall with:"
    if (Test-Path $uninstallPath) {
        Write-Host "  powershell -File `"$uninstallPath`"$(if ($System) { ' -System' })"
    } else {
        Write-Host "  remove $Prefix and its PATH entry by hand."
    }
} finally {
    if ($temp) {
        Remove-Item -Recurse -Force $temp -ErrorAction SilentlyContinue
    }
}
