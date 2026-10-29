[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc'
)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    & .\prepare-sidecar.ps1 -Target $Target
    if (-not (Test-Path 'node_modules')) { npm install }
    npm run tauri build
    Write-Host 'Bundles: desktop\src-tauri\target\release\bundle'
}
finally { Pop-Location }
