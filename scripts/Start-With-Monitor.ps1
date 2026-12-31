# Local launch only. Never stop the shell or overwrite a running installation.
$ErrorActionPreference='Stop'
$hostPath=Join-Path $PSScriptRoot 'rustyfiles.exe'
$running=Get-Process -Name rustyfiles -ErrorAction SilentlyContinue
if ($running | Where-Object { $_.Path -ne $hostPath }) {
    throw 'Another RustyFiles build is running. Exit that copy when convenient, then retry. Your shell has not been changed.'
}
$old=$env:RUSTYFILES_ADDONS_MANIFEST
try {
    $env:RUSTYFILES_ADDONS_MANIFEST=Join-Path $PSScriptRoot 'addons.json'
    if (!$running) {Start-Process -FilePath $hostPath -WorkingDirectory $PSScriptRoot}
    Start-Process -FilePath $hostPath -ArgumentList '--dock' -WorkingDirectory $PSScriptRoot -WindowStyle Hidden
    Start-Process -FilePath (Join-Path $PSScriptRoot 'rustyfiles-traffic-monitor.exe') -ArgumentList '--after-start' -WorkingDirectory $PSScriptRoot -WindowStyle Hidden
} finally { $env:RUSTYFILES_ADDONS_MANIFEST=$old }
