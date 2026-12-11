param([string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class SettingsProbe {
 public static Action InputGuard;
 public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;
 public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;
 public static Func<uint,uint> FilterMouseRelease;
 private static void CheckInput(){if(InputGuard==null)throw new InvalidOperationException("Interactive input guard is not connected");InputGuard();}

 public delegate bool Callback(IntPtr window, IntPtr parameter);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left,Top,Right,Bottom; }
 [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X,Y; }
 [DllImport("user32.dll")] public static extern bool EnumWindows(Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr parent,Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr window,StringBuilder text,int length);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr window,StringBuilder text,int length);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool SetWindowTextW(IntPtr window,string text);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr parent,int id);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll",EntryPoint="SendMessageW",CharSet=CharSet.Unicode)] public static extern IntPtr SetText(IntPtr window,uint message,IntPtr wp,string text);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
 [DllImport("user32.dll",EntryPoint="SetForegroundWindow")] private static extern bool NativeSetForegroundWindow(IntPtr window); public static bool SetForegroundWindow(IntPtr window){CheckInput();return NativeSetForegroundWindow(window);}
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window,out RECT rect);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window,ref POINT point);
 [DllImport("user32.dll",EntryPoint="SetCursorPos")] private static extern bool NativeSetCursorPos(int x,int y); public static bool SetCursorPos(int x,int y){using(var permit=InputPermit(false)){CheckInput();return NativeSetCursorPos(x,y);}}
 [DllImport("user32.dll",EntryPoint="mouse_event")] private static extern void Nativemouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra); public static void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra){using(var permit=InputPermit((flags&~0x154u)==0 && flags!=0)){uint actual=flags;if((actual&~0x154u)!=0||actual==0)CheckInput();else actual=FilterMouseRelease(actual);if(actual!=0)Nativemouse_event(actual,x,y,data,new UIntPtr(0x46535431u));MouseStateChanged(flags);}}
 [DllImport("user32.dll",EntryPoint="keybd_event")] private static extern void Nativekeybd_event(byte key,byte scan,uint flags,UIntPtr extra); public static void keybd_event(byte key,byte scan,uint flags,UIntPtr extra){using(var permit=InputPermit((flags&2)!=0)){bool pressed=(flags&2)==0;if(pressed)CheckInput();if(pressed||AllowKeyRelease(key))Nativekeybd_event(key,scan,flags,new UIntPtr(0x46535431u));KeyStateChanged(key,pressed);}}
 [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr window,int id,uint modifiers,uint key);
 [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr window,int id);
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr window,int index);
 [DllImport("user32.dll")] public static extern int GetMenuItemID(IntPtr menu,int position);
 public static string Class(IntPtr window){var text=new StringBuilder(256);GetClassNameW(window,text,256);return text.ToString();}
 public static string Texts(IntPtr parent){var all=new StringBuilder();EnumChildWindows(parent,(window,p)=>{var text=new StringBuilder(2048);GetWindowTextW(window,text,text.Capacity);if(text.Length>0)all.AppendLine(text.ToString());return true;},IntPtr.Zero);return all.ToString();}
 public static IntPtr Find(uint wanted,string value){IntPtr found=IntPtr.Zero;EnumWindows((window,p)=>{uint process;GetWindowThreadProcessId(window,out process);if(process==wanted&&Class(window)==value){found=window;return false;}return true;},IntPtr.Zero);return found;}
 public static int Count(IntPtr parent,string value){int count=0;EnumChildWindows(parent,(window,p)=>{if(Class(window)==value)count++;return true;},IntPtr.Zero);return count;}
 public static void Click(IntPtr window,int x,int y){POINT point=new POINT{X=x,Y=y};ClientToScreen(window,ref point);SetForegroundWindow(window);SetCursorPos(point.X,point.Y);mouse_event(2,0,0,0,UIntPtr.Zero);mouse_event(4,0,0,0,UIntPtr.Zero);}
 public static void Shortcut(byte key){keybd_event(0x11,0,0,UIntPtr.Zero);keybd_event(0x12,0,0,UIntPtr.Zero);keybd_event(key,0,0,UIntPtr.Zero);keybd_event(key,0,2,UIntPtr.Zero);keybd_event(0x12,0,2,UIntPtr.Zero);keybd_event(0x11,0,2,UIntPtr.Zero);}
 public static void Key(byte key){keybd_event(key,0,0,UIntPtr.Zero);keybd_event(key,0,2,UIntPtr.Zero);}
}
'@
[void][SettingsProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskOutput = Join-Path $taskRoot ('artifacts\settings-verification\' + [Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $taskOutput -Force)
$taskConfig = Join-Path $taskOutput 'config'
[void](New-Item -ItemType Directory -Path $taskConfig -Force)
$taskOldConfig = $env:FASTSHOT_CONFIG_DIR
$taskRunKey = $null
$taskTray = $null
$taskWindow = [IntPtr]::Zero
$taskSettingsProcess = $null
$taskCapture = $null
$taskConflict = $false
function Wait-Until([scriptblock]$Condition,[string]$Description) {
    $taskDeadline = [DateTime]::UtcNow.AddSeconds(12)
    do { $taskInteractiveSession.RequireActive(); if (& $Condition) { return }; Start-Sleep -Milliseconds 80 } while ([DateTime]::UtcNow -lt $taskDeadline)
    throw "Timed out: $Description"
}
function Click-Button([IntPtr]$Window,[int]$Id) {
    $taskInteractiveSession.RequireActive()
    if ($Id -eq 1 -and [SettingsProbe]::Class($Window) -eq '#32770') {
        Wait-Until { [SettingsProbe]::IsWindowVisible($Window) } 'conflict dialog visible'
        [void][SettingsProbe]::SetForegroundWindow($Window)
        Wait-Until { [SettingsProbe]::GetForegroundWindow() -eq $Window } 'conflict dialog foreground'
        [SettingsProbe]::Key(13)
        return
    }
    Wait-Until { $taskButton=[SettingsProbe]::GetDlgItem($Window,$Id);$taskButton -ne [IntPtr]::Zero -and [SettingsProbe]::IsWindowVisible($taskButton) -and [SettingsProbe]::IsWindowEnabled($taskButton) } "button $Id ready"
    [void][SettingsProbe]::SetForegroundWindow($Window)
    [void][SettingsProbe]::PostMessageW([SettingsProbe]::GetDlgItem($Window,$Id),0xf5,[IntPtr]::Zero,[IntPtr]::Zero)
    Start-Sleep -Milliseconds 120
}
function Save-Window([IntPtr]$Window,[string]$Name) {
    $taskRect = New-Object SettingsProbe+RECT
    [void][SettingsProbe]::GetWindowRect($Window,[ref]$taskRect)
    $taskBitmap = New-Object Drawing.Bitmap(($taskRect.Right-$taskRect.Left),($taskRect.Bottom-$taskRect.Top))
    $taskGraphics = [Drawing.Graphics]::FromImage($taskBitmap)
    try { $taskGraphics.CopyFromScreen($taskRect.Left,$taskRect.Top,0,0,$taskBitmap.Size); $taskBitmap.Save((Join-Path $taskOutput $Name)) }
    finally { $taskGraphics.Dispose(); $taskBitmap.Dispose() }
}
$taskInteractiveSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskInteractiveSession ([SettingsProbe])
$taskAttemptRoot=$taskOutput
try {
Invoke-InteractiveScenario $taskInteractiveSession 'Настройки, горячие клавиши и кисть' 'Тест проверит настройки, автозапуск, конфликты клавиш и кисть. Прежний автозапуск восстановится.' {
    $taskOutput=Join-Path $taskAttemptRoot ([Guid]::NewGuid().ToString("N"))
    [void][IO.Directory]::CreateDirectory($taskOutput)
    $taskConfig=Join-Path $taskOutput "config"
    [void][IO.Directory]::CreateDirectory($taskConfig)
    $taskRunKey=$null; $taskTray=$null; $taskSettingsProcess=$null; $taskCapture=$null; $taskConflict=$false; $taskQuickConflict=$false; $taskWindow=[IntPtr]::Zero
    try {
    $taskRunKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
    $taskHadStartup = $taskRunKey.GetValueNames() -contains 'FastShot'
    $taskOldStartup = $taskRunKey.GetValue('FastShot',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    $taskOldKind = if ($taskHadStartup) { $taskRunKey.GetValueKind('FastShot') } else { $null }
    $env:FASTSHOT_CONFIG_DIR = $taskConfig
    $taskPreferences = @{ save_directory=(Join-Path $taskOutput 'screenshots'); hotkeys=@{capture=@{key=122;control=$true;alt=$true;shift=$false}} }
    $taskConfigFile = Join-Path $taskConfig 'settings.json'
    [IO.File]::WriteAllText($taskConfigFile,($taskPreferences | ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
    $taskExecutable = [IO.Path]::GetFullPath($Executable)
    $taskTray = Start-InteractiveProcess -Session $taskInteractiveSession -FilePath $taskExecutable -WindowStyle Hidden -PassThru
    Wait-Until { [SettingsProbe]::Find($taskTray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'isolated tray host'
    $taskWindow = [SettingsProbe]::Find($taskTray.Id,'ScreenTextTrayHost')
    [void][SettingsProbe]::PostMessageW($taskWindow,0x8001,[IntPtr]::Zero,[IntPtr]0x7b)
    Wait-Until { [SettingsProbe]::Find($taskTray.Id,'#32768') -ne [IntPtr]::Zero } 'tray context menu'
    $taskMenuWindow = [SettingsProbe]::Find($taskTray.Id,'#32768')
    $taskMenu = [SettingsProbe]::SendMessageW($taskMenuWindow,0x1e1,[IntPtr]::Zero,[IntPtr]::Zero)
    if ([SettingsProbe]::GetMenuItemID($taskMenu,2) -ne 3) { throw 'Settings item is missing from tray context menu' }
    Save-Window $taskMenuWindow 'tray-menu.png'
    [SettingsProbe]::Key(40)
    [SettingsProbe]::Key(40)
    [SettingsProbe]::Key(40)
    [SettingsProbe]::Key(13)
    Wait-Until {
        $script:taskSettingsChild = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($taskTray.Id)" | Where-Object { $_.CommandLine -match '--settings' } | Select-Object -First 1
        $script:taskSettingsChild -and [SettingsProbe]::IsWindowVisible([SettingsProbe]::Find($script:taskSettingsChild.ProcessId,'FastShotSettings'))
    } 'settings from tray menu'
    $taskSettingsProcess = Get-Process -Id $script:taskSettingsChild.ProcessId
    $taskInteractiveSession.RegisterProcess($taskSettingsProcess)
    $taskSettingsWindow = [SettingsProbe]::Find($taskSettingsProcess.Id,'FastShotSettings')
    if (-not [SettingsProbe]::IsWindowVisible($taskSettingsWindow)) { throw 'Settings are not visible' }
    if (([SettingsProbe]::GetWindowLongPtrW($taskSettingsWindow,-16).ToInt64() -band 0xc80000) -ne 0xc80000) { throw 'Missing standard caption or system menu' }
    if ([SettingsProbe]::Count($taskSettingsWindow,'msctls_hotkey32') -ne 16) { throw 'Expected 16 standard Windows hotkey controls' }
    [void][SettingsProbe]::PostMessageW($taskWindow,0x111,[IntPtr]3,[IntPtr]::Zero)
    Start-Sleep -Milliseconds 200
    if (@(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($taskTray.Id)" | Where-Object { $_.CommandLine -match '--settings' }).Count -ne 1) { throw 'Settings opened twice' }
    Write-Output 'Native settings from tray, one window, 16 hotkey fields: OK'
    $taskFolder = Join-Path $taskOutput ([string]([char]0x441)+[char]0x43d+[char]0x438+[char]0x43c+[char]0x43a+[char]0x438)
    [void][SettingsProbe]::SetText([SettingsProbe]::GetDlgItem($taskSettingsWindow,21),0x0c,[IntPtr]::Zero,$taskFolder)
    if ([SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,20),0xf0,[IntPtr]::Zero,[IntPtr]::Zero).ToInt32() -ne 1) { Click-Button $taskSettingsWindow 20 }
    Click-Button $taskSettingsWindow 22
    Click-Button $taskSettingsWindow 24
    Click-Button $taskSettingsWindow 25
    [void][SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,23),0x14e,[IntPtr]1,[IntPtr]::Zero)
    Start-Sleep -Milliseconds 180
    Save-Window $taskSettingsWindow 'settings-main.png'
    Click-Button $taskSettingsWindow 10
    Wait-Until { (Get-Content -LiteralPath $taskConfigFile -Raw -Encoding UTF8 | ConvertFrom-Json).autostart -eq $true } 'saved general preferences'
    $taskLoaded = Get-Content -LiteralPath $taskConfigFile -Raw -Encoding UTF8 | ConvertFrom-Json
    if (-not $taskLoaded.autosave -or $taskLoaded.autosave_when -ne 'selection' -or $taskLoaded.save_directory -ne $taskFolder) { throw 'General preferences were not persisted' }
    if (-not $taskLoaded.include_cursor -or $taskLoaded.notify_copy) { throw 'Cursor and copy notification preferences were not persisted' }
    if ($taskRunKey.GetValue('FastShot') -ne ('"' + $taskExecutable + '"')) { throw 'Autostart command does not quote the current executable' }
    Write-Output 'Autostart registry, Unicode folder, autosave timing, persistence: OK'
    [SettingsProbe]::Click($taskSettingsWindow,180,25)
    Start-Sleep -Milliseconds 250
    if (-not [SettingsProbe]::IsWindowVisible([SettingsProbe]::GetDlgItem($taskSettingsWindow,100))) { throw 'Hotkeys tab did not open' }
    [void][SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,100),0x401,[IntPtr]0x679,[IntPtr]::Zero)
    Save-Window $taskSettingsWindow 'settings-hotkeys.png'
    Click-Button $taskSettingsWindow 10
    Wait-Until { (Get-Content -LiteralPath $taskConfigFile -Raw -Encoding UTF8 | ConvertFrom-Json).hotkeys.capture.key -eq 121 } 'changed capture hotkey'
    if (-not [SettingsProbe]::RegisterHotKey([IntPtr]::Zero,5300,3,122)) { throw 'Old hotkey was not released' }
    [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5300)
    if ([SettingsProbe]::RegisterHotKey([IntPtr]::Zero,5300,3,121)) { [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5300); throw 'New hotkey was not registered' }
    $taskConflict = [SettingsProbe]::RegisterHotKey([IntPtr]::Zero,5301,3,120)
    if (-not $taskConflict) { throw 'Cannot reserve conflict test hotkey' }
    [void][SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,100),0x401,[IntPtr]0x678,[IntPtr]::Zero)
    Click-Button $taskSettingsWindow 10
    Wait-Until { [SettingsProbe]::Find($taskSettingsProcess.Id,'#32770') -ne [IntPtr]::Zero } 'conflicting hotkey error'
    $taskError = [SettingsProbe]::Find($taskSettingsProcess.Id,'#32770')
    Click-Button $taskError 1
    Wait-Until { -not [SettingsProbe]::IsWindow($taskError) } 'primary conflict dialog dismissed'
    if ((Get-Content -LiteralPath $taskConfigFile -Raw -Encoding UTF8 | ConvertFrom-Json).hotkeys.capture.key -ne 121) { throw 'Conflict modified saved preferences' }
    if ([SettingsProbe]::RegisterHotKey([IntPtr]::Zero,5300,3,121)) { [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5300); throw 'Conflict lost the previous hotkey' }
    [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5301)
    $taskConflict = $false
    Write-Output 'Hotkey changes apply live; conflicts preserve the previous binding: OK'
    [void][SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,100),0x401,[IntPtr]0x679,[IntPtr]::Zero)
    [void][SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,115),0x401,[IntPtr]0x777,[IntPtr]::Zero)
    Click-Button $taskSettingsWindow 10
    Wait-Until { $taskError=[SettingsProbe]::Find($taskSettingsProcess.Id,'#32770');if($taskError -ne [IntPtr]::Zero){throw ([SettingsProbe]::Texts($taskError))}; (Get-Content -LiteralPath $taskConfigFile -Raw -Encoding UTF8 | ConvertFrom-Json).hotkeys.capture_screen.key -eq 119 } 'quick capture hotkey applied'
    if ([SettingsProbe]::RegisterHotKey([IntPtr]::Zero,5302,7,119)) { [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5302); throw 'Quick capture hotkey was not registered' }
    $taskQuickConflict=[SettingsProbe]::RegisterHotKey([IntPtr]::Zero,5303,7,118)
    if (-not $taskQuickConflict) { throw 'Cannot reserve quick capture conflict key' }
    [void][SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,115),0x401,[IntPtr]0x776,[IntPtr]::Zero)
    Click-Button $taskSettingsWindow 10
    Wait-Until { [SettingsProbe]::Find($taskSettingsProcess.Id,'#32770') -ne [IntPtr]::Zero } 'quick capture conflict error'
    $taskError=[SettingsProbe]::Find($taskSettingsProcess.Id,'#32770')
    Click-Button $taskError 1
    Wait-Until { -not [SettingsProbe]::IsWindow($taskError) } 'quick conflict dialog dismissed'
    if ((Get-Content -LiteralPath $taskConfigFile -Raw -Encoding UTF8 | ConvertFrom-Json).hotkeys.capture_screen.key -ne 119) { throw 'Quick capture conflict modified preferences' }
    foreach ($binding in @(@(3,121),@(7,119))) {
        if ([SettingsProbe]::RegisterHotKey([IntPtr]::Zero,5302,$binding[0],$binding[1])) { [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5302); throw 'Quick hotkey conflict lost one of the two previous bindings' }
    }
    [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5303)
    $taskQuickConflict=$false
    Write-Output 'Quick capture binding applies live; conflicts restore both global bindings: OK'
    Click-Button $taskSettingsWindow 2
    Wait-Until { -not [SettingsProbe]::IsWindow($taskSettingsWindow) } 'cancel closes settings'
    [SettingsProbe]::Shortcut(121)
    Wait-Until {
        $script:taskCaptureChild = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($taskTray.Id)" | Where-Object { $_.CommandLine -match '--capture' } | Select-Object -First 1
        $script:taskCaptureChild -and [SettingsProbe]::Find($script:taskCaptureChild.ProcessId,'Window Class') -ne [IntPtr]::Zero
    } 'new global hotkey starts capture'
    $taskCapture = Get-Process -Id $script:taskCaptureChild.ProcessId
    $taskInteractiveSession.RegisterProcess($taskCapture)
    $taskCaptureWindow = [SettingsProbe]::Find($taskCapture.Id,'Window Class')
    [void][SettingsProbe]::PostMessageW($taskCaptureWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    if (-not $taskCapture.WaitForExit(5000)) { throw 'Capture did not close' }
    Write-Output 'Actual configured global shortcut starts capture: OK'
    [void][SettingsProbe]::PostMessageW($taskWindow,0x111,[IntPtr]3,[IntPtr]::Zero)
    Wait-Until {
        $script:taskSettingsChild = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($taskTray.Id)" | Where-Object { $_.CommandLine -match '--settings' } | Select-Object -First 1
        $script:taskSettingsChild -and [SettingsProbe]::Find($script:taskSettingsChild.ProcessId,'FastShotSettings') -ne [IntPtr]::Zero
    } 'reopen preferences'
    $taskSettingsProcess = Get-Process -Id $script:taskSettingsChild.ProcessId
    $taskInteractiveSession.RegisterProcess($taskSettingsProcess)
    $taskSettingsWindow = [SettingsProbe]::Find($taskSettingsProcess.Id,'FastShotSettings')
    if ([SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,24),0xf0,[IntPtr]::Zero,[IntPtr]::Zero).ToInt32() -ne 1 -or [SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,25),0xf0,[IntPtr]::Zero,[IntPtr]::Zero).ToInt32() -ne 0) { throw 'Cursor/notification checkboxes did not survive reopen' }
    if ([SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,100),0x402,[IntPtr]::Zero,[IntPtr]::Zero).ToInt32() -ne 0x679) { throw 'Hotkey did not survive reopening' }
    Click-Button $taskSettingsWindow 20
    [void][SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,23),0x14e,[IntPtr]::Zero,[IntPtr]::Zero)
    [void][SettingsProbe]::SendMessageW([SettingsProbe]::GetDlgItem($taskSettingsWindow,100),0x401,[IntPtr]0x67b,[IntPtr]::Zero)
    Click-Button $taskSettingsWindow 1
    Wait-Until { -not [SettingsProbe]::IsWindow($taskSettingsWindow) } 'save closes preferences'
    if ($taskRunKey.GetValueNames() -contains 'FastShot') { throw 'Turning off autostart did not remove the Run value' }
    if ((Get-Content -LiteralPath $taskConfigFile -Raw -Encoding UTF8 | ConvertFrom-Json).autosave_when -ne 'copy') { throw 'Copy timing not saved' }
    Write-Output 'Reopen, disable autostart, change timing, Save: OK'
    [SettingsProbe]::Shortcut(123)
    Wait-Until {
        $script:taskCaptureChild = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($taskTray.Id)" | Where-Object { $_.CommandLine -match '--capture' } | Select-Object -First 1
        $script:taskCaptureChild -and [SettingsProbe]::Find($script:taskCaptureChild.ProcessId,'Window Class') -ne [IntPtr]::Zero
    } 'F12 fallback with configured modifiers'
    $taskCapture = Get-Process -Id $script:taskCaptureChild.ProcessId
    $taskInteractiveSession.RegisterProcess($taskCapture)
    $taskCaptureWindow = [SettingsProbe]::Find($taskCapture.Id,'Window Class')
    [void][SettingsProbe]::PostMessageW($taskCaptureWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    if (-not $taskCapture.WaitForExit(5000)) { throw 'F12 capture did not close' }
    Write-Output 'F12 fallback respects configured Ctrl/Alt modifiers: OK'
    # Inspect the brush on synthetic content, without saving a user's desktop.
    $taskCapture = Start-InteractiveProcess -Session $taskInteractiveSession -FilePath $taskExecutable -ArgumentList '--demo' -WindowStyle Hidden -PassThru
    Wait-Until { [SettingsProbe]::Find($taskCapture.Id,'Window Class') -ne [IntPtr]::Zero } 'synthetic brush preview'
    $taskCaptureWindow = [SettingsProbe]::Find($taskCapture.Id,'Window Class')
    Start-Sleep -Milliseconds 500
    [void][SettingsProbe]::SetForegroundWindow($taskCaptureWindow)
    [SettingsProbe]::Key(27)
    Start-Sleep -Milliseconds 150
    [SettingsProbe]::Key(72)
    Start-Sleep -Milliseconds 150
    $taskPoint = New-Object SettingsProbe+POINT
    $taskPoint.X=520; $taskPoint.Y=300
    [void][SettingsProbe]::ClientToScreen($taskCaptureWindow,[ref]$taskPoint)
    [void][SettingsProbe]::SetCursorPos($taskPoint.X,$taskPoint.Y)
    Start-Sleep -Milliseconds 250
    Save-Window $taskCaptureWindow 'brush-cursor.png'
    [void][SettingsProbe]::PostMessageW($taskCaptureWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    if (-not $taskCapture.WaitForExit(5000)) { throw 'Brush preview did not close' }
    Write-Output 'Rendered brush cursor preview on synthetic content: captured'
    Write-Output "Verification artifacts: $taskOutput"
    }
    finally {
    if ($taskConflict) { [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5301) }
    if ($taskQuickConflict) { [void][SettingsProbe]::UnregisterHotKey([IntPtr]::Zero,5303) }
    foreach ($taskProcess in @($taskSettingsProcess,$taskCapture)) {
        if ($taskProcess -and -not $taskProcess.HasExited) { $taskProcess.Kill(); $taskProcess.WaitForExit() }
    }
    if ($taskWindow -ne [IntPtr]::Zero) { [void][SettingsProbe]::PostMessageW($taskWindow,0x10,[IntPtr]::Zero,[IntPtr]::Zero) }
    if ($taskTray -and -not $taskTray.HasExited -and -not $taskTray.WaitForExit(3000)) { $taskTray.Kill(); $taskTray.WaitForExit() }
    if ($taskRunKey) {
        if ($taskHadStartup) { $taskRunKey.SetValue('FastShot',$taskOldStartup,$taskOldKind) } else { $taskRunKey.DeleteValue('FastShot',$false) }
        $taskRunKey.Dispose()
    }
    $env:FASTSHOT_CONFIG_DIR = $taskOldConfig
    }
}
}
finally { $taskInteractiveSession.Dispose(); Save-InteractiveTestReport $taskInteractiveSession }
