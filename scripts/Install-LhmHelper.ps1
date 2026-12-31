<#
.SYNOPSIS
    Compiles and installs the optional crash-isolated LibreHardwareMonitor helper
    (tm-lhm-helper.exe) into %APPDATA%\rustyfiles-traffic-monitor so CPU package/core
    and motherboard temperatures persist across RustyFiles Add-on Store updates.
.DESCRIPTION
    Uses Windows' built-in .NET Framework 4.x C# compiler (csc.exe) — no .NET SDK required.
    Pass the path to LibreHardwareMonitorLib.dll (or a folder containing it) via -LhmDll,
    or place LibreHardwareMonitorLib.dll in helpers\tm-lhm-helper\ or $env:TRAFFICMONITOR_LHM_DIR.
.EXAMPLE
    .\scripts\Install-LhmHelper.ps1 -LhmDll "C:\Tools\LibreHardwareMonitor\LibreHardwareMonitorLib.dll"
.EXAMPLE
    .\scripts\Install-LhmHelper.ps1 -LhmDll "C:\Tools\LibreHardwareMonitor"
#>
param(
    [string] $LhmDll = '',
    [string] $InstallDir = (Join-Path $env:APPDATA 'rustyfiles-traffic-monitor')
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$helperSrc = Join-Path $root 'helpers\tm-lhm-helper\Program.cs'
$licenseSrc = Join-Path $root 'helpers\tm-lhm-helper\LibreHardwareMonitor-LICENSE.txt'

if (-not (Test-Path -LiteralPath $helperSrc)) {
    throw "Missing helper source: $helperSrc"
}

$cscCandidates = @(
    'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe',
    (Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe')
)
$csc = $cscCandidates | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
if (-not $csc) {
    throw "Could not find .NET Framework 4.x x64 csc.exe under $env:WINDIR\Microsoft.NET\Framework64\v4.0.30319"
}

$resolvedInput = $LhmDll
if ($resolvedInput -and (Test-Path -LiteralPath $resolvedInput -PathType Container)) {
    $resolvedInput = Join-Path $resolvedInput 'LibreHardwareMonitorLib.dll'
}

$lhmCandidates = @(
    $resolvedInput,
    (Join-Path $root 'helpers\tm-lhm-helper\LibreHardwareMonitorLib.dll'),
    (Join-Path $InstallDir 'LibreHardwareMonitorLib.dll'),
    $(if ($env:TRAFFICMONITOR_LHM_DIR) { Join-Path $env:TRAFFICMONITOR_LHM_DIR 'LibreHardwareMonitorLib.dll' }),
    (Join-Path $env:APPDATA 'TrafficMonitor\LibreHardwareMonitorLib.dll')
) | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) }

$lhmSrc = $lhmCandidates | Select-Object -First 1
if (-not $lhmSrc) {
    throw @"
LibreHardwareMonitorLib.dll not found.
Download LibreHardwareMonitor from https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases,
extract it, and run:
  .\scripts\Install-LhmHelper.ps1 -LhmDll "C:\path\to\LibreHardwareMonitorLib.dll"
"@
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$lhmDest = Join-Path $InstallDir 'LibreHardwareMonitorLib.dll'
$helperExe = Join-Path $InstallDir 'tm-lhm-helper.exe'
$licenseDest = Join-Path $InstallDir 'LibreHardwareMonitor-LICENSE.txt'

if ((Resolve-Path -LiteralPath $lhmSrc).Path -ne (Resolve-Path -LiteralPath $InstallDir).Path + '\LibreHardwareMonitorLib.dll') {
    Copy-Item -LiteralPath $lhmSrc -Destination $lhmDest -Force
}
if (Test-Path -LiteralPath $licenseSrc) {
    Copy-Item -LiteralPath $licenseSrc -Destination $licenseDest -Force
}

& $csc /nologo /optimize+ /platform:x64 /target:exe "/out:$helperExe" "/reference:$lhmDest" $helperSrc
if ($LASTEXITCODE -ne 0) {
    throw "Failed to compile tm-lhm-helper.exe (exit $LASTEXITCODE)"
}

Write-Host "Installed tm-lhm-helper.exe and LibreHardwareMonitorLib.dll into: $InstallDir"
Write-Host "Restart TrafficMonitor to activate LibreHardwareMonitor sensor readings (note: Windows CPU MSR sensors require running elevated or using HWiNFO64/LHM background telemetry)."
