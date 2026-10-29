# ============================================================================
#  Labs Hub — сборка релиза
#  Собирает release и кладёт в dist\ :
#    - LabsHub.exe                      (один файл, ничего больше не нужно)
#    - LabsHub-v<версия>-win64.zip      (тот же exe в архиве)
#
#  Использование:  .\build.ps1              — собрать релиз
#                  .\build.ps1 -NoZip       — без zip-архива
#                  .\build.ps1 -OpenFolder  — открыть dist в проводнике
# ============================================================================
param(
    [switch]$NoZip,
    [switch]$OpenFolder
)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

Write-Host "== Labs Hub: релизная сборка ==" -ForegroundColor Cyan

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "[!] Не найден 'cargo'. Установите Rust: https://rustup.rs" -ForegroundColor Red
    Read-Host "Нажмите Enter для выхода"
    exit 1
}

# --- Версия из [package] в Cargo.toml (первое "version =" в начале строки) ----
$tomlPath = Join-Path $PSScriptRoot "Cargo.toml"
$version  = "0.0.0"
$m = Select-String -Path $tomlPath -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
if ($m) { $version = $m.Matches[0].Groups[1].Value }
Write-Host "Версия: $version"

# --- Сборка -------------------------------------------------------------------
cargo build --release
if ($LASTEXITCODE -ne 0) {
    Write-Host "Сборка завершилась с ошибкой." -ForegroundColor Red
    Read-Host "Нажмите Enter для выхода"
    exit $LASTEXITCODE
}

# --- Артефакты в dist\ ---------------------------------------------------------
$dist = Join-Path $PSScriptRoot "dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null

$built = Join-Path $PSScriptRoot "target\release\LabsHub.exe"
$final = Join-Path $dist "LabsHub.exe"
Copy-Item $built $final -Force

$sizeMb = [math]::Round((Get-Item $final).Length / 1MB, 1)
Write-Host ""
Write-Host "EXE:  $final  ($sizeMb МБ)" -ForegroundColor Green

if (-not $NoZip) {
    $zip = Join-Path $dist "LabsHub-v$version-win64.zip"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    Compress-Archive -Path $final -DestinationPath $zip
    $zipMb = [math]::Round((Get-Item $zip).Length / 1MB, 1)
    Write-Host "ZIP:  $zip  ($zipMb МБ)" -ForegroundColor Green
}

Write-Host ""
Write-Host "Готово. LabsHub.exe — самодостаточный: настройки хранятся в %USERPROFILE%\.labshub, проекты по умолчанию в %USERPROFILE%\LabsHub." -ForegroundColor Cyan
Write-Host "Для работы нужны только Git и Node.js в PATH." -ForegroundColor DarkGray

if ($OpenFolder) { Invoke-Item $dist }
