param(
    [string]$Executable=(Join-Path $PSScriptRoot '..\artifacts\memory-components\profiler\FastShotMemoryProfile.exe'),
    [string]$ControlExecutable=(Join-Path $PSScriptRoot '..\artifacts\releases\0.2.6\FastShot.exe'),
    [ValidateRange(1,5)][int]$Repeats=2,
    [ValidateRange(0,32)][int]$ExpectedRetainedAdapters=0,
    [switch]$GraphicsOnly
)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Windows.Forms
$taskSource=[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'measure-resources.ps1'))
$taskMatch=[regex]::Match($taskSource,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
if(-not $taskMatch.Success){throw 'Resource probe source was not found'}
Add-Type -TypeDefinition $taskMatch.Groups[1].Value
Add-Type -Path (Join-Path $PSScriptRoot 'MemoryMapProbe.cs')
[void][ResourceProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskRoot=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskBinary=[IO.Path]::GetFullPath($Executable)
$taskControl=[IO.Path]::GetFullPath($ControlExecutable)
if(-not (Test-Path -LiteralPath $taskBinary)){throw 'Build the memory-profile feature before running this tool'}
$taskHardware=@{cpu=@(Get-CimInstance Win32_Processor|Select-Object -ExpandProperty Name);gpu=@(Get-CimInstance Win32_VideoController|Select-Object -ExpandProperty Name);logical_processors=[Environment]::ProcessorCount}
$taskSession=New-InteractiveTestSession
Connect-InteractiveInputGuard $taskSession ([ResourceProbe])
function Wait-Component([scriptblock]$Condition,[string]$Description){
    $taskDeadline=[DateTime]::UtcNow.AddSeconds(40)
    do{$taskSession.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 100}while([DateTime]::UtcNow -lt $taskDeadline)
    throw "Timed out: $Description"
}
try {
    $taskCases=if($GraphicsOnly){@('graphics-only')}else{@('control','graphics-only')+@(1..$Repeats|ForEach-Object {"profile-$_"})}
    foreach($taskCase in $taskCases){
        Invoke-InteractiveScenario $taskSession ("Память по компонентам: $taskCase") 'Отдельная копия захватит экран, запишет размеры выделений, графических ресурсов и карту памяти. Ваш экземпляр FastShot и его настройки не изменяются.' {
            $taskAttempt=Join-Path $taskRoot ('artifacts\memory-components\'+$taskCase+'-'+[Guid]::NewGuid().ToString('N'))
            $taskOldConfig=$env:FASTSHOT_CONFIG_DIR;$taskOldProfile=$env:FASTSHOT_MEMORY_PROFILE;$taskProcess=$null
            $env:FASTSHOT_CONFIG_DIR=Join-Path $taskAttempt 'config';[void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
            [IO.File]::WriteAllText((Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json'),'{"autostart":false,"auto_update":false}',[Text.UTF8Encoding]::new($false))
            $taskStages=Join-Path $taskAttempt 'stages.jsonl'
            try {
                if(@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'"|Where-Object {$_.CommandLine -match '--capture|--demo|--detach'}).Count){throw [FastShot.Testing.TestEnvironmentException]::new('A user capture is open; it is left untouched',$null)}
                $taskSelected=if($taskCase -eq 'control'){$taskControl}else{$taskBinary}
                $env:FASTSHOT_MEMORY_PROFILE=if($taskCase -eq 'control'){$null}else{$taskStages}
                $taskArgument=if($taskCase -eq 'graphics-only'){'--memory-graphics-probe'}else{'--capture'}
                $taskProcess=Start-InteractiveProcess -Session $taskSession -FilePath $taskSelected -ArgumentList $taskArgument -PassThru
                if($taskCase -eq 'graphics-only'){
                    Wait-Component {$taskProcess.HasExited} 'isolated graphics probe completes'
                    if($taskProcess.ExitCode -ne 0){throw 'Graphics probe failed'}
                    $taskRows=@(Get-Content -LiteralPath $taskStages -Encoding UTF8|ForEach-Object {$_|ConvertFrom-Json})
                    if($taskRows[-1].stage -ne 'run_finished'){throw 'Graphics teardown snapshot is missing'}
                    [IO.File]::WriteAllText((Join-Path $taskAttempt 'result.json'),(@{case=$taskCase;executable=$taskSelected;sha256=(Get-FileHash -LiteralPath $taskSelected).Hash;hardware=$taskHardware;interactive_report=$taskSession.ReportPath}|ConvertTo-Json -Depth 7),[Text.UTF8Encoding]::new($false))
                    foreach($taskRow in $taskRows){Write-Output ("{0}: private {1:N2} MiB / resident {2:N2} MiB" -f $taskRow.stage,($taskRow.process.private_commit/1MB),($taskRow.process.working_set/1MB))}
                    Write-Output "Isolated graphics report: $taskAttempt"
                    return
                }
                Wait-Component { if($taskProcess.HasExited){throw 'Profiled editor exited early'};[ResourceProbe]::Presented([ResourceProbe]::Find($taskProcess.Id,'FastShot')) } 'first editor frame'
                if($taskCase -eq 'control'){[void][ResourceProbe]::Sample($taskProcess,8500)}
                else {Wait-Component { if($taskProcess.HasExited){throw 'Profiled editor exited early'};[IO.File]::Exists($taskStages) -and [IO.File]::ReadAllText($taskStages).Contains('"stage":"steady_2"') } 'settled component snapshots'}
                $taskSnapshot=[ResourceProbe]::Read($taskProcess,0)
                $taskMap=[MemoryMapProbe]::Read($taskProcess.Id)
                $taskSession.RequireActive()
                [IO.File]::WriteAllText((Join-Path $taskAttempt 'memory-map.json'),($taskMap|ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
                $taskResult=@{case=$taskCase;executable=$taskSelected;sha256=(Get-FileHash -LiteralPath $taskSelected).Hash;hardware=$taskHardware;process=$taskSnapshot;interactive_report=$taskSession.ReportPath;screen=@{width=[Windows.Forms.SystemInformation]::VirtualScreen.Width;height=[Windows.Forms.SystemInformation]::VirtualScreen.Height}}
                [ResourceProbe]::Post([ResourceProbe]::Find($taskProcess.Id,'FastShot'),0x10,0)
                Wait-Component {$taskProcess.HasExited} 'editor releases resources and exits'
                if($taskProcess.ExitCode -ne 0){throw 'Profiled editor did not exit successfully'}
                if($taskCase -ne 'control'){
                    $taskRows=@(Get-Content -LiteralPath $taskStages -Encoding UTF8|ForEach-Object {$_|ConvertFrom-Json})
                    if($taskRows[-1].stage -ne 'run_finished'){throw 'Shutdown allocation snapshot is missing'}
                    $taskSteady=@($taskRows|Where-Object {$_.stage -eq 'steady_2'})[-1]
                    $taskGpu=$taskSteady.detail.gpu
                    if($ExpectedRetainedAdapters -gt 0 -and ($null -eq $taskGpu -or $null -eq $taskGpu.available_adapters -or @($taskGpu.available_adapters).Count -ne $ExpectedRetainedAdapters)){throw "Expected $ExpectedRetainedAdapters retained adapters; missing or inconsistent GPU data"}
                    if($ExpectedRetainedAdapters -eq 1 -and $taskGpu.available_adapters[0].name -ne $taskGpu.adapter){throw 'The retained adapter differs from the rendering adapter'}
                    $taskResult.gpu=$taskGpu
                    $taskResult.rust_live_bytes=($taskSteady.rust_allocations.live_bytes|Measure-Object -Sum).Sum
                    $taskResult.profiler_headers=$taskSteady.allocation_header_bytes
                    foreach($taskRow in $taskRows){Write-Output ("{0}: private {1:N2} MiB / resident {2:N2} MiB" -f $taskRow.stage,($taskRow.process.private_commit/1MB),($taskRow.process.working_set/1MB))}
                }
                [IO.File]::WriteAllText((Join-Path $taskAttempt 'result.json'),($taskResult|ConvertTo-Json -Depth 7),[Text.UTF8Encoding]::new($false))
                Write-Output "Component memory report: $taskAttempt"
            }finally{
                try{if($taskProcess -and -not $taskProcess.HasExited){if($taskSession.IsActive){[ResourceProbe]::Post([ResourceProbe]::Find($taskProcess.Id,'FastShot'),0x10,0)};if(-not $taskProcess.WaitForExit(2000)){$taskProcess.Kill();$taskProcess.WaitForExit()}}}
                finally{$env:FASTSHOT_CONFIG_DIR=$taskOldConfig;$env:FASTSHOT_MEMORY_PROFILE=$taskOldProfile}
            }
        }
    }
}finally{$taskSession.Dispose();Save-InteractiveTestReport $taskSession}
