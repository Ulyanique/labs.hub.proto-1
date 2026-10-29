[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc'
)

$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if ($env:OS -ne 'Windows_NT') {
        throw 'desktop/build.ps1 builds the Windows Tauri app and must run on Windows.'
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

    & .\prepare-sidecar.ps1 -Target $Target
    if ($LASTEXITCODE -ne 0) { throw "Sidecar preparation failed: $LASTEXITCODE" }

    $tauriCommand = Join-Path $PSScriptRoot 'node_modules\.bin\tauri.cmd'
    if (-not (Test-Path $tauriCommand -PathType Leaf)) {
        & npm ci
        if ($LASTEXITCODE -ne 0) { throw "npm ci failed: $LASTEXITCODE" }
    }

    # The desktop wrapper must use the same architecture as its sidecar.
    & npm run build -- --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Tauri build failed: $LASTEXITCODE" }

    $bundleDir = Join-Path $PSScriptRoot "src-tauri\target\$Target\release\bundle"
    if (Test-Path $bundleDir -PathType Container) {
        Write-Host "Bundles: $bundleDir" -ForegroundColor Green
    }
    else {
        Write-Host 'Tauri build completed. Check the target output directory under src-tauri\target.' -ForegroundColor Green
    }
}
finally { Pop-Location }
