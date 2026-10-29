[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc',
    [switch]$Debug
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$profile = if ($Debug) { 'debug' } else { 'release' }
$cargoArgs = @('build', '--manifest-path', (Join-Path $root 'Cargo.toml'), '--target', $Target)
if (-not $Debug) { $cargoArgs += '--release' }
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw "cargo build failed: $LASTEXITCODE" }
$source = Join-Path $root "target\$Target\$profile\labs-hub.exe"
$destinationDir = Join-Path $PSScriptRoot 'src-tauri\binaries'
New-Item -ItemType Directory -Path $destinationDir -Force | Out-Null
$destination = Join-Path $destinationDir "labs-hub-$Target.exe"
Copy-Item $source $destination -Force
Write-Host "Sidecar: $destination"
