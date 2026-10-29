[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc'
)

$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if ($env:OS -ne 'Windows_NT') {
        throw 'desktop/dev.ps1 launches the Windows Tauri app and must run on Windows.'
    }

    $architecture = if ($env:PROCESSOR_ARCHITEW6432) {
        $env:PROCESSOR_ARCHITEW6432
    } else {
        $env:PROCESSOR_ARCHITECTURE
    }
    $nativeTarget = switch ($architecture) {
        'AMD64' { 'x86_64-pc-windows-msvc' }
        'ARM64' { 'aarch64-pc-windows-msvc' }
        default { $null }
    }
    if (-not $nativeTarget) { throw "Unsupported Windows architecture: $architecture" }
    if ($Target -ne $nativeTarget) {
        throw "Development requires a sidecar that runs on this computer. Use -Target $nativeTarget (cross-target builds are supported by build.ps1, not dev.ps1)."
    }

    $node = Get-Command node -ErrorAction SilentlyContinue
    if (-not $node) { throw 'Node.js 20+ was not found in PATH.' }
    $nodeVersionText = (& node --version).Trim() -replace '^v', ''
    $nodeMajor = if ($nodeVersionText -match '^([0-9]+)\.') { [int]$Matches[1] } else { 0 }
    if ($LASTEXITCODE -ne 0 -or $nodeMajor -lt 20) {
        throw "Tauri requires Node.js 20+. Found: $nodeVersionText"
    }
    if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
        throw 'npm was not found in PATH.'
    }

    & .\prepare-sidecar.ps1 -Target $Target -Debug
    if ($LASTEXITCODE -ne 0) { throw "Sidecar preparation failed: $LASTEXITCODE" }

    $tauriCommand = Join-Path $PSScriptRoot 'node_modules\.bin\tauri.cmd'
    if (-not (Test-Path $tauriCommand -PathType Leaf)) {
        & npm ci
        if ($LASTEXITCODE -ne 0) { throw "npm ci failed: $LASTEXITCODE" }
    }

    & npm run dev
    if ($LASTEXITCODE -ne 0) { throw "Tauri dev exited with code $LASTEXITCODE" }
}
finally { Pop-Location }
