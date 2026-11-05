# CI (Windows): check + clippy + test + build + smoke run.
# Result: .ci/check.log (full) + .ci/STATUS (machine-readable one-liner).
# Exits non-zero on the first failing step so the push shows a red check;
# the workflow commits the log back to the branch regardless (if: always).
$ErrorActionPreference = 'Continue'
Set-Location -Path $PSScriptRoot\..

New-Item -ItemType Directory -Force -Path '.ci' | Out-Null
$log = Join-Path $PWD '.ci\check.log'
$status = Join-Path $PWD '.ci\STATUS'

"== Labs Hub Windows CI $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') ==" | Out-File $log -Encoding utf8
"commit: $(git rev-parse HEAD)" | Out-File $log -Append -Encoding utf8
"rustc: $(rustc --version)" | Out-File $log -Append -Encoding utf8
"cargo: $(cargo --version)" | Out-File $log -Append -Encoding utf8

$script:failed = $null
function Run-Step($name, $cmdArgs) {
    "`n-- $name --" | Out-File $log -Append -Encoding utf8
    $out = & cargo @cmdArgs 2>&1 | Out-String
    $code = $LASTEXITCODE
    $out | Out-File $log -Append -Encoding utf8
    "$name exit: $code" | Out-File $log -Append -Encoding utf8
    if ($code -ne 0 -and $script:failed -eq $null) { $script:failed = $name }
}

Run-Step 'check'  @('check', '--all-targets')
Run-Step 'clippy' @('clippy', '--all-targets')
Run-Step 'test'   @('test')
Run-Step 'build'  @('build')

"`n-- smoke: LabsHub.exe --version --" | Out-File $log -Append -Encoding utf8
if (Test-Path '.\target\debug\LabsHub.exe') {
    $v = & '.\target\debug\LabsHub.exe' --version 2>&1 | Out-String
    $v.Trim() | Out-File $log -Append -Encoding utf8
    "smoke exit: $LASTEXITCODE" | Out-File $log -Append -Encoding utf8
    if ($LASTEXITCODE -ne 0 -and $script:failed -eq $null) { $script:failed = 'smoke' }
} else {
    "smoke: exe not found" | Out-File $log -Append -Encoding utf8
    if ($script:failed -eq $null) { $script:failed = 'smoke' }
}

if ($script:failed -eq $null) {
    "`nOVERALL: OK" | Out-File $log -Append -Encoding utf8
    "OK" | Out-File $status -Encoding utf8
    exit 0
} else {
    "`nOVERALL: FAILED (first failing step: $script:failed)" | Out-File $log -Append -Encoding utf8
    "FAILED:$script:failed" | Out-File $status -Encoding utf8
    exit 1
}
