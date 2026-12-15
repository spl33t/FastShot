param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'),
    [switch]$Detach
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
if (@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object { $_.CommandLine -match '--capture|--demo|--detach' }).Count) {
    throw 'Leave the existing capture untouched before measuring palette dragging'
}
$taskSource = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'verify-detach.ps1'))
$taskMatch = [regex]::Match($taskSource, "(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
if (-not $taskMatch.Success) { throw 'Synthetic fixture source was not found' }
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition ($taskMatch.Groups[1].Value + @'
public static class PaletteDragTrace {
    public sealed class Sample {
        public long Milliseconds;
        public int PointerX, PointerY, Left, Top;
    }
    public static Sample[] Samples;
    public static void Measure(IntPtr window, int left, int top) {
        var samples = new System.Collections.Generic.List<Sample>();
        var clock = System.Diagnostics.Stopwatch.StartNew();
        using (var stop = new ManualResetEvent(false)) {
            var sampler = new Thread(() => {
                DetachProbe.SetThreadDpiAwarenessContext(new IntPtr(-4));
                while (!stop.WaitOne(1)) {
                    DetachProbe.RECT bounds;
                    if (!DetachProbe.GetWindowRect(window, out bounds)) break;
                    var cursor = DetachProbe.Cursor().Position;
                    samples.Add(new Sample { Milliseconds = clock.ElapsedMilliseconds,
                        PointerX = cursor.X, PointerY = cursor.Y, Left = bounds.Left, Top = bounds.Top });
                }
            });
            sampler.IsBackground = true;
            sampler.Start();
            try {
                DetachProbe.DragWindow(window, 280, 2, left, top);
                Thread.Sleep(150);
            } finally { stop.Set(); sampler.Join(); Samples = samples.ToArray(); }
        }
    }
}
'@)
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskOutputRoot = Join-Path $taskRoot ('artifacts\palette-drag-measurements\' + [guid]::NewGuid().ToString('N'))
$taskSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskSession ([DetachProbe])
$taskPreviousConfig = $env:FASTSHOT_CONFIG_DIR
try {
    Invoke-InteractiveScenario $taskSession 'Панель: измерение траектории' 'Тест перетащит панель в обе стороны и измерит обратные скачки окна.' {
        $taskOutput = Join-Path $taskOutputRoot ([guid]::NewGuid().ToString('N'))
        $taskConfig = Join-Path $taskOutput 'config'
        [void][IO.Directory]::CreateDirectory($taskConfig)
        $taskProcess = $null
        try {
            $env:FASTSHOT_CONFIG_DIR = $taskConfig
            $taskArguments = @('--demo')
            if ($Detach) { $taskArguments += '--detach' }
            $taskProcess = Start-InteractiveProcess -Session $taskSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList $taskArguments -WindowStyle Hidden -PassThru
            $taskDeadline = [DateTime]::UtcNow.AddSeconds(15)
            do {
                $taskSession.RequireActive()
                if ($taskProcess.HasExited) { throw 'Synthetic capture exited before its palette appeared' }
                $taskPalette = [DetachProbe]::Find($taskProcess.Id, $true)
                if ($taskPalette -ne [IntPtr]::Zero) { break }
                Start-Sleep -Milliseconds 50
            } while ([DateTime]::UtcNow -lt $taskDeadline)
            if ($taskPalette -eq [IntPtr]::Zero) { throw 'Synthetic palette did not appear' }
            Start-Sleep -Milliseconds 500
            $taskCanvas = [DetachProbe]::Find($taskProcess.Id, $false)
            [DetachProbe]::keybd_event(18,0,0,[UIntPtr]::Zero)
            [DetachProbe]::keybd_event(18,0,2,[UIntPtr]::Zero)
            if (-not [DetachProbe]::SetForegroundWindow($taskCanvas)) { throw 'Cannot activate the synthetic capture' }
            [DetachProbe]::Escape()
            Start-Sleep -Milliseconds 250
            $taskResults = @()
            foreach ($taskTarget in @(@(100,180), @(650,350), @(180,100), @(600,400))) {
                $taskSession.RequireActive()
                [PaletteDragTrace]::Measure($taskPalette, $taskTarget[0], $taskTarget[1])
                $taskSamples = [PaletteDragTrace]::Samples
                $taskEvidence = [DetachProbe]::LastWindowDrag
                $taskDirectionX = [Math]::Sign($taskTarget[0] - $taskEvidence.WindowAtStart.Left)
                $taskDirectionY = [Math]::Sign($taskTarget[1] - $taskEvidence.WindowAtStart.Top)
                $taskReverse = 0
                for ($taskIndex = 1; $taskIndex -lt $taskSamples.Count; $taskIndex++) {
                    $taskReverse = [Math]::Max($taskReverse, -$taskDirectionX * ($taskSamples[$taskIndex].Left - $taskSamples[$taskIndex-1].Left))
                    $taskReverse = [Math]::Max($taskReverse, -$taskDirectionY * ($taskSamples[$taskIndex].Top - $taskSamples[$taskIndex-1].Top))
                }
                $taskFinal = $taskSamples[-1]
                $taskResult = [pscustomobject]@{
                    Detach = [bool]$Detach; Target = $taskTarget; MaximumReversePixels = $taskReverse
                    FinalErrorPixels = [Math]::Max([Math]::Abs($taskFinal.Left-$taskTarget[0]), [Math]::Abs($taskFinal.Top-$taskTarget[1]))
                    NativeDrag = $taskEvidence; Samples = $taskSamples
                }
                $taskResults += $taskResult
                Write-Output ("Target {0},{1}: reverse {2}px, final error {3}px" -f $taskTarget[0],$taskTarget[1],$taskReverse,$taskResult.FinalErrorPixels)
            }
            $taskResults | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $taskOutput 'trajectory.json') -Encoding UTF8
            Write-Output "Measurements: $taskOutput"
        }
        finally {
            if ($taskProcess -and -not $taskProcess.HasExited) {
                $taskCanvas = [DetachProbe]::Find($taskProcess.Id, $false)
                if ($taskCanvas -ne [IntPtr]::Zero) { [void][DetachProbe]::PostMessageW($taskCanvas, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
                if (-not $taskProcess.WaitForExit(3000)) { $taskProcess.Kill(); $taskProcess.WaitForExit() }
            }
            $env:FASTSHOT_CONFIG_DIR = $taskPreviousConfig
        }
    }
}
finally { $taskSession.Dispose(); Save-InteractiveTestReport $taskSession }
