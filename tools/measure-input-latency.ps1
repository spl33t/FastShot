param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'),
    [string]$OutputPath,
    [int]$Samples = 16
)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Threading;
using System.Diagnostics;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class LatencyProbe {
 public static Action InputGuard;
 public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;
 public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;
 public static Func<uint,uint> FilterMouseRelease;
 private static void CheckInput(){if(InputGuard==null)throw new InvalidOperationException("Interactive input guard is not connected");InputGuard();}

 public delegate bool Callback(IntPtr window,IntPtr parameter);
 [StructLayout(LayoutKind.Sequential)] public struct POINT {public int X,Y;}
 [DllImport("user32.dll")] public static extern bool EnumWindows(Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr window,StringBuilder text,int count);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll",EntryPoint="SetForegroundWindow")] private static extern bool NativeSetForegroundWindow(IntPtr window); public static bool SetForegroundWindow(IntPtr window){CheckInput();return NativeSetForegroundWindow(window);}
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT point);
 [DllImport("user32.dll",EntryPoint="SetCursorPos")] private static extern bool NativeSetCursorPos(int x,int y); public static bool SetCursorPos(int x,int y){using(var permit=InputPermit(false)){CheckInput();return NativeSetCursorPos(x,y);}}
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr window);
 [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr window,IntPtr dc);
 [DllImport("gdi32.dll")] public static extern uint GetPixel(IntPtr dc,int x,int y);
 [DllImport("user32.dll",EntryPoint="keybd_event")] private static extern void Nativekeybd_event(byte key,byte scan,uint flags,UIntPtr extra); public static void keybd_event(byte key,byte scan,uint flags,UIntPtr extra){using(var permit=InputPermit((flags&2)!=0)){bool pressed=(flags&2)==0;if(pressed)CheckInput();if(pressed||AllowKeyRelease(key))Nativekeybd_event(key,scan,flags,new UIntPtr(0x46535431u));KeyStateChanged(key,pressed);}}
 [DllImport("user32.dll",EntryPoint="mouse_event")] private static extern void Nativemouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra); public static void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra){using(var permit=InputPermit((flags&~0x154u)==0 && flags!=0)){uint actual=flags;if((actual&~0x154u)!=0||actual==0)CheckInput();else actual=FilterMouseRelease(actual);if(actual!=0)Nativemouse_event(actual,x,y,data,new UIntPtr(0x46535431u));MouseStateChanged(flags);}}
 public static IntPtr Find(uint wanted){IntPtr result=IntPtr.Zero;EnumWindows((w,p)=>{uint id;GetWindowThreadProcessId(w,out id);if(id==wanted&&IsWindowVisible(w)){var text=new StringBuilder(128);GetWindowTextW(w,text,128);if(text.ToString()=="FastShot"){result=w;return false;}}return true;},IntPtr.Zero);return result;}
 public static void Key(byte key){keybd_event(key,0,0,UIntPtr.Zero);keybd_event(key,0,2,UIntPtr.Zero);}
 public static bool Activate(IntPtr window){Key(18);return SetForegroundWindow(window);}
 public static void Button(bool down){mouse_event(down?2u:4u,0,0,0,UIntPtr.Zero);}
 static bool Matches(uint color,int mode,bool on){int r=(int)(color&255),g=(int)((color>>8)&255),b=(int)((color>>16)&255);if(mode==0)return on?(r==220&&g==225&&b==232):(r==242&&g==244&&b==247);if(mode==1)return on?r<140:r>200;if(mode==3)return r==208&&g==219&&b==238;return r>220&&g<70&&b<90;}
 static double MoveAndMeasure(IntPtr dc,int x,int y,int px,int py,int mode,bool on){var timer=Stopwatch.StartNew();SetCursorPos(x,y);long next=5;int wave=0;while(timer.ElapsedMilliseconds<1500){if(Matches(GetPixel(dc,px,py),mode,on))return timer.Elapsed.TotalMilliseconds;if(timer.ElapsedMilliseconds>=next){SetCursorPos(x,y+(wave++%2));next=timer.ElapsedMilliseconds+5;}Thread.Sleep(1);}return double.NaN;}
 [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
 [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr window,ref POINT point);
 public static IntPtr Palette;
 static POINT ToolPoint(int x,int y){var p=new POINT{X=(int)Math.Round(x*GetDpiForWindow(Palette)/96.0),Y=(int)Math.Round(y*GetDpiForWindow(Palette)/96.0)};ClientToScreen(Palette,ref p);return p;}
 public static void FindPalette(uint wanted){Palette=IntPtr.Zero;ClickTrace.Clear();EnumWindows((w,p)=>{uint id;GetWindowThreadProcessId(w,out id);if(id==wanted&&IsWindowVisible(w)){var t=new StringBuilder(128);GetWindowTextW(w,t,128);if(t.ToString().StartsWith("FastShot")&&t.ToString()!="FastShot"){Palette=w;return false;}}return true;},IntPtr.Zero);if(Palette==IntPtr.Zero)throw new Exception("Palette not found");}
 public static double[] Hover(int samples){var values=new List<double>();var p=ToolPoint(63,15);IntPtr dc=GetDC(IntPtr.Zero);try{for(int i=0;i<samples+2;i++){SetCursorPos(800,180);Thread.Sleep(90);if(!Matches(GetPixel(dc,p.X,p.Y),0,false))throw new Exception("Toolbar baseline pixel is not the expected synthetic background");double elapsed=MoveAndMeasure(dc,p.X,p.Y,p.X,p.Y,0,true);if(i>=2)values.Add(elapsed);Thread.Sleep(70);}}finally{ReleaseDC(IntPtr.Zero,dc);}return values.ToArray();}
 [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT point);
 public static readonly List<string> ClickTrace=new List<string>();
 public static double[] ToolClick(int samples){var values=new List<double>();IntPtr dc=GetDC(IntPtr.Zero);try{for(int i=0;i<samples+2;i++){var move=ToolPoint(15,15);SetCursorPos(move.X,move.Y);Thread.Sleep(60);Button(true);Thread.Sleep(40);Button(false);SetCursorPos(800,180);var baseline=Stopwatch.StartNew();while(true){InputGuard();move=ToolPoint(23,23);if(Matches(GetPixel(dc,move.X,move.Y),3,true))break;if(baseline.ElapsedMilliseconds>1500)throw new Exception("Move tool baseline did not become selected");Thread.Sleep(1);}var p=ToolPoint(39,15);if(!Matches(GetPixel(dc,p.X,p.Y),0,false))throw new Exception("Pen tool was not reset");SetCursorPos(p.X,p.Y);Thread.Sleep(70);Button(true);Thread.Sleep(50);var timer=Stopwatch.StartNew();Button(false);double elapsed=double.NaN;while(timer.ElapsedMilliseconds<1500){var current=ToolPoint(39,15);if(Matches(GetPixel(dc,current.X,current.Y),3,true)){elapsed=timer.Elapsed.TotalMilliseconds;break;}InputGuard();Thread.Sleep(1);}var end=ToolPoint(39,15);ClickTrace.Add("sample="+i+" before="+p.X+","+p.Y+" after="+end.X+","+end.Y+" palette="+Palette+" hit="+WindowFromPoint(end)+" foreground="+GetForegroundWindow()+" color="+GetPixel(dc,end.X,end.Y).ToString("X6")+" duration="+elapsed);if(i>=2)values.Add(elapsed);Thread.Sleep(70);}}finally{ReleaseDC(IntPtr.Zero,dc);}return values.ToArray();}
 public static double[] Resize(int samples){var values=new List<double>();Key(86);SetCursorPos(900,535);Thread.Sleep(180);Button(true);Thread.Sleep(80);IntPtr dc=GetDC(IntPtr.Zero);try{for(int i=0;i<samples+2;i++){bool small=i%2==0;double elapsed=MoveAndMeasure(dc,small?850:900,small?500:535,300,510,1,small);if(i>=2)values.Add(elapsed);Thread.Sleep(70);}}finally{Button(false);ReleaseDC(IntPtr.Zero,dc);}Thread.Sleep(150);return values.ToArray();}
 public static double[] Stroke(int samples){var values=new List<double>();Key(80);SetCursorPos(600,180);Thread.Sleep(160);Button(true);SetCursorPos(610,180);Thread.Sleep(150);IntPtr dc=GetDC(IntPtr.Zero);try{for(int i=0;i<samples+2;i++){int x=620+i*12;double elapsed=MoveAndMeasure(dc,x,180,x,180,2,true);if(i>=2)values.Add(elapsed);Thread.Sleep(70);}}finally{Button(false);ReleaseDC(IntPtr.Zero,dc);}return values.ToArray();}
}
'@
[void][LatencyProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
if($Samples -lt 4 -or $Samples -gt 16){throw 'Samples must be between 4 and 16'}
if(@(Get-CimInstance Win32_Process -Filter "Name = 'FastShot.exe'" | Where-Object {$_.CommandLine -match '--capture|--demo|--detach'}).Count){throw 'Leave the existing capture untouched; close it before benchmarking'}
$taskRoot=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskOutput=Join-Path $taskRoot ('artifacts\latency\'+[Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path (Join-Path $taskOutput 'config') -Force)
if(-not $OutputPath){$OutputPath=Join-Path $taskOutput 'measurements.json'}
$taskOldConfig=$env:FASTSHOT_CONFIG_DIR
$taskProcess=$null
function Summarize([double[]]$Values){
    $taskValid=@($Values|Where-Object{-not [double]::IsNaN($_)}|Sort-Object)
    if(-not $taskValid.Count){return @{samples=$Values.Count;timeouts=$Values.Count}}
    @{samples=$Values.Count;timeouts=$Values.Count-$taskValid.Count;median_ms=[Math]::Round($taskValid[[int][Math]::Floor($taskValid.Count/2)],2);p95_ms=[Math]::Round($taskValid[[Math]::Min($taskValid.Count-1,[int][Math]::Floor($taskValid.Count*0.95))],2);raw_ms=@($Values|ForEach-Object{if([double]::IsNaN($_)){$null}else{[Math]::Round($_,2)}})}
}
$taskInteractiveSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskInteractiveSession ([LatencyProbe])
$taskAttemptRoot=$taskOutput
try {
Invoke-InteractiveScenario $taskInteractiveSession 'Замер отклика интерфейса' 'Тест будет двигать мышь, нажимать инструменты, изменять рамку и рисовать на учебном снимке.' {
    $taskOutput=Join-Path $taskAttemptRoot ([Guid]::NewGuid().ToString("N"))
    [void][IO.Directory]::CreateDirectory($taskOutput)
    [void][IO.Directory]::CreateDirectory((Join-Path $taskOutput "config"))
    try {
    $taskOriginalWindow=[LatencyProbe]::GetForegroundWindow()
    $taskOriginalPointer=New-Object LatencyProbe+POINT
    [void][LatencyProbe]::GetCursorPos([ref]$taskOriginalPointer)
    $env:FASTSHOT_CONFIG_DIR=Join-Path $taskOutput 'config'
    $taskProcess=Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -ArgumentList '--demo' -WorkingDirectory $taskRoot -WindowStyle Hidden -PassThru
    $taskWindow=[IntPtr]::Zero
    for($taskAttempt=0;$taskAttempt -lt 100;$taskAttempt++){$taskInteractiveSession.RequireActive();$taskWindow=[LatencyProbe]::Find($taskProcess.Id);if($taskWindow -ne [IntPtr]::Zero){break};if($taskProcess.HasExited){throw 'Demo exited'};Start-Sleep -Milliseconds 50}
    if($taskWindow -eq [IntPtr]::Zero){throw 'Synthetic window did not open'}
    Start-Sleep -Milliseconds 500
    if(-not [LatencyProbe]::Activate($taskWindow)){throw 'Cannot activate the synthetic window'}
    [LatencyProbe]::Key(27)
    Start-Sleep -Milliseconds 250
    [LatencyProbe]::FindPalette($taskProcess.Id)
    $taskResults=[ordered]@{interactive_report=$taskInteractiveSession.ReportPath;executable=[IO.Path]::GetFullPath($Executable);sha256=(Get-FileHash -LiteralPath $Executable).Hash;method='Injected input to changed desktop pixel; includes DWM/GDI; synthetic 1040x620 demo. Tool click: Move-button setup with selected-state assertion; Pen button-up to selected pixel after a 50 ms press; tracks current palette position; motion probes repeat motion at 200 Hz';hover=(Summarize ([LatencyProbe]::Hover($Samples)));tool_click=(Summarize ([LatencyProbe]::ToolClick($Samples)));resize=(Summarize ([LatencyProbe]::Resize($Samples)));stroke=(Summarize ([LatencyProbe]::Stroke($Samples)))}
    $taskResults.click_trace=@([LatencyProbe]::ClickTrace)
    $taskJson=$taskResults|ConvertTo-Json -Depth 5
    [IO.File]::WriteAllText([IO.Path]::GetFullPath($OutputPath),$taskJson,[Text.UTF8Encoding]::new($false))
    Write-Output $taskJson
    if($taskProcess -and -not $taskProcess.HasExited){$taskWindow=[LatencyProbe]::Find($taskProcess.Id);if($taskWindow -ne [IntPtr]::Zero){[void][LatencyProbe]::PostMessageW($taskWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)};if(-not $taskProcess.WaitForExit(3000)){$taskProcess.Kill();$taskProcess.WaitForExit()}}
    [void][LatencyProbe]::SetCursorPos($taskOriginalPointer.X,$taskOriginalPointer.Y)
    [void][LatencyProbe]::SetForegroundWindow($taskOriginalWindow)
    }
    finally {
    if ($taskInteractiveSession.IsActive) { [LatencyProbe]::Button($false) }
    if($taskProcess -and -not $taskProcess.HasExited){$taskWindow=[LatencyProbe]::Find($taskProcess.Id);if($taskWindow -ne [IntPtr]::Zero){[void][LatencyProbe]::PostMessageW($taskWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)};if(-not $taskProcess.WaitForExit(3000)){$taskProcess.Kill();$taskProcess.WaitForExit()}}
    $env:FASTSHOT_CONFIG_DIR=$taskOldConfig
    }
}
}
finally { $taskInteractiveSession.Dispose(); Save-InteractiveTestReport $taskInteractiveSession }
