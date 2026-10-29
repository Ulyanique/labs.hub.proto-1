[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc',
    [switch]$Debug
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') {
    throw 'The Tauri sidecar is a Windows executable and must be built on Windows.'
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'Rust/Cargo was not found. Install the stable MSVC toolchain and reopen PowerShell.'
}

$root = Split-Path $PSScriptRoot -Parent
$profile = if ($Debug) { 'debug' } else { 'release' }
$targetTool = Get-Command rustup -ErrorAction SilentlyContinue
if ($targetTool) {
    $installedTargets = & rustup target list --installed
    if ($LASTEXITCODE -ne 0) { throw 'Could not query installed Rust targets.' }
    if ($installedTargets -notcontains $Target) {
        Write-Host "Installing Rust target $Target..." -ForegroundColor Cyan
        & rustup target add $Target
        if ($LASTEXITCODE -ne 0) { throw "Could not install Rust target $Target" }
    }
}

$manifest = Join-Path $root 'Cargo.toml'
$cargoArgs = @('build', '--locked', '--manifest-path', $manifest, '--target', $Target)
if (-not $Debug) { $cargoArgs += '--release' }
Push-Location $root
try {
    & cargo @cargoArgs
    $buildExitCode = $LASTEXITCODE
}
finally { Pop-Location }
if ($buildExitCode -ne 0) { throw "Hub sidecar build failed: $buildExitCode" }

$targetRoot = Join-Path $root 'target'
if ($env:CARGO_TARGET_DIR) {
    $targetRoot = if ([System.IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR)) {
        $env:CARGO_TARGET_DIR
    } else {
        Join-Path $root $env:CARGO_TARGET_DIR
    }
}
$source = Join-Path $targetRoot "$Target\$profile\labs-hub.exe"
if (-not (Test-Path $source -PathType Leaf)) {
    throw "Built sidecar not found: $source"
}

$destinationDir = Join-Path $PSScriptRoot 'src-tauri\binaries'
New-Item -ItemType Directory -Path $destinationDir -Force | Out-Null
$destination = Join-Path $destinationDir "labs-hub-$Target.exe"
Copy-Item $source $destination -Force
Write-Host "Sidecar: $destination"
& $destination --version
if ($LASTEXITCODE -ne 0) { throw 'The sidecar failed its version check.' }
