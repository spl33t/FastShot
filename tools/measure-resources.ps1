param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'),
    [ValidatePattern('^[a-zA-Z0-9_-]+$')][string]$Label = 'current',
    [ValidateSet('all','idle','editor')][string]$Mode = 'all',
    [ValidateRange(10,120)][int]$IdleSeconds = 20,
    [ValidateRange(3,30)][int]$EditorSeconds = 8,
    [ValidateRange(3,20)][int]$CaptureCycles = 5
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Diagnostics;
using System.Threading;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class ResourceProbe {
 public static Action InputGuard;
 public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;
 public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;
 public static Func<uint,uint> FilterMouseRelease;
 delegate bool Callback(IntPtr window,IntPtr parameter);
 [StructLayout(LayoutKind.Sequential)] public struct IoCounters { public ulong Reads,Writes,Other,ReadBytes,WriteBytes,OtherBytes; }
 public sealed class Snapshot {
  public double Seconds,CpuMs;public long WorkingSet,PrivateBytes;public int Handles,Threads,Gdi,User;public ulong Reads,Writes,ReadBytes,WriteBytes;
 }
 [DllImport("kernel32.dll",SetLastError=true)] static extern bool GetProcessIoCounters(IntPtr process,out IoCounters counters);
 [DllImport("user32.dll")] static extern uint GetGuiResources(IntPtr process,uint kind);
 [DllImport("user32.dll")] static extern bool EnumWindows(Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr window,StringBuilder text,int count);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window,StringBuilder text,int count);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
 [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
 [DllImport("user32.dll")] static extern void keybd_event(byte key,byte scan,uint flags,UIntPtr extra);
 [DllImport("user32.dll")] static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
 [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window,int attribute,out int value,int size);
 [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr window);
 [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr window,IntPtr dc);
 [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc,int x,int y);
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 public static IntPtr Find(int wanted,string kind) {IntPtr found=IntPtr.Zero;EnumWindows((w,p)=>{uint id;GetWindowThreadProcessId(w,out id);if(id==(uint)wanted){var text=new StringBuilder(256);GetClassNameW(w,text,256);bool match=text.ToString()==kind;if(kind=="FastShot"){GetWindowTextW(w,text,256);match=text.ToString()==kind&&IsWindowVisible(w);}if(match){found=w;return false;}}return true;},IntPtr.Zero);return found;}
 public static bool Presented(IntPtr window){int cloak;return window!=IntPtr.Zero&&IsWindowVisible(window)&&DwmGetWindowAttribute(window,14,out cloak,4)==0&&cloak==0;}
 public static void Post(IntPtr window,uint message,int value){using(var permit=InputPermit(false)){InputGuard();if(window==IntPtr.Zero||!PostMessageW(window,message,new IntPtr(value),IntPtr.Zero))throw new InvalidOperationException("Test window is unavailable");}}
 static void Key(byte key,bool down){using(var permit=InputPermit(!down)){if(down)InputGuard();if(down||AllowKeyRelease(key))keybd_event(key,0,down?0u:2u,new UIntPtr(0x46535431u));KeyStateChanged(key,down);}}
 public static void ReleaseButton(){using(var permit=InputPermit(true)){uint flags=FilterMouseRelease(4);if(flags!=0)mouse_event(flags,0,0,0,new UIntPtr(0x46535431u));MouseStateChanged(4);}}
 public static void Activate(IntPtr window){using(var permit=InputPermit(false)){InputGuard();try{Key(18,true);}finally{Key(18,false);}SetForegroundWindow(window);if(GetForegroundWindow()!=window)throw new InvalidOperationException("Cannot focus the test editor");}}
 static void Move(int x,int y){using(var permit=InputPermit(false)){InputGuard();int left=GetSystemMetrics(76),top=GetSystemMetrics(77),width=GetSystemMetrics(78),height=GetSystemMetrics(79);uint ax=(uint)Math.Max(0,Math.Min(65535,((2L*(x-left)+1)*65536)/(2L*width)));uint ay=(uint)Math.Max(0,Math.Min(65535,((2L*(y-top)+1)*65536)/(2L*height)));mouse_event(0xc001,ax,ay,0,new UIntPtr(0x46535431u));}}
 public static Snapshot Read(Process process,double seconds){process.Refresh();IoCounters io;if(!GetProcessIoCounters(process.Handle,out io))throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());return new Snapshot{Seconds=seconds,CpuMs=process.TotalProcessorTime.TotalMilliseconds,WorkingSet=process.WorkingSet64,PrivateBytes=process.PrivateMemorySize64,Handles=process.HandleCount,Threads=process.Threads.Count,Gdi=(int)GetGuiResources(process.Handle,0),User=(int)GetGuiResources(process.Handle,1),Reads=io.Reads,Writes=io.Writes,ReadBytes=io.ReadBytes,WriteBytes=io.WriteBytes};}
 public static Snapshot[] Sample(Process process,int milliseconds){var timer=Stopwatch.StartNew();var samples=new List<Snapshot>();do{InputGuard();if(process.HasExited)throw new InvalidOperationException("Measured process exited");samples.Add(Read(process,timer.Elapsed.TotalSeconds));Thread.Sleep(250);}while(timer.ElapsedMilliseconds<milliseconds);samples.Add(Read(process,timer.Elapsed.TotalSeconds));return samples.ToArray();}
 static void Press(byte key){try{Key(key,true);}finally{Key(key,false);}}
 public static Snapshot[] Draw(Process process,IntPtr window,int milliseconds){Activate(window);Press(27);Thread.Sleep(250);Press(80);Thread.Sleep(150);var samples=new List<Snapshot>();var timer=Stopwatch.StartNew();long nextSample=0;int step=0;try{using(var permit=InputPermit(false)){InputGuard();Move(600,180);mouse_event(2,0,0,0,new UIntPtr(0x46535431u));MouseStateChanged(2);}do{Move(600+step%200,180+(int)(35*Math.Sin(step*0.06)));step+=3;if(timer.ElapsedMilliseconds>=nextSample){samples.Add(Read(process,timer.Elapsed.TotalSeconds));nextSample=timer.ElapsedMilliseconds+250;}Thread.Sleep(16);}while(timer.ElapsedMilliseconds<milliseconds);}finally{ReleaseButton();}samples.Add(Read(process,timer.Elapsed.TotalSeconds));bool painted=false;var dc=GetDC(IntPtr.Zero);try{var deadline=Stopwatch.StartNew();do{InputGuard();uint pixel=GetPixel(dc,600,180);if((pixel&255)>220&&((pixel>>8)&255)<90&&((pixel>>16)&255)<110){painted=true;break;}Thread.Sleep(30);}while(deadline.ElapsedMilliseconds<2000);}finally{ReleaseDC(IntPtr.Zero,dc);}if(!painted)throw new InvalidOperationException("Pen stroke was not presented; resource measurements are invalid");return samples.ToArray();}
}
'@
[void][ResourceProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskBinary = [IO.Path]::GetFullPath($Executable)
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskHardware = [ordered]@{
    cpu = (Get-CimInstance Win32_Processor | Select-Object -ExpandProperty Name) -join '; '
    logical_processors = [Environment]::ProcessorCount
    ram_bytes = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
    gpu = @(Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name)
    screen = [ordered]@{width=[Windows.Forms.SystemInformation]::VirtualScreen.Width;height=[Windows.Forms.SystemInformation]::VirtualScreen.Height}
}
$taskSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskSession ([ResourceProbe])
function Wait-Resource([scriptblock]$Condition,[string]$Description,[int]$Seconds=20) {
    $taskDeadline=[DateTime]::UtcNow.AddSeconds($Seconds)
    do {$taskSession.RequireActive();if(& $Condition){return};Start-Sleep -Milliseconds 40}while([DateTime]::UtcNow -lt $taskDeadline)
    throw "Timed out: $Description"
}
function Summarize-Resources([object[]]$Samples) {
    $taskFirst=$Samples[0];$taskLast=$Samples[-1];$taskDuration=$taskLast.Seconds-$taskFirst.Seconds
    $taskCpu=$taskLast.CpuMs-$taskFirst.CpuMs
    [ordered]@{
        seconds=[Math]::Round($taskDuration,3);cpu_ms=[Math]::Round($taskCpu,3)
        cpu_one_core_percent=[Math]::Round($taskCpu/($taskDuration*10),4)
        cpu_machine_percent=[Math]::Round($taskCpu/($taskDuration*10*[Environment]::ProcessorCount),4)
        working_set_mib=[Math]::Round(($Samples.WorkingSet|Measure-Object -Average).Average/1MB,2)
        working_set_peak_mib=[Math]::Round(($Samples.WorkingSet|Measure-Object -Maximum).Maximum/1MB,2)
        private_mib=[Math]::Round(($Samples.PrivateBytes|Measure-Object -Average).Average/1MB,2)
        private_delta_mib=[Math]::Round(($taskLast.PrivateBytes-$taskFirst.PrivateBytes)/1MB,3)
        reads=$taskLast.Reads-$taskFirst.Reads;writes=$taskLast.Writes-$taskFirst.Writes
        read_bytes=$taskLast.ReadBytes-$taskFirst.ReadBytes;write_bytes=$taskLast.WriteBytes-$taskFirst.WriteBytes
        handles=$taskLast.Handles;threads=$taskLast.Threads;gdi=$taskLast.Gdi;user=$taskLast.User
        samples=$Samples
    }
}
function New-ResourceAttempt([string]$Scenario) {
    $taskSession.RequireActive()
    $taskDirectory=Join-Path $taskRoot ('artifacts\resources\'+$Label+'-'+$Scenario+'-'+[Guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory((Join-Path $taskDirectory 'config'))
    return $taskDirectory
}
function Write-ResourceConfig([bool]$Auto) {
    [IO.File]::WriteAllText((Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json'),(@{autostart=$false;auto_update=$Auto;notify_copy=$false;hotkeys=@{capture=@{key=119;control=$true;alt=$true;shift=$true};capture_screen=@{key=120;control=$true;alt=$true;shift=$true}}}|ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
}
function Save-Resources([object]$Results,[string]$Directory) {
    $taskJson=$Results|ConvertTo-Json -Depth 8
    [IO.File]::WriteAllText((Join-Path $Directory 'measurements.json'),$taskJson,[Text.UTF8Encoding]::new($false))
    Write-Output "Resource measurements: $Directory"
    foreach($taskEntry in $Results.phases.GetEnumerator()){$taskSummary=$taskEntry.Value;Write-Output ("{0}: CPU {1}% machine / {2} ms, RAM {3} MiB, private {4} MiB, I/O {5}/{6}" -f $taskEntry.Key,$taskSummary.cpu_machine_percent,$taskSummary.cpu_ms,$taskSummary.working_set_mib,$taskSummary.private_mib,$taskSummary.reads,$taskSummary.writes)}
}
function Stop-ResourceProcess([Diagnostics.Process]$Process,[string]$Class) {
    if($Process -and -not $Process.HasExited){
        if($taskSession.IsActive){$taskWindow=[ResourceProbe]::Find($Process.Id,$Class);if($taskWindow -ne [IntPtr]::Zero){[ResourceProbe]::Post($taskWindow,0x10,0)}}
        if(-not $Process.WaitForExit(2000)){$Process.Kill();$Process.WaitForExit()}
    }
}
try {
    if($Mode -ne 'editor') {
    Invoke-InteractiveScenario $taskSession 'Ресурсы: трей и настройки' 'Замер CPU, памяти, дескрипторов и I/O тестовой копии в покое. Настройки и автозапуск вашей программы не меняются.' {
        $taskAttempt=New-ResourceAttempt 'idle';$taskOldConfig=$env:FASTSHOT_CONFIG_DIR
        $env:FASTSHOT_CONFIG_DIR=Join-Path $taskAttempt 'config';$taskTray=$null;$taskSettings=$null
        $taskResults=[ordered]@{label=$Label;scenario='idle';executable=$taskBinary;sha256=(Get-FileHash -LiteralPath $taskBinary).Hash;hardware=$taskHardware;interactive_report=$taskSession.ReportPath;method='250 ms process-only sampling; CPU machine percent is normalized by logical processors; I/O counts include file/device/network I/O, not only disk. Working set is resident RAM; private bytes are committed private memory. Isolated config suppresses automatic network checks; an equivalent manual check runs before idle sampling. Power and GPU utilization are not measured.';phases=[ordered]@{}}
        try {
            Write-ResourceConfig $true
            $taskStart=[Diagnostics.Stopwatch]::StartNew()
            $taskTray=Start-InteractiveProcess -Session $taskSession -FilePath $taskBinary -PassThru
            Wait-Resource { [ResourceProbe]::Find($taskTray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'tray ready'
            $taskResults.tray_start_ms=$taskStart.Elapsed.TotalMilliseconds
            $taskTrayWindow=[ResourceProbe]::Find($taskTray.Id,'ScreenTextTrayHost')
            [ResourceProbe]::Post($taskTrayWindow,0x8006,1)
            Wait-Resource { $taskStatus=Get-Content -LiteralPath (Join-Path $env:FASTSHOT_CONFIG_DIR 'update-status.json') -Raw -Encoding UTF8|ConvertFrom-Json;return ($taskStatus.checked_at -or $taskStatus.phase -eq 'error') -and $taskStatus.phase -notin @('checking','downloading') } 'initial update check completes' 45
            $taskResults.update_status=Get-Content -LiteralPath (Join-Path $env:FASTSHOT_CONFIG_DIR 'update-status.json') -Raw -Encoding UTF8|ConvertFrom-Json
            [void][ResourceProbe]::Sample($taskTray,1500)
            $taskResults.phases.tray_auto_enabled=Summarize-Resources ([ResourceProbe]::Sample($taskTray,($IdleSeconds*1000)))
            Write-ResourceConfig $false;[ResourceProbe]::Post($taskTrayWindow,0x8003,0)
            [void][ResourceProbe]::Sample($taskTray,750)
            $taskResults.phases.tray_auto_disabled=Summarize-Resources ([ResourceProbe]::Sample($taskTray,($IdleSeconds*1000)))
            $taskSettings=Start-InteractiveProcess -Session $taskSession -FilePath $taskBinary -ArgumentList '--settings' -WindowStyle Normal -PassThru
            Wait-Resource { [ResourceProbe]::Presented([ResourceProbe]::Find($taskSettings.Id,'FastShotSettings')) } 'settings ready'
            [void][ResourceProbe]::Sample($taskSettings,1000)
            $taskResults.phases.settings=Summarize-Resources ([ResourceProbe]::Sample($taskSettings,($EditorSeconds*1000)))
            Save-Resources $taskResults $taskAttempt
        } finally {Stop-ResourceProcess $taskSettings 'FastShotSettings';Stop-ResourceProcess $taskTray 'ScreenTextTrayHost';$env:FASTSHOT_CONFIG_DIR=$taskOldConfig}
    }
    }
    if($Mode -ne 'idle') {
    Invoke-InteractiveScenario $taskSession 'Ресурсы: захват, рисование и освобождение памяти' 'Несколько захватов экрана и рисование на учебном снимке. Контроллер учитывает только ресурсы тестовых процессов.' {
        $taskAttempt=New-ResourceAttempt 'editor';$taskOldConfig=$env:FASTSHOT_CONFIG_DIR
        $env:FASTSHOT_CONFIG_DIR=Join-Path $taskAttempt 'config';$taskTray=$null;$taskEditor=$null
        $taskResults=[ordered]@{label=$Label;scenario='editor';executable=$taskBinary;sha256=(Get-FileHash -LiteralPath $taskBinary).Hash;hardware=$taskHardware;interactive_report=$taskSession.ReportPath;method='250 ms process-only sampling; launch to first uncloaked DWM window; drawing resets text focus with Escape, selects Pen and verifies a presented red stroke. CPU machine percent is normalized by logical processors. Power and GPU utilization are not measured.';phases=[ordered]@{};captures=@()}
        try {
            Write-ResourceConfig $false
            $taskTray=Start-InteractiveProcess -Session $taskSession -FilePath $taskBinary -PassThru
            Wait-Resource { [ResourceProbe]::Find($taskTray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'tray ready'
            [void][ResourceProbe]::Sample($taskTray,1000)
            $taskResults.tray_before=[ResourceProbe]::Read($taskTray,0)
            for($taskCycle=0;$taskCycle -lt $CaptureCycles;$taskCycle++) {
                $taskStart=[Diagnostics.Stopwatch]::StartNew()
                $taskEditor=Start-InteractiveProcess -Session $taskSession -FilePath $taskBinary -ArgumentList '--capture' -PassThru
                Wait-Resource { [ResourceProbe]::Presented([ResourceProbe]::Find($taskEditor.Id,'FastShot')) } 'capture first presentation'
                $taskFirstFrame=$taskStart.Elapsed.TotalMilliseconds
                [void][ResourceProbe]::Sample($taskEditor,1000)
                $taskResources=if($taskCycle -eq 0){Summarize-Resources ([ResourceProbe]::Sample($taskEditor,($EditorSeconds*1000)))}else{Summarize-Resources ([ResourceProbe]::Sample($taskEditor,1000))}
                $taskResults.captures+=@{cycle=$taskCycle+1;launch_to_present_ms=[Math]::Round($taskFirstFrame,2);resources=$taskResources}
                if($taskCycle -eq 0){$taskResults.phases.capture_idle=$taskResources}
                Stop-ResourceProcess $taskEditor 'FastShot';$taskEditor=$null
            }
            $taskEditor=Start-InteractiveProcess -Session $taskSession -FilePath $taskBinary -ArgumentList '--demo' -PassThru
            Wait-Resource { [ResourceProbe]::Presented([ResourceProbe]::Find($taskEditor.Id,'FastShot')) } 'demo ready'
            [void][ResourceProbe]::Sample($taskEditor,1250)
            $taskResults.phases.editor_idle=Summarize-Resources ([ResourceProbe]::Sample($taskEditor,($EditorSeconds*1000)))
            $taskResults.phases.drawing=Summarize-Resources ([ResourceProbe]::Draw($taskEditor,[ResourceProbe]::Find($taskEditor.Id,'FastShot'),($EditorSeconds*1000)))
            $taskResults.phases.after_drawing_idle=Summarize-Resources ([ResourceProbe]::Sample($taskEditor,($EditorSeconds*1000)))
            Stop-ResourceProcess $taskEditor 'FastShot';$taskEditor=$null
            [void][ResourceProbe]::Sample($taskTray,1000)
            $taskResults.tray_after=[ResourceProbe]::Read($taskTray,0)
            Save-Resources $taskResults $taskAttempt
        } finally {[ResourceProbe]::ReleaseButton();Stop-ResourceProcess $taskEditor 'FastShot';Stop-ResourceProcess $taskTray 'ScreenTextTrayHost';$env:FASTSHOT_CONFIG_DIR=$taskOldConfig}
    }
    }
} finally {$taskSession.Dispose();Save-InteractiveTestReport $taskSession}
