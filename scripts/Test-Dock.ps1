# Test the actual release process without sending any data to the user's Dock.
param([switch] $PluginFixture, [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustyfiles-traffic-monitor.exe'))
$ErrorActionPreference='Stop'
$root=Join-Path ([IO.Path]::GetTempPath()) ("monitor-test-"+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
if ($PluginFixture) {
    $plugins=(New-Item -ItemType Directory -Path (Join-Path $root 'plugins')).FullName
    Copy-Item -LiteralPath "$PSScriptRoot\..\target\release\examples\fixture.dll" -Destination "$plugins\fixture.dll"
}
$oldLook=$env:RUSTYFILES_LOOK
$env:RUSTYFILES_LOOK=Join-Path $root 'look.json'
[IO.File]::WriteAllText($env:RUSTYFILES_LOOK,'{"version":1,"theme":"dark","material":"solid","font":"Segoe UI","text_percent":100}')
$sample=Join-Path $root 'sample.json'
[IO.File]::WriteAllText($sample,'{"schema_version":1,"accounts":[{"is_active":true,"id":"fixture","has_gemini":true,"g_5h":0.82,"g_wk":0.61}]}')
[IO.File]::WriteAllText((Join-Path $root 'config.toml'),@"
[panel]
slot=1
[taskbar]
plugin_display_items=["mock_gdi","mock_drawer"]
[providers]
sources=[{enabled=true,show_icon=true,snapshot='$sample'},{},{},{}]
"@)
[bigint] $h=0
foreach ($b in [Text.Encoding]::UTF8.GetBytes($root.ToLowerInvariant())) { $h=($h*131+$b)%([bigint]::Pow(2,64)) }
$name="rustyfiles-monitor-v1-"+([uint64]$h).ToString('x16')
$pipe=[IO.Pipes.NamedPipeServerStream]::new($name,[IO.Pipes.PipeDirection]::InOut,1,[IO.Pipes.PipeTransmissionMode]::Message,[IO.Pipes.PipeOptions]::Asynchronous)
try {
    $p=Start-Process -FilePath $Exe -ArgumentList @('--isolated','--config-dir',('"' + $root + '"'),'--headless-smoke','6500') -PassThru -WindowStyle Hidden
    for($j=0;$j -lt 3;$j++){
        if(!$pipe.WaitForConnectionAsync().Wait(5000)){throw "No frame, exit $($p.ExitCode) in $root"}
        $buf=[byte[]]::new(16384)
        $n=$pipe.Read($buf,0,$buf.Length)
        $frame=[Text.Encoding]::UTF8.GetString($buf,0,$n)|ConvertFrom-Json
        if ($frame.v -ne 1 -or $frame.slot -ne 1 -or $frame.width -gt 480) {throw 'Bad Dock frame'}
        $pipe.Write([byte[]]@(1,1,0),0,3)
        $pipe.WaitForPipeDrain()
        $pipe.Disconnect()
        if ($j -eq 0) {[IO.File]::WriteAllText($env:RUSTYFILES_LOOK,'{"version":1,"theme":"light","material":"solid","font":"Segoe UI","text_percent":112}')}
    }
    $frame | ConvertTo-Json -Depth 7
    if ($frame.tip -notmatch '82%') {throw 'Missing Antigravity fixture'}
    if (!$p.WaitForExit(10000) -or $p.ExitCode -ne 0) {throw "Monitor failed in $root"}
    $status=Get-Content -LiteralPath (Join-Path $root 'runtime-status.json') -Raw | ConvertFrom-Json
    if ($PluginFixture -and ($status.plugin_items_count -ne 2 -or $status.plugins_loaded -notcontains "MockPlugin" -or ($frame | ConvertTo-Json -Depth 7) -notmatch '42%')) {throw "DLL helper failed in $root"}
    if ($status.metrics_ticks -lt 2) {throw 'No live updates'}
    Write-Output "Passed with $($status.metrics_ticks) updates. Isolated files in $root"
} finally {
    $env:RUSTYFILES_LOOK=$oldLook
    $pipe.Dispose()
}
