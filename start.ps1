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

# Refuse to silently leave an older hub serving the same port. Never kill an
# unknown process: the user can close the old hub or choose a different port.
function Test-LabsPortInUse([int]$LocalPort) {
    $client = [System.Net.Sockets.TcpClient]::new()
    try {
        $task = $client.ConnectAsync('127.0.0.1', $LocalPort)
        if (-not $task.Wait(500)) { return $false }
        return $client.Connected
    }
    catch { return $false }
    finally { $client.Dispose() }
}

# Pick the newest executable, not the first one found: an old portable copy in
# the repository root or release/ must never shadow a fresh cargo build.
function Find-LabsExecutable {
    $architecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    $nativeTarget = switch ($architecture) {
        'AMD64' { 'x86_64-pc-windows-msvc' }
        'ARM64' { 'aarch64-pc-windows-msvc' }
        default { $null }
    }
    $candidates = @(
        (Join-Path $root 'labs-hub.exe'),
        (Join-Path $root 'release\labs-hub.exe'),
        (Join-Path $root 'target\release\labs-hub.exe'),
        (Join-Path $root 'target\debug\labs-hub.exe')
    )
    if ($nativeTarget) { $candidates += Join-Path $root "target\$nativeTarget\release\labs-hub.exe" }
    $found = foreach ($candidate in $candidates) {
        if (Test-Path $candidate -PathType Leaf) { Get-Item $candidate }
    }
    $newest = $found | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
    if ($newest) { return $newest.FullName }
    return $null
}

if (Test-LabsPortInUse $Port) {
    throw "Порт $Port уже занят. Закройте старый Labs Hub (Ctrl+C в его окне) и повторите запуск. Для другого экземпляра укажите -Port."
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
        # Cargo reports the exact artifact path, including CARGO_TARGET_DIR and
        # build.target overrides. Never fall back to an older exe after -Build.
        $buildOutput = & cargo build --release --locked --message-format json-render-diagnostics
        $exitCode = $LASTEXITCODE
        $executable = $null
        foreach ($line in $buildOutput) {
            if ($line -notmatch '^\s*\{') { Write-Host $line; continue }
            try { $message = $line | ConvertFrom-Json }
            catch { continue }
            if ($message.reason -eq 'compiler-artifact' -and $message.target.name -eq 'labs-hub' -and $message.executable -like '*.exe') {
                $executable = $message.executable
            }
        }
        if ($exitCode -ne 0) { throw "cargo build failed with exit code $exitCode" }
    }
    finally { Pop-Location }
    if (-not $executable -or -not (Test-Path $executable -PathType Leaf)) {
        throw 'Cargo did not produce labs-hub.exe. The old executable was not launched.'
    }
    $executable = (Resolve-Path $executable).Path
}
if (-not $executable) { throw 'labs-hub.exe was not found after the build.' }
$exeInfo = Get-Item $executable
Write-Host ("  EXE:     {0}" -f $exeInfo.FullName)
Write-Host ("  Built:   {0:yyyy-MM-dd HH:mm}" -f $exeInfo.LastWriteTime)
& $executable --version
if ($LASTEXITCODE -ne 0) { throw 'The executable failed to report its version.' }

if (-not $PreviewPort) {
    $PreviewPort = if ($Port -lt 65535) { $Port + 1 } else { $Port - 1 }
}
if ($PreviewPort -eq $Port) { throw 'PreviewPort must be different from Port.' }
if (Test-LabsPortInUse $PreviewPort) {
    throw "Порт превью $PreviewPort уже занят. Закройте старый Labs Hub или укажите свободный -PreviewPort."
}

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
