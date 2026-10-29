<#
.SYNOPSIS
    Start Labs Hub. Uses an existing executable when possible; otherwise builds it.
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\start.ps1
.EXAMPLE
    .\start.ps1 -Port 4800 -Demo
#>
[CmdletBinding()]
param(
    [ValidateRange(1024, 65535)]
    [int]$Port = 4780,

    [ValidateRange(1024, 65535)]
    [Nullable[int]]$PreviewPort = $null,

    [string]$DataPath,
    [switch]$Build,
    [switch]$Demo,
    [switch]$NoBrowser
)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (Test-Path $cargoBin) { $env:PATH = "$cargoBin;$env:PATH" }

function Find-LabsExecutable {
    $candidates = @(
        (Join-Path $root 'labs-hub.exe'),
        (Join-Path $root 'release\labs-hub.exe'),
        (Join-Path $root 'target\x86_64-pc-windows-msvc\release\labs-hub.exe'),
        (Join-Path $root 'target\release\labs-hub.exe'),
        (Join-Path $root 'target\debug\labs-hub.exe')
    )
    foreach ($candidate in $candidates) {
        if (Test-Path $candidate -PathType Leaf) { return (Resolve-Path $candidate).Path }
    }
    return $null
}

$executable = Find-LabsExecutable
if ($Build -or -not $executable) {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if (-not $cargo) {
        throw 'Rust was not found. Install Rust from https://rustup.rs, reopen PowerShell, or run build.ps1 on a prepared machine.'
    }
    Write-Host 'Building Labs Hub...' -ForegroundColor Cyan
    Push-Location $root
    try {
        & cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
    }
    finally { Pop-Location }
    # Use the fresh cargo output, not an older portable exe in release/.
    $executable = Join-Path $root 'target\release\labs-hub.exe'
    if (-not (Test-Path $executable -PathType Leaf)) { $executable = Find-LabsExecutable }
}
if (-not $executable) { throw 'labs-hub.exe was not found after the build.' }

if (-not $PreviewPort) {
    $PreviewPort = if ($Port -lt 65535) { $Port + 1 } else { $Port - 1 }
}
if ($PreviewPort -eq $Port) { throw 'PreviewPort must be different from Port.' }

$arguments = @('--port', "$Port", '--preview-port', "$PreviewPort")
if ($DataPath) {
    if (-not [System.IO.Path]::IsPathRooted($DataPath)) {
        $DataPath = Join-Path $root $DataPath
    }
    $arguments += @('--data', $DataPath)
}
if ($Demo) { $arguments += '--demo' }
if ($NoBrowser) { $arguments += '--no-browser' }

foreach ($tool in @('git', 'curl')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        Write-Warning "$tool was not found. Local projects work, but GitHub synchronization needs Git and curl."
    }
}

Write-Host ''
Write-Host '  labs.  Your experiments, at home.' -ForegroundColor White
Write-Host "  Hub:     http://127.0.0.1:$Port"
Write-Host "  Preview: http://127.0.0.1:$PreviewPort (isolated origin)"
Write-Host '  Stop:    Ctrl+C (also stops project servers)'
Write-Host ''
& $executable @arguments
exit $LASTEXITCODE
