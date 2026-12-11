param([string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'), [switch]$UseKeyboard, [int]$ExistingTrayProcessId = 0)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class TrayProbe {
 public static Action InputGuard;
 public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;
 public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;
 public static Func<uint,uint> FilterMouseRelease;
 private static void CheckInput(){if(InputGuard==null)throw new InvalidOperationException("Interactive input guard is not connected");InputGuard();}

 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left,Top,Right,Bottom; }
 [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X,Y; }
 public delegate bool Callback(IntPtr window, IntPtr parameter);
 [DllImport("user32.dll")] public static extern bool EnumWindows(Callback callback, IntPtr parameter);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr window, StringBuilder text, int length);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr window, StringBuilder text, int length);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr window,int index);
 [DllImport("user32.dll",EntryPoint="keybd_event")] private static extern void Nativekeybd_event(byte key,byte scan,uint flags,UIntPtr extra); public static void keybd_event(byte key,byte scan,uint flags,UIntPtr extra){using(var permit=InputPermit((flags&2)!=0)){bool pressed=(flags&2)==0;if(pressed)CheckInput();if(pressed||AllowKeyRelease(key))Nativekeybd_event(key,scan,flags,new UIntPtr(0x46535431u));KeyStateChanged(key,pressed);}}
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window,out RECT rect);
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window,out RECT rect);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window,ref POINT point);
 [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr window,uint command);
 [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window,int attribute,out int value,int size);
 public static bool Presented(IntPtr window){int cloak;return IsWindowVisible(window)&&DwmGetWindowAttribute(window,14,out cloak,4)==0&&cloak==0;}
 public static bool Borderless(IntPtr window){RECT outer,client;POINT origin=new POINT();GetWindowRect(window,out outer);GetClientRect(window,out client);ClientToScreen(window,ref origin);return Math.Abs(origin.X-outer.Left)<=1&&Math.Abs(origin.Y-outer.Top)<=1&&Math.Abs(client.Right-(outer.Right-outer.Left))<=1&&Math.Abs(client.Bottom-(outer.Bottom-outer.Top))<=1;}
 public static IntPtr Find(uint wanted,string value,bool byClass) {
   IntPtr found=IntPtr.Zero;
   EnumWindows((window,parameter)=>{uint process;GetWindowThreadProcessId(window,out process);if(process==wanted){var text=new StringBuilder(256);if(byClass)GetClassNameW(window,text,256);else GetWindowTextW(window,text,256);if(text.ToString()==value){found=window;return false;}}return true;},IntPtr.Zero);
   return found;
 }
 public static int VisibleCount(uint wanted) {
   int count=0;EnumWindows((window,parameter)=>{uint process;GetWindowThreadProcessId(window,out process);if(process==wanted&&IsWindowVisible(window))count++;return true;},IntPtr.Zero);return count;
 }
}
'@
[void][TrayProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$ownsTray = $ExistingTrayProcessId -eq 0
$trayProcess = $null
$trayWindow = [IntPtr]::Zero
$captureProcess = $null
$taskInteractiveSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskInteractiveSession ([TrayProbe])
try {
Invoke-InteractiveScenario $taskInteractiveSession 'Трей: запуск и два последовательных захвата' 'Тест проверит единственный экземпляр, два захвата экрана и возврат в трей.' {
    $trayOldConfig=$env:FASTSHOT_CONFIG_DIR
    if ($ownsTray) {
        $env:FASTSHOT_CONFIG_DIR=Join-Path $PSScriptRoot ('..\artifacts\tray-verification\'+[Guid]::NewGuid().ToString('N'))
        [void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
        [IO.File]::WriteAllText((Join-Path $env:FASTSHOT_CONFIG_DIR 'settings.json'),'{"hotkeys":{"capture":{"key":119,"control":true,"alt":true,"shift":false}}}')
    }
    $trayProcess=$null; $captureProcess=$null; $trayWindow=[IntPtr]::Zero
    try {
    if ($ownsTray) {
        $trayProcess = Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -WindowStyle Hidden -PassThru
    } else {
        $trayProcess = Get-Process -Id $ExistingTrayProcessId
        if (Get-CimInstance Win32_Process -Filter "ParentProcessId = $ExistingTrayProcessId" | Where-Object { $_.Name -ieq 'FastShot.exe' }) { throw 'Do not interrupt an existing capture' }
    }
    for ($probeAttempt=0; $probeAttempt -lt 100; $probeAttempt++) {
        $taskInteractiveSession.RequireActive()
        $trayWindow = [TrayProbe]::Find($trayProcess.Id,'ScreenTextTrayHost',$true)
        if ($trayWindow -ne [IntPtr]::Zero) { break }
        if ($trayProcess.HasExited) { throw 'Test instance exited; another tray instance may already be running.' }
        Start-Sleep -Milliseconds 50
    }
    if ($trayWindow -eq [IntPtr]::Zero) { throw 'Tray host was not created' }
    if ([TrayProbe]::VisibleCount($trayProcess.Id) -ne 0) { throw 'Tray startup opened a visible window' }
    Write-Output 'Tray-only startup: OK'
    $duplicateProcess = Start-InteractiveProcess -Session $taskInteractiveSession -FilePath ([IO.Path]::GetFullPath($Executable)) -WindowStyle Hidden -PassThru
    if (-not $duplicateProcess.WaitForExit(3000) -or $duplicateProcess.ExitCode -ne 0) { throw 'Duplicate-instance check failed' }
    if ([TrayProbe]::VisibleCount($trayProcess.Id) -ne 0) { throw 'Duplicate launch opened a window' }
    Write-Output 'Single instance without a startup window: OK'
    for ($captureNumber=1; $captureNumber -le 2; $captureNumber++) {
        # Exercise the same native message handler as the registered Ctrl+F12.
        if ($UseKeyboard -and $captureNumber -eq 1) {
            [TrayProbe]::keybd_event(0x11,0,0,[UIntPtr]::Zero)
            if ($ownsTray) { [TrayProbe]::keybd_event(0x12,0,0,[UIntPtr]::Zero) }
            Start-Sleep -Milliseconds 50
            $trayCaptureKey=if($ownsTray){119}else{123}
            [TrayProbe]::keybd_event($trayCaptureKey,0,0,[UIntPtr]::Zero)
            [TrayProbe]::keybd_event($trayCaptureKey,0,2,[UIntPtr]::Zero)
            Start-Sleep -Milliseconds 50
            if ($ownsTray) { [TrayProbe]::keybd_event(0x12,0,2,[UIntPtr]::Zero) }
            [TrayProbe]::keybd_event(0x11,0,2,[UIntPtr]::Zero)
        } else { [void][TrayProbe]::PostMessageW($trayWindow,0x312,[IntPtr]1,[IntPtr]0) }
        $captureWindow = [IntPtr]::Zero
        for ($probeAttempt=0; $probeAttempt -lt 150; $probeAttempt++) {
            $taskInteractiveSession.RequireActive()
            $child = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($trayProcess.Id)" | Select-Object -First 1
            if ($child) {
                $captureProcess = Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
                if ($captureProcess) { $taskInteractiveSession.RegisterProcess($captureProcess); $captureWindow = [TrayProbe]::Find($captureProcess.Id,'FastShot',$false) }
            }
            if ($captureWindow -ne [IntPtr]::Zero -and [TrayProbe]::Presented($captureWindow)) { break }
            Start-Sleep -Milliseconds 50
        }
        if ($captureWindow -eq [IntPtr]::Zero) { throw 'Capture overlay did not appear' }
        if ($UseKeyboard -and $captureNumber -eq 1) { Write-Output 'Actual configured capture shortcut (Ctrl+Alt+F8 in isolated test configuration): OK' }
        $owner = [TrayProbe]::GetWindow($captureWindow,4)
        if (-not [TrayProbe]::Borderless($captureWindow) -or $owner -eq [IntPtr]::Zero -or [TrayProbe]::IsWindowVisible($owner)) { throw 'Overlay has visible decorations or no hidden shell owner' }
        $retainedCaptureHandle = $captureProcess.Handle
        if ($UseKeyboard -and $captureNumber -eq 1) {
            # Windows may retain focus in system UI. Escape is deliberately
            # routed by the capture input controller rather than window focus.
            Write-Output "Capture foreground before first click: $([TrayProbe]::GetForegroundWindow() -eq $captureWindow)"
            [TrayProbe]::keybd_event(0x1b,0,0,[UIntPtr]::Zero)
            [TrayProbe]::keybd_event(0x1b,0,2,[UIntPtr]::Zero)
        } else {
            [void][TrayProbe]::PostMessageW($captureWindow,0x10,[IntPtr]0,[IntPtr]0)
        }
        if (-not $captureProcess.WaitForExit(5000)) { throw 'Capture did not close' }
        if ($trayProcess.HasExited) { throw 'Closing capture also closed the tray' }
        if ($UseKeyboard -and $captureNumber -eq 1) { Write-Output 'Escape before selecting a region, without clicking first: OK' }
        Write-Output "Capture $captureNumber closes back to tray: OK"
    }
    if ($ownsTray) {
        [void][TrayProbe]::PostMessageW($trayWindow,0x10,[IntPtr]0,[IntPtr]0)
        if (-not $trayProcess.WaitForExit(5000) -or $trayProcess.ExitCode -ne 0) { throw 'Tray did not exit cleanly' }
        Write-Output 'Tray exit and cleanup: OK'
    } else { Write-Output 'Existing tray remains running: OK' }
    }
    finally {
    if ($ownsTray -and $trayWindow -ne [IntPtr]::Zero) { [void][TrayProbe]::PostMessageW($trayWindow,0x10,[IntPtr]0,[IntPtr]0) }
    if ($ownsTray -and $trayProcess -and -not $trayProcess.HasExited) { if (-not $trayProcess.WaitForExit(1500)) { $trayProcess.Kill() } }
    if ($captureProcess -and -not $captureProcess.HasExited) { $captureProcess.Kill() }
    $env:FASTSHOT_CONFIG_DIR=$trayOldConfig
    }
}
}
finally { $taskInteractiveSession.Dispose(); Save-InteractiveTestReport $taskInteractiveSession }
