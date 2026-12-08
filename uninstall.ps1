# Remove Ferrite binaries installed by install.ps1 on Windows.
[CmdletBinding()]
param(
    [string]$Prefix = "",
    [string]$BinDir = "",
    [switch]$System,
    [switch]$Purge,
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

$binaries = @("fe.exe", "fe-daemon.exe", "fe-runtime.exe")
foreach ($binary in $binaries) {
    $path = Join-Path $BinDir $binary
    if (Test-Path $path) {
        try {
            Remove-Item -Force $path
            Write-Host "removed $path"
        } catch {
            throw "cannot remove $path (close any running Ferrite process and retry): $_"
        }
    }
}

$assetDir = Join-Path $Prefix "assets"
$assets = @(
    "ferrite-icon-dark.svg",
    "ferrite-icon-light.svg",
    "ferrite-logo-dark.svg",
    "ferrite-logo-light.svg",
    "ferrite-icon-dark.ico",
    "ferrite-icon-dark.icns"
)
foreach ($asset in $assets) {
    $path = Join-Path $assetDir $asset
    if (Test-Path $path) {
        Remove-Item -Force $path
    }
}
if (Test-Path $assetDir) {
    Remove-Item -Force $assetDir -ErrorAction SilentlyContinue
}

if (-not $NoPath) {
    $oldPath = [Environment]::GetEnvironmentVariable("Path", $scope)
    if ($oldPath) {
        $parts = @($oldPath -split ";" | Where-Object { $_ -and $_ -ne $BinDir })
        [Environment]::SetEnvironmentVariable("Path", ($parts -join ";"), $scope)
        $env:Path = (@($env:Path -split ";" | Where-Object { $_ -and $_ -ne $BinDir }) -join ";")
        Write-Host "removed $BinDir from the $scope PATH"
    }
}

if ($Purge) {
    $ferHome = $env:FERRITE_HOME
    if (-not $ferHome) { $ferHome = $env:PM2_HOME }
    if (-not $ferHome) { $ferHome = Join-Path $HOME ".ferrite" }
    $purgeTarget = $ferHome.TrimEnd("\", "/")
    $userHome = "$HOME".TrimEnd("\", "/")
    if (-not $purgeTarget -or $purgeTarget -eq [IO.Path]::GetPathRoot($purgeTarget) -or $purgeTarget -eq $userHome) {
        throw "refusing to purge unsafe Ferrite home '$ferHome'"
    }
    if (Test-Path $ferHome) {
        Remove-Item -Recurse -Force $ferHome
        Write-Host "removed $ferHome"
    }
} else {
    $ferHome = $env:FERRITE_HOME
    if (-not $ferHome) { $ferHome = $env:PM2_HOME }
    if (-not $ferHome) { $ferHome = Join-Path $HOME ".ferrite" }
    Write-Host "kept the Ferrite home at $ferHome (use -Purge to remove it)"
}
