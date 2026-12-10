param([string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'), [switch]$UseKeyboard)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class TrayProbe {
 public delegate bool Callback(IntPtr window, IntPtr parameter);
 [DllImport("user32.dll")] public static extern bool EnumWindows(Callback callback, IntPtr parameter);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr window, StringBuilder text, int length);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr window, StringBuilder text, int length);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr window,int index);
 [DllImport("user32.dll")] public static extern void keybd_event(byte key,byte scan,uint flags,UIntPtr extra);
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
$trayProcess = $null
$trayWindow = [IntPtr]::Zero
$captureProcess = $null
try {
    $trayProcess = Start-Process -FilePath ([IO.Path]::GetFullPath($Executable)) -WindowStyle Hidden -PassThru
    for ($probeAttempt=0; $probeAttempt -lt 100; $probeAttempt++) {
        $trayWindow = [TrayProbe]::Find($trayProcess.Id,'ScreenTextTrayHost',$true)
        if ($trayWindow -ne [IntPtr]::Zero) { break }
        if ($trayProcess.HasExited) { throw 'Test instance exited; another tray instance may already be running.' }
        Start-Sleep -Milliseconds 50
    }
    if ($trayWindow -eq [IntPtr]::Zero) { throw 'Tray host was not created' }
    if ([TrayProbe]::VisibleCount($trayProcess.Id) -ne 0) { throw 'Tray startup opened a visible window' }
    Write-Output 'Tray-only startup: OK'
    $duplicateProcess = Start-Process -FilePath ([IO.Path]::GetFullPath($Executable)) -WindowStyle Hidden -PassThru
    if (-not $duplicateProcess.WaitForExit(3000) -or $duplicateProcess.ExitCode -ne 0) { throw 'Duplicate-instance check failed' }
    if ([TrayProbe]::VisibleCount($trayProcess.Id) -ne 0) { throw 'Duplicate launch opened a window' }
    Write-Output 'Single instance without a startup window: OK'
    for ($captureNumber=1; $captureNumber -le 2; $captureNumber++) {
        # Exercise the same native message handler as the registered Ctrl+F12.
        if ($UseKeyboard -and $captureNumber -eq 1) {
            [TrayProbe]::keybd_event(0x11,0,0,[UIntPtr]::Zero)
            [TrayProbe]::keybd_event(0x7b,0,0,[UIntPtr]::Zero)
            [TrayProbe]::keybd_event(0x7b,0,2,[UIntPtr]::Zero)
            [TrayProbe]::keybd_event(0x11,0,2,[UIntPtr]::Zero)
        } else { [void][TrayProbe]::PostMessageW($trayWindow,0x312,[IntPtr]1,[IntPtr]0) }
        $captureWindow = [IntPtr]::Zero
        for ($probeAttempt=0; $probeAttempt -lt 150; $probeAttempt++) {
            $child = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($trayProcess.Id)" | Select-Object -First 1
            if ($child) {
                $captureProcess = Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
                if ($captureProcess) { $captureWindow = [TrayProbe]::Find($captureProcess.Id,'FastShot Overlay',$false) }
            }
            if ($captureWindow -ne [IntPtr]::Zero -and [TrayProbe]::IsWindowVisible($captureWindow)) { break }
            Start-Sleep -Milliseconds 50
        }
        if ($captureWindow -eq [IntPtr]::Zero) { throw 'Capture overlay did not appear' }
        if ($UseKeyboard -and $captureNumber -eq 1) { Write-Output 'Actual Ctrl+F12 keyboard shortcut: OK' }
        for ($probeAttempt=0; $probeAttempt -lt 50; $probeAttempt++) {
            $style = [TrayProbe]::GetWindowLongPtrW($captureWindow,-16).ToInt64()
            $extended = [TrayProbe]::GetWindowLongPtrW($captureWindow,-20).ToInt64()
            if (($style -band 0x00c00000) -eq 0 -and ($extended -band 0x80) -ne 0) { break }
            Start-Sleep -Milliseconds 20
        }
        if (($style -band 0x00c00000) -ne 0 -or ($extended -band 0x80) -eq 0) { throw 'Overlay has a title bar or ordinary taskbar presence' }
        if ($UseKeyboard -and $captureNumber -eq 1) {
            if ([TrayProbe]::GetForegroundWindow() -ne $captureWindow) { throw 'Capture did not receive keyboard focus before the first click' }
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
    [void][TrayProbe]::PostMessageW($trayWindow,0x10,[IntPtr]0,[IntPtr]0)
    if (-not $trayProcess.WaitForExit(5000) -or $trayProcess.ExitCode -ne 0) { throw 'Tray did not exit cleanly' }
    Write-Output 'Tray exit and cleanup: OK'
}
finally {
    if ($trayWindow -ne [IntPtr]::Zero) { [void][TrayProbe]::PostMessageW($trayWindow,0x10,[IntPtr]0,[IntPtr]0) }
    if ($trayProcess -and -not $trayProcess.HasExited) { if (-not $trayProcess.WaitForExit(1500)) { $trayProcess.Kill() } }
    if ($captureProcess -and -not $captureProcess.HasExited) { $captureProcess.Kill() }
}
