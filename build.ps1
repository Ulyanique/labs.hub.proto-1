<#
.SYNOPSIS
    Test and build a portable Windows executable and release ZIP.
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\build.ps1
.EXAMPLE
    .\build.ps1 -SkipTests -NoZip
.NOTES
    Requires Rust (https://rustup.rs) and MSVC Build Tools on Windows.
    The resulting executable is not code-signed.
#>
[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc',
    [string]$OutputDir = 'release',
    [switch]$SkipTests,
    [switch]$NoZip
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') {
    throw 'build.ps1 builds Windows executables and must run on Windows. On other systems use: cargo build --release'
}
$root = $PSScriptRoot
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (Test-Path $cargoBin) { $env:PATH = "$cargoBin;$env:PATH" }
$cargo = Get-Command cargo -ErrorAction SilentlyContinue
$rustup = Get-Command rustup -ErrorAction SilentlyContinue
if (-not $cargo) {
    throw 'Rust was not found. Install https://rustup.rs with the stable MSVC toolchain, then reopen PowerShell. Visual Studio Build Tools with the C++ workload are required by the MSVC linker.'
}
if (-not [System.IO.Path]::IsPathRooted($OutputDir)) {
    $OutputDir = Join-Path $root $OutputDir
}
$resolvedOutput = [System.IO.Path]::GetFullPath($OutputDir)
if ($resolvedOutput -eq [System.IO.Path]::GetFullPath($root)) {
    throw 'OutputDir must be a subdirectory, not the repository root.'
}

Push-Location $root
try {
    if ($rustup) {
        $installedTargets = & rustup target list --installed
        if ($LASTEXITCODE -ne 0) { throw 'Could not query rustup targets.' }
        if ($installedTargets -notcontains $Target) {
            Write-Host "Installing Rust target $Target..." -ForegroundColor Cyan
            & rustup target add $Target
            if ($LASTEXITCODE -ne 0) { throw "Could not install Rust target $Target" }
        }
    }

    if (-not $SkipTests) {
        Write-Host 'Running Rust tests...' -ForegroundColor Cyan
        & cargo test --locked --target $Target
        if ($LASTEXITCODE -ne 0) { throw "Tests failed with exit code $LASTEXITCODE" }
    }

    Write-Host "Building release for $Target..." -ForegroundColor Cyan
    & cargo build --release --locked --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Release build failed with exit code $LASTEXITCODE" }

    $builtExe = Join-Path $root "target\$Target\release\labs-hub.exe"
    if (-not (Test-Path $builtExe -PathType Leaf)) { throw "Built executable not found: $builtExe" }
    New-Item -ItemType Directory -Path $resolvedOutput -Force | Out-Null
    $exe = Join-Path $resolvedOutput 'labs-hub.exe'
    Copy-Item $builtExe $exe -Force
    # Keep the native portable copy in the repository root in sync. Do not
    # replace it with an ARM64 executable when cross-compiling on x64, etc.
    $architecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    $nativeTarget = switch ($architecture) {
        'AMD64' { 'x86_64-pc-windows-msvc' }
        'ARM64' { 'aarch64-pc-windows-msvc' }
        default { $null }
    }
    $rootExe = Join-Path $root 'labs-hub.exe'
    if ($Target -eq $nativeTarget) {
        Copy-Item $builtExe $rootExe -Force
        Write-Host "Root EXE: $rootExe (updated)"
    }
    Copy-Item (Join-Path $root 'README.md') $resolvedOutput -Force
    Copy-Item (Join-Path $root 'LICENSE') $resolvedOutput -Force
    Copy-Item (Join-Path $root 'start.ps1') $resolvedOutput -Force
    $examplesDestination = Join-Path $resolvedOutput 'examples'
    New-Item -ItemType Directory -Path $examplesDestination -Force | Out-Null
    Copy-Item (Join-Path $root 'examples\*') $examplesDestination -Recurse -Force

    $cargoText = Get-Content (Join-Path $root 'Cargo.toml') -Raw
    $version = [regex]::Match($cargoText, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
    if (-not $version) { $version = '0.2.0' }
    if (-not $NoZip) {
        $zip = Join-Path $resolvedOutput "labs-hub-$version-$Target.zip"
        $items = @($exe, (Join-Path $resolvedOutput 'start.ps1'), (Join-Path $resolvedOutput 'README.md'), (Join-Path $resolvedOutput 'LICENSE'), $examplesDestination)
        Compress-Archive -Path $items -DestinationPath $zip -Force
        Write-Host "ZIP: $zip" -ForegroundColor Green
    }
    $hash = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLowerInvariant()
    [System.IO.File]::WriteAllText("$exe.sha256", "$hash  labs-hub.exe`n")
    $size = [math]::Round((Get-Item $exe).Length / 1MB, 2)
    Write-Host ''
    Write-Host "EXE:    $exe ($size MB)" -ForegroundColor Green
    Write-Host "SHA256: $hash"
    Write-Host 'Unsigned build: Windows SmartScreen may ask for confirmation.' -ForegroundColor Yellow
    Write-Host "Run:    .\start.ps1"
}
finally { Pop-Location }
