param([string]$Executable = (Join-Path $PSScriptRoot '..\target\overlay\release\fastshot.exe'))
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'interactive-test-gate.ps1')
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class UpdatesProbe {
 public static Action InputGuard;
 public static Func<bool,IDisposable> InputPermit;
 public static Action<int,bool> KeyStateChanged;
 public static Action<uint> MouseStateChanged;
 public static Func<int,bool> AllowKeyRelease;
 public static Func<uint,uint> FilterMouseRelease;
 public delegate bool Callback(IntPtr window, IntPtr parameter);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left,Top,Right,Bottom; }
 [DllImport("user32.dll")] static extern bool EnumWindows(Callback callback,IntPtr parameter);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr window,StringBuilder text,int count);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window,StringBuilder text,int count);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window,int id);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window,out RECT rect);
 [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr window,uint message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
 [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
 [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")] static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
 public static IntPtr Find(uint wanted,string value) { IntPtr found=IntPtr.Zero; EnumWindows((window,p)=> { uint process; GetWindowThreadProcessId(window,out process); var text=new StringBuilder(256); GetClassNameW(window,text,256); if(process==wanted&&text.ToString()==value){found=window;return false;}return true;},IntPtr.Zero); return found; }
 public static string Text(IntPtr window) { var text=new StringBuilder(65536);GetWindowTextW(window,text,text.Capacity);return text.ToString(); }
 public static bool Checked(IntPtr parent,int id) { return SendMessageW(GetDlgItem(parent,id),0xf0,IntPtr.Zero,IntPtr.Zero).ToInt32()==1; }
 public static void Click(IntPtr parent,int id) { using(var permit=InputPermit(false)){InputGuard();SendMessageW(GetDlgItem(parent,id),0xf5,IntPtr.Zero,IntPtr.Zero);} }
 public static void Close(IntPtr window) { using(var permit=InputPermit(false)){InputGuard();SendMessageW(window,0x10,IntPtr.Zero,IntPtr.Zero);} }
 public static void Tab(IntPtr parent,int index) { using(var permit=InputPermit(false)){InputGuard();RECT rect;GetWindowRect(GetDlgItem(parent,30),out rect);int dpi=(int)GetDpiForWindow(parent);SetForegroundWindow(parent);SetCursorPos(rect.Left+260*dpi/96,rect.Top+12*dpi/96);mouse_event(2,0,0,0,new UIntPtr(0x46535431u));MouseStateChanged(2);uint release=FilterMouseRelease(4);if(release!=0)mouse_event(release,0,0,0,new UIntPtr(0x46535431u));MouseStateChanged(4);} }
}
'@
[void][UpdatesProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskBinary = [IO.Path]::GetFullPath($Executable)
$taskSession = New-InteractiveTestSession
Connect-InteractiveInputGuard $taskSession ([UpdatesProbe])
function Wait-UpdateCondition([scriptblock]$Condition,[string]$Description,[int]$Seconds=20) {
    $taskDeadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do { $taskSession.RequireActive(); if (& $Condition) { return }; Start-Sleep -Milliseconds 100 } while ([DateTime]::UtcNow -lt $taskDeadline)
    throw "Timed out: $Description"
}
function Save-UpdateWindow([IntPtr]$Window,[string]$Path) {
    $taskSession.RequireActive()
    $taskRect = New-Object UpdatesProbe+RECT
    [void][UpdatesProbe]::GetWindowRect($Window,[ref]$taskRect)
    $taskBitmap = New-Object Drawing.Bitmap(($taskRect.Right-$taskRect.Left),($taskRect.Bottom-$taskRect.Top))
    $taskGraphics = [Drawing.Graphics]::FromImage($taskBitmap)
    try { $taskGraphics.CopyFromScreen($taskRect.Left,$taskRect.Top,0,0,$taskBitmap.Size); $taskBitmap.Save($Path) }
    finally { $taskGraphics.Dispose(); $taskBitmap.Dispose() }
}
try {
    Invoke-InteractiveScenario $taskSession 'Обновления FastShot' 'Проверка вкладки, сохранения автообновления и замены отдельной тестовой копии с перезапуском. Автозапуск Windows восстановится.' {
        # Every retry gets fresh executable, config, staging directory and processes.
        $taskOutput = Join-Path $taskRoot ('artifacts\updates-verification\' + [Guid]::NewGuid().ToString('N'))
        $taskConfig = Join-Path $taskOutput 'config'
        [void][IO.Directory]::CreateDirectory($taskConfig)
        $taskOldConfig = $env:FASTSHOT_CONFIG_DIR
        $taskProcesses = New-Object 'System.Collections.Generic.List[System.Diagnostics.Process]'
        $taskRunKey = $null
        try {
            $taskRunKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
            $taskHadStartup = $taskRunKey.GetValueNames() -contains 'FastShot'
            $taskOldStartup = $taskRunKey.GetValue('FastShot',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $taskOldKind = if ($taskHadStartup) { $taskRunKey.GetValueKind('FastShot') } else { $null }
            $env:FASTSHOT_CONFIG_DIR = $taskConfig
            $taskPreferences = @{autostart=$false;save_directory=(Join-Path $taskOutput 'screenshots');hotkeys=@{
                capture=@{key=119;control=$true;alt=$true;shift=$true}
                capture_screen=@{key=120;control=$true;alt=$true;shift=$true}
            }}
            $taskConfigFile = Join-Path $taskConfig 'settings.json'
            [IO.File]::WriteAllText($taskConfigFile,($taskPreferences | ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
            $taskTarget = Join-Path $taskOutput 'FastShot.exe'
            Copy-Item -LiteralPath $taskBinary -Destination $taskTarget
            $taskSettings = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -ArgumentList '--settings' -WindowStyle Normal -PassThru
            $taskProcesses.Add($taskSettings)
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowVisible([UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')) } 'settings visible'
            $taskWindow = [UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')
            [UpdatesProbe]::Tab($taskWindow,2)
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowVisible([UpdatesProbe]::GetDlgItem($taskWindow,40)) } 'updates tab'
            if (-not [UpdatesProbe]::Checked($taskWindow,40)) { throw 'Automatic updates must default to enabled for old preferences' }
            if (-not [UpdatesProbe]::IsWindowVisible([UpdatesProbe]::GetDlgItem($taskWindow,45))) { throw 'Changelog must be visible beside update controls' }
            Wait-UpdateCondition {
                $taskStatusPath = Join-Path $taskConfig 'update-status.json'
                if (-not [IO.File]::Exists($taskStatusPath)) { return $false }
                $taskStatus = [IO.File]::ReadAllText($taskStatusPath) | ConvertFrom-Json
                return $taskStatus.phase -eq 'idle' -or $taskStatus.phase -eq 'error'
            } 'GitHub check finishes without blocking the window' 45
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowEnabled([UpdatesProbe]::GetDlgItem($taskWindow,41)) } 'manual check becomes available again'
            [UpdatesProbe]::Click($taskWindow,41)
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowEnabled([UpdatesProbe]::GetDlgItem($taskWindow,41)) } 'manual check completes'
            Start-Sleep -Milliseconds 250
            Save-UpdateWindow $taskWindow (Join-Path $taskOutput 'updates-tab.png')
            [UpdatesProbe]::Click($taskWindow,40)
            [UpdatesProbe]::Click($taskWindow,10)
            Wait-UpdateCondition { ([IO.File]::ReadAllText($taskConfigFile) | ConvertFrom-Json).auto_update -eq $false } 'auto update opt out saved'
            [UpdatesProbe]::Close($taskWindow)
            Wait-UpdateCondition { $taskSettings.HasExited } 'settings closes'
            $taskSettings = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -ArgumentList '--settings' -WindowStyle Normal -PassThru
            $taskProcesses.Add($taskSettings)
            Wait-UpdateCondition { [UpdatesProbe]::IsWindowVisible([UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')) } 'settings reopens'
            $taskWindow = [UpdatesProbe]::Find($taskSettings.Id,'FastShotSettings')
            [UpdatesProbe]::Tab($taskWindow,2)
            if ([UpdatesProbe]::Checked($taskWindow,40)) { throw 'Saved opt out was lost after restart' }
            [UpdatesProbe]::Close($taskWindow)
            Wait-UpdateCondition { $taskSettings.HasExited } 'settings closes before replacement'
            Write-Output 'Updates tab, default, persisted opt out and changelog controls: OK'

            # A real helper replaces a test-owned running EXE with identical valid
            # bytes. No GitHub binary is installed and the user's app is untouched.
            $taskStage = Join-Path $taskOutput '.FastShot-update-fixture'
            [void][IO.Directory]::CreateDirectory($taskStage)
            Copy-Item -LiteralPath $taskTarget -Destination (Join-Path $taskStage 'helper.exe')
            Copy-Item -LiteralPath $taskTarget -Destination (Join-Path $taskStage 'next.exe')
            $taskHash = (Get-FileHash -LiteralPath $taskTarget -Algorithm SHA256).Hash.ToLowerInvariant()
            $taskTray = Start-InteractiveProcess -Session $taskSession -FilePath $taskTarget -PassThru
            $taskProcesses.Add($taskTray)
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskTray.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'test tray starts'
            $taskJob = @{target=$taskTarget;sha256=$taskHash;parents=@($taskTray.Id);reopen_settings=$false}
            $taskJobFile = Join-Path $taskStage 'apply.json'
            [IO.File]::WriteAllText($taskJobFile,($taskJob | ConvertTo-Json),[Text.UTF8Encoding]::new($false))
            $taskHelper = Start-InteractiveProcess -Session $taskSession -FilePath (Join-Path $taskStage 'helper.exe') -ArgumentList @('--apply-update',('"'+$taskJobFile+'"')) -PassThru
            $taskProcesses.Add($taskHelper)
            Wait-UpdateCondition { [IO.File]::Exists((Join-Path $taskStage 'ready')) -or $taskHelper.HasExited } 'helper acknowledgement'
            if ($taskHelper.HasExited) { throw 'Helper exited before acknowledging the old process' }
            if (-not [IO.File]::Exists((Join-Path $taskStage 'next.exe'))) { throw 'Helper replaced the binary before the old process exited' }
            [UpdatesProbe]::Close([UpdatesProbe]::Find($taskTray.Id,'ScreenTextTrayHost'))
            Wait-UpdateCondition {
                $script:taskRestartInfo = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($taskHelper.Id)" | Where-Object { $_.ExecutablePath -eq $taskTarget } | Select-Object -First 1
                return $null -ne $script:taskRestartInfo
            } 'updated tray restarts'
            $taskRestarted = Get-Process -Id $script:taskRestartInfo.ProcessId
            $taskSession.RegisterProcess($taskRestarted)
            $taskProcesses.Add($taskRestarted)
            Wait-UpdateCondition { [UpdatesProbe]::Find($taskRestarted.Id,'ScreenTextTrayHost') -ne [IntPtr]::Zero } 'restarted tray ready'
            Wait-UpdateCondition { -not [IO.Directory]::Exists($taskStage) } 'staging cleanup after helper exit'
            if ((Get-FileHash -LiteralPath $taskTarget -Algorithm SHA256).Hash.ToLowerInvariant() -ne $taskHash) { throw 'Installed file differs from verified fixture' }
            if (([IO.File]::ReadAllText($taskConfigFile) | ConvertFrom-Json).auto_update -ne $false) { throw 'Update changed saved preferences' }
            Write-Output 'Native helper acknowledgement, wait, EXE replacement, restart and cleanup: OK'
            Write-Output "Verification artifacts: $taskOutput"
        }
        finally {
            foreach ($taskProcess in $taskProcesses) {
                if (-not $taskProcess.HasExited) { $taskProcess.Kill(); $taskProcess.WaitForExit() }
            }
            if ($taskRunKey) {
                if ($taskHadStartup) { $taskRunKey.SetValue('FastShot',$taskOldStartup,$taskOldKind) } else { $taskRunKey.DeleteValue('FastShot',$false) }
                $taskRunKey.Dispose()
            }
            $env:FASTSHOT_CONFIG_DIR = $taskOldConfig
        }
    }
}
finally { $taskSession.Dispose(); Save-InteractiveTestReport $taskSession }
