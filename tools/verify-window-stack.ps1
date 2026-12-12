param(
    [string]$Executable=(Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'),
    [switch]$Reproduce
)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$taskSource=[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'verify-detach.ps1'))
$taskMatch=[regex]::Match($taskSource,"(?s)-TypeDefinition @'\r?\n(.*?)\r?\n'@")
if(-not $taskMatch.Success){throw 'Native fixture source was not found'}
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -TypeDefinition $taskMatch.Groups[1].Value
Add-Type -TypeDefinition @'
using System;using System.Runtime.InteropServices;
public static class StackProbe {
 public static Action InputGuard;public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;public static Func<uint,uint> FilterMouseRelease;
 [DllImport("user32.dll")]static extern IntPtr GetTopWindow(IntPtr parent);
 [DllImport("user32.dll")]static extern IntPtr GetWindow(IntPtr window,uint command);
 [DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr window,uint flags);
 [DllImport("user32.dll")]static extern bool SetWindowPos(IntPtr window,IntPtr after,int x,int y,int w,int h,uint flags);
 [DllImport("user32.dll")]static extern bool ShowWindow(IntPtr window,int command);
 [DllImport("user32.dll")]static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr GetPropW(IntPtr window,string name);
 public static bool Above(IntPtr a,IntPtr b){if(a==IntPtr.Zero||b==IntPtr.Zero)return false;for(IntPtr w=GetTopWindow(IntPtr.Zero);w!=IntPtr.Zero;w=GetWindow(w,2)){if(w==a)return true;if(w==b)return false;}return false;}
 public static IntPtr Root(IntPtr window){return GetAncestor(window,2);}
 public static IntPtr Controller(){for(IntPtr w=GetTopWindow(IntPtr.Zero);w!=IntPtr.Zero;w=GetWindow(w,2))if(GetPropW(w,"FastShot.InteractiveTestController")!=IntPtr.Zero)return w;return IntPtr.Zero;}
 public static void Raise(IntPtr window){using(var permit=InputPermit(false)){InputGuard();if(!SetWindowPos(window,new IntPtr(-1),0,0,0,0,0x13))throw new Exception("Cannot raise the test topmost window");}}
 public static void Show(IntPtr window,bool visible){using(var permit=InputPermit(false)){InputGuard();ShowWindow(window,visible?8:0);}}
 public static void Close(IntPtr window){using(var permit=InputPermit(false)){InputGuard();PostMessageW(window,0x10,IntPtr.Zero,IntPtr.Zero);}}
}
'@
[void][DetachProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskSession=New-InteractiveTestSession
Connect-InteractiveInputGuard $taskSession ([DetachProbe])
Connect-InteractiveInputGuard $taskSession ([StackProbe])
$taskBinary=[IO.Path]::GetFullPath($Executable)
$taskRoot=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
function Wait-Stack([scriptblock]$Condition,[string]$Description){
    $taskDeadline=[DateTime]::UtcNow.AddSeconds(12)
    do{$taskSession.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 40}while([DateTime]::UtcNow -lt $taskDeadline)
    throw "Timed out: $Description"
}
function Assert-Stack {
    Wait-Stack { [StackProbe]::Above($taskCanvas,[DetachProbe]::FixtureWindow) -and [StackProbe]::Above($taskPalette,$taskCanvas) } 'canvas and palette recover above the foreign topmost window'
    Wait-Stack { [StackProbe]::Above([StackProbe]::Controller(),$taskPalette) } 'Stop controller stays above the capture'
}
function Close-TestEditor {
    if($taskApp -and -not $taskApp.HasExited){
        if($taskSession.IsActive){[StackProbe]::Close([DetachProbe]::Find($taskApp.Id,$false))}
        if(-not $taskApp.WaitForExit(3000)){$taskApp.Kill();$taskApp.WaitForExit();if($taskSession.IsActive){throw 'Test editor did not close normally'}}
    }
}
try {
    Invoke-InteractiveScenario $taskSession 'Порядок окон FastShot и плавающее видео' 'Отдельное окно FastShot имитирует PiP: поднимается поверх всех, меняет фокус и появляется после начала захвата. Проверяются замороженный снимок, рисование и указатель.' {
        $taskOutput=Join-Path $taskRoot ('artifacts\window-stack\'+[Guid]::NewGuid().ToString('N'))
        $taskOldConfig=$env:FASTSHOT_CONFIG_DIR;$taskApp=$null
        $env:FASTSHOT_CONFIG_DIR=Join-Path $taskOutput 'config'
        [void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
        [IO.File]::WriteAllText((Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json'),'{"autostart":false,"auto_update":false}',[Text.UTF8Encoding]::new($false))
        try {
            if(@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'"|Where-Object {$_.CommandLine -match '--capture|--demo|--detach'}).Count){throw [FastShot.Testing.TestEnvironmentException]::new('A user capture is open; it remains untouched',$null)}
            [DetachProbe]::StartFixture();[DetachProbe]::FinalFrame()
            [StackProbe]::Raise([DetachProbe]::FixtureWindow)
            $taskApp=Start-InteractiveProcess -Session $taskSession -FilePath $taskBinary -ArgumentList '--demo' -PassThru
            Wait-Stack { [DetachProbe]::Find($taskApp.Id,$true) -ne [IntPtr]::Zero } 'frozen editor palette'
            $taskCanvas=[DetachProbe]::Find($taskApp.Id,$false);$taskPalette=[DetachProbe]::Find($taskApp.Id,$true)
            Start-Sleep -Milliseconds 300
            [StackProbe]::Raise([DetachProbe]::FixtureWindow)
            if($Reproduce){
                Wait-Stack { [StackProbe]::Above([DetachProbe]::FixtureWindow,$taskCanvas) } 'original occlusion reproduced'
                [DetachProbe]::Screenshot((Join-Path $taskOutput 'reproduced.png'))
                Write-Output "Original topmost-window occlusion reproduced: $taskOutput"
                return
            }
            Assert-Stack
            [StackProbe]::Show([DetachProbe]::FixtureWindow,$false)
            [StackProbe]::Show([DetachProbe]::FixtureWindow,$true)
            [StackProbe]::Raise([DetachProbe]::FixtureWindow);Assert-Stack
            for($taskRepeat=0;$taskRepeat -lt 3;$taskRepeat++){
                $taskForeground=[StackProbe]::GetForegroundWindow()
                [StackProbe]::Raise([DetachProbe]::FixtureWindow);Assert-Stack
                if([StackProbe]::GetForegroundWindow() -ne $taskForeground){throw 'Order repair stole keyboard focus'}
            }
            [DetachProbe]::Screenshot((Join-Path $taskOutput 'frozen.png'))
            Close-TestEditor;$taskApp=$null
            $taskApp=Start-InteractiveProcess -Session $taskSession -FilePath $taskBinary -ArgumentList '--detach' -PassThru
            Wait-Stack { [DetachProbe]::Find($taskApp.Id,$true) -ne [IntPtr]::Zero } 'live palette'
            $taskCanvas=[DetachProbe]::Find($taskApp.Id,$false);$taskPalette=[DetachProbe]::Find($taskApp.Id,$true)
            Wait-Stack { ([DetachProbe]::GetWindowLongPtrW($taskCanvas,-20).ToInt64() -band 0x20) -ne 0 } 'pointer passes input through'
            [StackProbe]::Raise([DetachProbe]::FixtureWindow);Assert-Stack
            if(-not [DetachProbe]::ActivateFixture()){throw 'Cannot focus the test PiP window'}
            Assert-Stack
            if([StackProbe]::GetForegroundWindow() -ne [DetachProbe]::FixtureWindow){throw 'Pointer mode stole focus from the underlying window'}
            if([StackProbe]::Root([DetachProbe]::WindowAt(350,240)) -ne [DetachProbe]::FixtureWindow){throw 'Pointer mode blocks the underlying window'}
            [DetachProbe]::PaletteClick($taskPalette,61,15)
            Wait-Stack { ([DetachProbe]::GetWindowLongPtrW($taskCanvas,-20).ToInt64() -band 0x20) -eq 0 } 'pen receives input'
            [DetachProbe]::Drag(350,200,450,200)
            Wait-Stack { $taskPixel=[DetachProbe]::Pixel(400,200);$taskPixel.R -gt 220 -and $taskPixel.G -lt 90 -and $taskPixel.B -lt 110 } 'stroke is painted above the live fixture'
            [StackProbe]::Raise([DetachProbe]::FixtureWindow);Assert-Stack
            Wait-Stack { $taskPixel=[DetachProbe]::Pixel(400,200);$taskPixel.R -gt 220 -and $taskPixel.G -lt 90 -and $taskPixel.B -lt 110 } 'raised PiP cannot cover the stroke'
            [DetachProbe]::PaletteClick($taskPalette,15,15)
            Wait-Stack { ([DetachProbe]::GetWindowLongPtrW($taskCanvas,-20).ToInt64() -band 0x20) -ne 0 } 'pointer restored'
            [DetachProbe]::OtherFrame();[StackProbe]::Raise([DetachProbe]::FixtureWindow);Assert-Stack
            Wait-Stack { $taskPixel=[DetachProbe]::Pixel(350,240);$taskPixel.R -gt 180 -and $taskPixel.G -lt 110 } 'underlying content remains live'
            Wait-Stack { $taskPixel=[DetachProbe]::Pixel(400,200);$taskPixel.R -gt 220 -and $taskPixel.G -lt 90 -and $taskPixel.B -lt 110 } 'annotations stay above PiP in pointer mode'
            $taskBefore=$taskApp.TotalProcessorTime.TotalMilliseconds
            $taskIdle=[Diagnostics.Stopwatch]::StartNew()
            while($taskIdle.Elapsed.TotalSeconds -lt 8){$taskSession.RequireActive();Start-Sleep -Milliseconds 100}
            $taskApp.Refresh();$taskCpu=$taskApp.TotalProcessorTime.TotalMilliseconds-$taskBefore
            if($taskCpu -gt 500){throw "Window-order repair is busy while idle: $taskCpu ms CPU in 8 s"}
            [DetachProbe]::Screenshot((Join-Path $taskOutput 'live.png'))
            [IO.File]::WriteAllText((Join-Path $taskOutput 'result.json'),(@{executable=$taskBinary;sha256=(Get-FileHash $taskBinary).Hash;idle_cpu_ms=$taskCpu;frozen=$true;live=$true;pointer=$true;focus_preserved=$true;controller_visible=$true;interactive_report=$taskSession.ReportPath}|ConvertTo-Json),[Text.UTF8Encoding]::new($false))
            Write-Output "Frozen and live canvas stay above topmost windows; pointer, palette, focus and idle CPU: OK ($taskCpu ms / 8 s). Artifacts: $taskOutput"
        }finally{try{Close-TestEditor}finally{try{[DetachProbe]::StopFixture()}finally{$env:FASTSHOT_CONFIG_DIR=$taskOldConfig}}}
    }
}finally{$taskSession.Dispose();Save-InteractiveTestReport $taskSession}
