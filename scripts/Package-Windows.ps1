param(
    [string] $Fork = (Join-Path $PSScriptRoot '..\..\rustyfiles'),
    [string] $LhmDll = ''
)
$ErrorActionPreference='Stop'
$root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$out=(New-Item -Path (Join-Path $root 'dist\windows') -ItemType Directory -Force).FullName
$id='rustyfiles-traffic-monitor'
$exe=Join-Path $out "$id.exe"
Copy-Item -LiteralPath "$root\target\release\$id.exe" -Destination $exe -Force
Copy-Item -LiteralPath "$root\assets\providers\LICENSE" -Destination "$out\Provider-icons-LICENSE.txt" -Force

$zipFiles = [System.Collections.Generic.List[string]]::new()
$zipFiles.Add($exe)
$zipFiles.Add("$out\Provider-icons-LICENSE.txt")

# Build crash-isolated LibreHardwareMonitor helper (tm-lhm-helper.exe) using Windows built-in .NET Framework 4.x csc.exe
$lhmCandidates = @(
    $LhmDll,
    (Join-Path $root 'helpers\tm-lhm-helper\LibreHardwareMonitorLib.dll'),
    (Join-Path $root '..\TrafficMonitor\OpenHardwareMonitorApi\LibreHardwareMonitorLib.dll'),
    $(if ($env:TRAFFICMONITOR_LHM_DIR) { Join-Path $env:TRAFFICMONITOR_LHM_DIR 'LibreHardwareMonitorLib.dll' })
) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }

$csc = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$helperSrc = Join-Path $root 'helpers\tm-lhm-helper\Program.cs'
if ($lhmCandidates.Count -gt 0 -and (Test-Path -LiteralPath $csc) -and (Test-Path -LiteralPath $helperSrc)) {
    $lhmSrc = $lhmCandidates[0]
    $lhmDest = Join-Path $out 'LibreHardwareMonitorLib.dll'
    $helperExe = Join-Path $out 'tm-lhm-helper.exe'
    $lhmLic = Join-Path $out 'LibreHardwareMonitor-LICENSE.txt'
    Copy-Item -LiteralPath $lhmSrc -Destination $lhmDest -Force
    Copy-Item -LiteralPath (Join-Path $root 'helpers\tm-lhm-helper\LibreHardwareMonitor-LICENSE.txt') -Destination $lhmLic -Force
    & $csc /nologo /optimize+ /platform:x64 /target:exe /out:$helperExe /reference:$lhmDest $helperSrc
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to compile tm-lhm-helper.exe (exit $LASTEXITCODE)"
    }
    Copy-Item -LiteralPath $helperExe -Destination "$root\target\release\tm-lhm-helper.exe" -Force
    Copy-Item -LiteralPath $lhmDest -Destination "$root\target\release\LibreHardwareMonitorLib.dll" -Force
    $zipFiles.Add($helperExe)
    $zipFiles.Add($lhmDest)
    $zipFiles.Add($lhmLic)
}

$zip=Join-Path $out "$id-0.1.3-x64.zip"
Compress-Archive -LiteralPath $zipFiles.ToArray() -DestinationPath $zip -Force
$list=Get-Content -LiteralPath "$Fork\addons.json" -Encoding UTF8 -Raw | ConvertFrom-Json
$info=$list.addons | Where-Object id -eq $id
$info.version='0.1.3'
$info.files.x64.url=$zip
$info.files.x64.size=(Get-Item -LiteralPath $zip).Length
$info.files.x64.sha256=(Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
$info.summary='Network and hardware readings beside Start, with optional AI quotas'
$info.description='Live traffic and sensor history. Supports the patched Dock or an independent panel. Every DLL in the plugins folder (%APPDATA%\rustyfiles-traffic-monitor\plugins) is loaded when the monitor starts unless disabled in Settings. Optional Antigravity, Codex, Kiro and Copilot sources can contact their services when enabled. Enable only plugins you trust.'
$info.usage='Open to start. Click to customize placement and quota icons. Right-click for quick actions.'
[IO.File]::WriteAllText("$out\addons.json",($list|ConvertTo-Json -Depth 32),[Text.UTF8Encoding]::new($false))
Copy-Item -LiteralPath "$Fork\target\release\rustyfiles.exe" -Destination "$out\rustyfiles.exe" -Force
Copy-Item -LiteralPath "$PSScriptRoot\Start-With-Monitor.ps1" -Destination $out -Force
$hashTargets = @($exe, $zip, "$out\rustyfiles.exe")
if (Test-Path -LiteralPath "$out\tm-lhm-helper.exe") { $hashTargets += "$out\tm-lhm-helper.exe" }
Get-FileHash -Algorithm SHA256 -LiteralPath $hashTargets | ForEach-Object { "$($_.Hash.ToLowerInvariant())  $(Split-Path $_.Path -Leaf)" } | Set-Content -Encoding ASCII "$out\SHA256SUMS.txt"
Write-Output $out
