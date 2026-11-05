# Labs Hub - быстрая проверка: cargo check + clippy, итоги в check.log.
# Если что-то красное — пришлите check.log, по нему всё будет видно.
$ErrorActionPreference = 'Continue'
Set-Location -Path $PSScriptRoot

$log = Join-Path $PSScriptRoot 'check.log'
"== Labs Hub check $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') ==" | Out-File $log -Encoding utf8
"rustc: $(rustc --version)" | Out-File $log -Append -Encoding utf8
"cargo: $(cargo --version)" | Out-File $log -Append -Encoding utf8

function Run-Step($name, $args) {
    "`n-- $name --" | Out-File $log -Append -Encoding utf8
    Write-Host "`n-- $name --" -ForegroundColor Cyan
    $out = & cargo @args 2>&1 | Out-String
    $code = $LASTEXITCODE
    $out | Out-File $log -Append -Encoding utf8
    ($out -split "`n" | Select-Object -Last 6) | Write-Host
    "$name exit: $code" | Out-File $log -Append -Encoding utf8
    Write-Host "$name exit: $code" -ForegroundColor ($(if ($code -eq 0) { 'Green' } else { 'Red' }))
}

Run-Step 'fmt'    @('fmt', '--check')
Run-Step 'check'  @('check', '--all-targets')
Run-Step 'clippy' @('clippy', '--all-targets')
Run-Step 'test'   @('test')

Write-Host "`nГотово. Полный лог: check.log" -ForegroundColor Cyan
