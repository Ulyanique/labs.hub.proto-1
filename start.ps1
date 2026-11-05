# ============================================================================
#  Labs Hub — быстрый запуск
#  Собирает проект (только если исходники изменились) и запускает LabsHub.exe
#
#  Использование:  .\start.ps1          — запуск (с пересборкой при изменениях)
#                  .\start.ps1 -Build   — принудительная пересборка перед запуском
# ============================================================================
param(
    [switch]$Build
)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

function Test-Tool($name, $hint) {
    if (Get-Command $name -ErrorAction SilentlyContinue) { return $true }
    Write-Host "[!] Не найден '$name'. $hint" -ForegroundColor Yellow
    return $false
}

Write-Host "== Labs Hub ==" -ForegroundColor Cyan

# --- Проверки окружения -------------------------------------------------------
if (-not (Test-Tool cargo "Установите Rust: https://rustup.rs")) {
    Read-Host "Нажмите Enter для выхода"
    exit 1
}
Test-Tool git  "Git нужен для клонирования и обновления репозиториев: https://git-scm.com" | Out-Null
Test-Tool node "Node.js нужен для запуска Node-проектов: https://nodejs.org" | Out-Null
if (-not (Get-Command pnpm -ErrorAction SilentlyContinue)) {
    Write-Host "[i] Совет: поставьте pnpm (npm i -g pnpm) — его общий стор делает node_modules почти бесплатными для всех проектов сразу." -ForegroundColor DarkGray
}

$exe = Join-Path $PSScriptRoot "target\release\LabsHub.exe"

# --- Нужно ли пересобирать? ---------------------------------------------------
$needBuild = $Build.IsPresent
if (-not (Test-Path $exe)) {
    $needBuild = $true
}
elseif (-not $needBuild) {
    $exeTime  = (Get-Item $exe).LastWriteTime
    $srcNewer = Get-ChildItem (Join-Path $PSScriptRoot "src") -Recurse -File |
        Where-Object { $_.LastWriteTime -gt $exeTime }
    $tomlNewer = (Get-Item (Join-Path $PSScriptRoot "Cargo.toml")).LastWriteTime -gt $exeTime
    if ($srcNewer -or $tomlNewer) { $needBuild = $true }
}

if ($needBuild) {
    Write-Host "Сборка (первый раз может занять пару минут — качаются crates)..." -ForegroundColor Cyan
    cargo build --release
    if ($LASTEXITCODE -ne 0) {
        Write-Host "Сборка завершилась с ошибкой." -ForegroundColor Red
        Read-Host "Нажмите Enter для выхода"
        exit $LASTEXITCODE
    }
    Write-Host "Готово." -ForegroundColor Green
}

# --- Запуск -------------------------------------------------------------------
Write-Host "Запуск Labs Hub..." -ForegroundColor Cyan
Start-Process -FilePath $exe -WorkingDirectory $PSScriptRoot
