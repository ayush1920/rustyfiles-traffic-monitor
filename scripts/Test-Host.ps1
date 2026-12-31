param([string] $Fork=(Join-Path $PSScriptRoot '..\..\rustyfiles'))
$ErrorActionPreference='Stop'
$env:RUSTYFILES_ADDONS_MANIFEST=(Resolve-Path "$PSScriptRoot\..\dist\windows\addons.json").Path
$env:RUSTYFILES_CONFIG_DIR=Join-Path ([IO.Path]::GetTempPath()) ("monitor-host-"+[guid]::NewGuid().ToString('N'))
$env:RUSTYFILES_MULTI_INSTANCE='1'
Push-Location $Fork
try {
    .\scripts\cargo-guard.cmd test --locked -p rf-app --lib dock::traffic::tests -- --include-ignored --test-threads=1
    if ($LASTEXITCODE) {throw 'RustyFiles integration tests failed'}
} finally {Pop-Location}
