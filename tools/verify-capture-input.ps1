param([string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'), [switch]$DefinitionsOnly)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class CaptureInputProbe {
 public static Action InputGuard;
 public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;
 public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;
 public static Func<uint,uint> FilterMouseRelease;
 private static void CheckInput(){if(InputGuard==null)throw new InvalidOperationException("Interactive input guard is not connected");InputGuard();}

 public delegate bool Callback(IntPtr window,IntPtr parameter);
 [DllImport("user32.dll")] public static extern bool EnumWindows(Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr window,StringBuilder text,int length);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr window,StringBuilder text,int length);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll",EntryPoint="SetForegroundWindow")] private static extern bool NativeSetForegroundWindow(IntPtr window); public static bool SetForegroundWindow(IntPtr window){CheckInput();return NativeSetForegroundWindow(window);}
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
 [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window,int attribute,out int value,int size);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll",EntryPoint="keybd_event")] private static extern void Nativekeybd_event(byte key,byte scan,uint flags,UIntPtr extra); public static void keybd_event(byte key,byte scan,uint flags,UIntPtr extra){using(var permit=InputPermit((flags&2)!=0)){bool pressed=(flags&2)==0;if(pressed)CheckInput();if(pressed||AllowKeyRelease(key))Nativekeybd_event(key,scan,flags,new UIntPtr(0x46535431u));KeyStateChanged(key,pressed);}}
 [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr window,int id,uint modifiers,uint key);
 [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr window,int id);
 public static void Key(byte key,bool down){keybd_event(key,0,down?0u:2u,UIntPtr.Zero);}
 public static bool EscapeAvailable(){bool ok=RegisterHotKey(IntPtr.Zero,29001,0x4000,0x1b);if(ok)UnregisterHotKey(IntPtr.Zero,29001);return ok;}
 public static uint Owner(IntPtr window){uint process;GetWindowThreadProcessId(window,out process);return process;}
 public static string Class(IntPtr window){var text=new StringBuilder(256);GetClassNameW(window,text,256);return text.ToString();}
 public static bool Presented(IntPtr window){int cloak;return IsWindowVisible(window)&&DwmGetWindowAttribute(window,14,out cloak,4)==0&&cloak==0;}
 public static IntPtr Find(uint wanted){IntPtr found=IntPtr.Zero;EnumWindows((window,p)=>{if(Owner(window)==wanted){var text=new StringBuilder(256);GetWindowTextW(window,text,256);if(text.ToString()=="FastShot"){found=window;return false;}}return true;},IntPtr.Zero);return found;}
}
'@
$captureInputExecutable = [IO.Path]::GetFullPath($Executable)
$script:captureInputProcess = $null
$script:captureInputWindow = [IntPtr]::Zero
$captureInputForeign = $null

function Send-CaptureInputKey([byte]$Key) {
    [CaptureInputProbe]::Key($Key,$true)
    [CaptureInputProbe]::Key($Key,$false)
}
function Wait-CaptureInput([scriptblock]$Condition,[string]$Failure) {
    for ($captureInputAttempt=0; $captureInputAttempt -lt 100; $captureInputAttempt++) {
        $taskInteractiveSession.RequireActive()
        [Windows.Forms.Application]::DoEvents()
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 50
    }
    throw $Failure
}
function Start-CaptureInput([string]$Argument) {
    $script:captureInputProcess = Start-InteractiveProcess -Session $taskInteractiveSession -FilePath $captureInputExecutable -ArgumentList $Argument -WindowStyle Hidden -PassThru
    $script:captureInputWindow = [IntPtr]::Zero
    Wait-CaptureInput {
        if ($script:captureInputProcess.HasExited) { throw 'Capture exited before its window was ready' }
        $script:captureInputWindow = [CaptureInputProbe]::Find($script:captureInputProcess.Id)
        $script:captureInputWindow -ne [IntPtr]::Zero -and [CaptureInputProbe]::Presented($script:captureInputWindow)
    } 'Capture window did not appear'
    Start-Sleep -Milliseconds 150
}
function Assert-CaptureInputClosed {
    Wait-CaptureInput { $script:captureInputProcess.HasExited } 'Escape did not close the capture'
    if ($script:captureInputProcess.ExitCode -ne 0) { throw "Capture failed: $($script:captureInputProcess.ExitCode)" }
    if (-not [CaptureInputProbe]::EscapeAvailable()) { throw 'Escape was not released after capture' }
}

if ($DefinitionsOnly) { return }

$taskInteractiveSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskInteractiveSession ([CaptureInputProbe])
try {
Invoke-InteractiveScenario $taskInteractiveSession 'Esc: системная панель, другой фокус и сохранение' 'Тест проверит Esc с панелью Windows, при удержании и в диалоге сохранения.' {
    $captureOldConfig=$env:FASTSHOT_CONFIG_DIR
    $env:FASTSHOT_CONFIG_DIR=Join-Path $PSScriptRoot ('..\artifacts\capture-input\'+[Guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory($env:FASTSHOT_CONFIG_DIR)
    $script:captureInputProcess=$null; $script:captureInputWindow=[IntPtr]::Zero; $captureInputForeign=$null
    try {
    if (-not [CaptureInputProbe]::EscapeAvailable()) { throw 'Another capture or application already owns Escape' }
    # Reproduce the reported shell-panel case without changing any system setting.
    [CaptureInputProbe]::Key(0x5b,$true)
    Send-CaptureInputKey 0x41
    [CaptureInputProbe]::Key(0x5b,$false)
    Start-Sleep -Milliseconds 500
    Start-CaptureInput '--capture'
    if ([CaptureInputProbe]::Class([CaptureInputProbe]::GetForegroundWindow()) -ne 'ControlCenterWindow') {
        [CaptureInputProbe]::Key(0x5b,$true)
        Send-CaptureInputKey 0x41
        [CaptureInputProbe]::Key(0x5b,$false)
        Start-Sleep -Milliseconds 300
    }
    Wait-CaptureInput { [CaptureInputProbe]::Class([CaptureInputProbe]::GetForegroundWindow()) -eq 'ControlCenterWindow' } 'System panel did not take focus'
    "Foreground during shell test: $([CaptureInputProbe]::Class([CaptureInputProbe]::GetForegroundWindow()))"
    Send-CaptureInputKey 0x1b
    Assert-CaptureInputClosed
    Write-Output 'Escape with the Windows system panel focused: OK'
    Send-CaptureInputKey 0x1b # With no capture, Escape belongs to the shell again.
    $captureInputForeign = New-Object Windows.Forms.Form
    $captureInputForeign.Text = 'FastShot input test'
    $captureInputForeign.Width = 360
    $captureInputForeign.Height = 120
    $captureInputForeign.Show()
    Start-CaptureInput '--capture'
    $captureInputForeign.Activate()
    [Windows.Forms.Application]::DoEvents()
    if ([CaptureInputProbe]::Owner([CaptureInputProbe]::GetForegroundWindow()) -eq $script:captureInputProcess.Id) { throw 'Foreign window did not take focus' }
    Send-CaptureInputKey 0x1b
    Assert-CaptureInputClosed
    Write-Output 'Escape after focus moves to another process: OK'
    Start-CaptureInput '--demo'
    $captureInputForeign.Activate()
    [Windows.Forms.Application]::DoEvents()
    for ($captureInputRepeat=0; $captureInputRepeat -lt 4; $captureInputRepeat++) {
        [CaptureInputProbe]::Key(0x1b,$true)
        Start-Sleep -Milliseconds 120
    }
    if ($script:captureInputProcess.HasExited) { throw 'Holding Escape reset the tool and also closed capture' }
    [CaptureInputProbe]::Key(0x1b,$false)
    Start-Sleep -Milliseconds 100
    Send-CaptureInputKey 0x1b
    Assert-CaptureInputClosed
    Write-Output 'One action while Escape is held; next physical press closes: OK'
    Start-CaptureInput '--demo'
    Send-CaptureInputKey 0x1b # Finish text editing and select Move.
    Start-Sleep -Milliseconds 400
    # A real click activates the overlay exactly as it does for a user.
    & (Join-Path $PSScriptRoot 'ui-probe.ps1') -ProcessId $script:captureInputProcess.Id -Action Click -X 200 -Y 200 -InteractiveSession $taskInteractiveSession
    Wait-CaptureInput { [CaptureInputProbe]::GetForegroundWindow() -eq $script:captureInputWindow } 'Could not focus capture for the save-dialog test'
    Start-Sleep -Milliseconds 150
    [CaptureInputProbe]::Key(0x11,$true)
    Start-Sleep -Milliseconds 100
    Send-CaptureInputKey 0x53
    Start-Sleep -Milliseconds 100
    [CaptureInputProbe]::Key(0x11,$false)
    Wait-CaptureInput {
        $foreground = [CaptureInputProbe]::GetForegroundWindow()
        $foreground -ne $script:captureInputWindow -and [CaptureInputProbe]::Owner($foreground) -eq $script:captureInputProcess.Id
    } 'Save dialog did not open'
    if (-not [CaptureInputProbe]::EscapeAvailable()) { throw 'Capture did not hand Escape to the native dialog' }
    Send-CaptureInputKey 0x1b
    Wait-CaptureInput { [CaptureInputProbe]::GetForegroundWindow() -eq $script:captureInputWindow } 'Escape did not cancel the save dialog'
    if ($script:captureInputProcess.HasExited) { throw 'Cancelling the dialog closed capture too' }
    Wait-CaptureInput { -not [CaptureInputProbe]::EscapeAvailable() } 'Capture did not reclaim Escape after the dialog'
    Send-CaptureInputKey 0x1b
    Assert-CaptureInputClosed
    Write-Output 'Native save dialog owns Escape, then capture reclaims and releases it: OK'
    }
    finally {
    if ($taskInteractiveSession.IsActive) {
        [CaptureInputProbe]::Key(0x1b,$false)
        [CaptureInputProbe]::Key(0x11,$false)
        [CaptureInputProbe]::Key(0x5b,$false)
    }
    if ($captureInputForeign) { $captureInputForeign.Close(); $captureInputForeign.Dispose() }
    if ($script:captureInputProcess -and -not $script:captureInputProcess.HasExited) {
        if ($script:captureInputWindow -ne [IntPtr]::Zero -and [CaptureInputProbe]::Owner($script:captureInputWindow) -eq $script:captureInputProcess.Id) {
            [void][CaptureInputProbe]::PostMessageW($script:captureInputWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
        }
        if (-not $script:captureInputProcess.WaitForExit(2000)) { $script:captureInputProcess.Kill() }
    }
    $env:FASTSHOT_CONFIG_DIR=$captureOldConfig
    }
}
}
finally { $taskInteractiveSession.Dispose(); Save-InteractiveTestReport $taskInteractiveSession }
